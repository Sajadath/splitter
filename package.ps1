$ErrorActionPreference = "Stop"
Set-Location $PSScriptRoot
$cargo = (Get-Command cargo.exe -ErrorAction SilentlyContinue).Source
if (!$cargo) { $cargo = Join-Path $HOME ".cargo\bin\cargo.exe" }
& $cargo build --locked --release
if ($LASTEXITCODE) { throw "Build failed" }
$archive = "target\router.zip"
if (!(Test-Path $archive)) {
    Invoke-WebRequest "https://github.com/SagerNet/sing-box/releases/download/v1.14.9/sing-box-1.14.9-windows-amd64.zip" -OutFile $archive
}
if ((Get-FileHash $archive).Hash -ne "51fe912f6b357aca1863a747e9e521603c922fdc1557eecbef5f1271186c76f1") { throw "Invalid helper archive" }
Expand-Archive $archive vendor -Force
$dest="release\Splitter"
New-Item $dest -ItemType Directory -Force | Out-Null
$engine='vendor\sing-box-1.14.9-windows-amd64'
Copy-Item "$engine\LICENSE","$engine\sing-box.exe","$engine\libcronet.dll",README.md,LICENSE-Lucide.txt $dest
Copy-Item target\release\splitter.exe "$dest\Splitter.exe"
$files="Splitter.exe","LICENSE","sing-box.exe","libcronet.dll","README.md","LICENSE-Lucide.txt" | ForEach-Object { Join-Path $dest $_ }
$zip='release\Splitter-Portable.zip'
Compress-Archive -LiteralPath $files -DestinationPath $zip -Force
$version=(Get-Item "$dest\Splitter.exe").VersionInfo.ProductVersion
$metadata=(& $cargo metadata --no-deps --locked --format-version 1 | ConvertFrom-Json)
if (!$version -or $metadata.packages[0].version -ne $version) {throw "Cargo and Windows versions must match"}
if ($env:GITHUB_REF_TYPE -eq 'tag' -and $env:GITHUB_REF_NAME -ne "v$version") {throw "Tag must be v$version"}

if (!(Test-Path target\WebView2.exe)) {
    Invoke-WebRequest 'https://go.microsoft.com/fwlink/?linkid=2124701' -OutFile target\WebView2.exe
}
$sig = Get-AuthenticodeSignature target\WebView2.exe
if ($sig.Status -ne 'Valid' -or $sig.SignerCertificate.Subject -notmatch '^CN=Microsoft Corporation,') {
    throw "WebView2 installer signature validation failed"
}
$iscc = "target\inno\ISCC.exe"
if (!(Test-Path $iscc)) {
    if (!(Test-Path target\inno.exe)) {
        Invoke-WebRequest 'https://github.com/jrsoftware/issrc/releases/download/is-7_1_1/innosetup-7.1.1-x64.exe' -OutFile target\inno.exe
    }
    if ((Get-FileHash target\inno.exe).Hash -ne '8A5A6711C3766A6E5FB74F280BA0E3551E719CE94538D901FDBD1F8F9920B3F0') {throw "Unexpected Inno Setup download"}
    $argsInno='/CURRENTUSER /VERYSILENT /NORESTART /SUPPRESSMSGBOXES /NOICONS /TASKS="" /DIR="' + $PSScriptRoot + '\target\inno"'
    $proc=Start-Process target\inno.exe -ArgumentList $argsInno -WindowStyle Hidden -Wait -PassThru
    if ($proc.ExitCode) {throw "Compiler installation failed"}
}
& $iscc -q "-dVersion=$version" assets\setup.iss
if ($LASTEXITCODE) {throw "Setup compilation failed"}
$engineKeys = foreach ($file in 'sing-box.exe','libcronet.dll') {
    (Get-FileHash "$dest\$file").Hash.Substring(0,16).ToLowerInvariant()
}
$appUpdate = "Splitter-Update-" + ($engineKeys -join '-')
& $iscc -q "-dVersion=$version" "-dUpdateName=$appUpdate" "-dAppOnly=1" assets\setup.iss
if ($LASTEXITCODE) {throw "App update compilation failed"}
& $iscc -q "-dVersion=$version" "-dUpdateName=Splitter-Update-Engine" assets\setup.iss
if ($LASTEXITCODE) {throw "Engine update compilation failed"}
Get-FileHash release\Splitter-Setup.exe,$zip,"release\$appUpdate.exe",release\Splitter-Update-Engine.exe | ForEach-Object { "$($_.Hash)  $(Split-Path $_.Path -Leaf)" } | Set-Content release\SHA256SUMS.txt -Encoding ascii

