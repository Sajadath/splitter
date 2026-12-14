$ErrorActionPreference='Stop'
Set-Location "$PSScriptRoot\.."
$dir=Join-Path (Resolve-Path target) "setup-test-$([guid]::NewGuid())"
$key='HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\{2F7D928B-814E-49F3-B14D-B62BD82C56C9}_is1'
if(Test-Path $key){throw 'Refusing to replace an existing installation'}
$flags='/VERYSILENT /SUPPRESSMSGBOXES /NORESTART'
$install=Start-Process release\Splitter-Setup.exe -ArgumentList "$flags /CURRENTUSER /NOICONS /DIR=""$dir""" -Wait -PassThru -WindowStyle Hidden
if($install.ExitCode){throw "Setup failed: $($install.ExitCode)"}
try {
    foreach ($file in @('Splitter.exe','sing-box.exe','libcronet.dll','LICENSE','LICENSE-Lucide.txt','README.md')){
        if ((Get-FileHash "$dir\$file").Hash -ne (Get-FileHash "release\Splitter\$file").Hash) {throw "Mismatch: $file"}
    }
    if(!(Test-Path $key)){throw 'Missing uninstall registration'}
} finally {
    $uninstall=Start-Process "$dir\unins000.exe" -ArgumentList $flags -Wait -PassThru -WindowStyle Hidden
    if($uninstall.ExitCode -or (Test-Path "$dir\Splitter.exe") -or (Test-Path $key)){throw 'Uninstall failed'}
}
'Installer, payload verification and uninstall passed'
