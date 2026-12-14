$ErrorActionPreference = 'Stop'
Set-Location "$PSScriptRoot\.."
$root = (Resolve-Path target).ProviderPath
$dir = Join-Path $root "update-test-$([guid]::NewGuid())"
New-Item -ItemType Directory -Path $dir | Out-Null
try {
    $keys = foreach ($file in 'sing-box.exe','libcronet.dll') {
        (Get-FileHash "release\Splitter\$file").Hash.Substring(0,16).ToLowerInvariant()
    }
    $app = "Splitter-Update-" + ($keys -join '-') + '.exe'
    $flags = "/VERYSILENT /CURRENTUSER /SUPPRESSMSGBOXES /NORESTART /PORTABLE=1 /NOICONS /DIR=""$dir"""
    foreach ($package in 'Splitter-Update-Engine.exe',$app) {
        Copy-Item -LiteralPath 'release\Splitter\README.md' -Destination "$dir\Splitter.exe"
        if ($package -eq $app) {
            (Get-Item "$dir\sing-box.exe").LastWriteTimeUtc = [datetime]'2001-01-01'
        }
        $p = Start-Process "release\$package" -ArgumentList $flags -Wait -PassThru -WindowStyle Hidden
        if ($p.ExitCode) {throw "$package failed: $($p.ExitCode)"}
        foreach ($file in 'Splitter.exe','sing-box.exe','libcronet.dll') {
            if ((Get-FileHash "$dir\$file").Hash -ne (Get-FileHash "release\Splitter\$file").Hash) {throw "Mismatch: $file"}
        }
        if ($package -eq $app -and (Get-Item "$dir\sing-box.exe").LastWriteTimeUtc.Year -ne 2001) {throw 'Engine overwritten'}
        "$package passed"
    }
} finally {
    $actual = (Resolve-Path -LiteralPath $dir).ProviderPath
    if ($actual -eq $dir -and (Split-Path $actual) -eq $root -and !((Get-Item $actual).Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        Remove-Item -LiteralPath $actual -Force -Recurse
    }
}
