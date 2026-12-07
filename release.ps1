[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)][string]$ProjectPath,
    [Parameter(Mandatory = $true)][string]$Version,
    [ValidatePattern('\A[A-Za-z0-9_-]+\z')][string]$BinName = 'PoroL',
    [string]$Notes = '',
    [switch]$Publish,
    [switch]$WhatIf
)

$ErrorActionPreference = 'Stop'
$number = '(?:0|[1-9][0-9]*)'
$pre = "(?:$number|[0-9]*[A-Za-z-][0-9A-Za-z-]*)"
$pattern = "\A($number)\.($number)\.($number)(?:-$pre(?:\.$pre)*)?(?:\+[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*)?\z"
if ($Version -cnotmatch $pattern) { throw "SemVer 버전이 필요합니다. 입력값 $Version" }
foreach ($index in 1..3) {
    [UInt64]$parsed = 0
    if (-not [UInt64]::TryParse($Matches[$index], [ref]$parsed)) { throw '버전 숫자가 너무 큽니다.' }
}

$project = (Get-Item -LiteralPath $ProjectPath).FullName
$manifest = Join-Path $project 'Cargo.toml'
$helperManifest = Join-Path $PSScriptRoot 'updater-kit\Cargo.toml'
foreach ($path in @($manifest, $helperManifest)) {
    if (-not [IO.File]::Exists($path)) { throw "Cargo.toml을 찾을 수 없습니다. $path" }
}

$feedDir = '/srv/server/worktools-feed/poro-l'
$feedBase = 'https://skyraindev.kro.kr:1223/poro-l'
$zipName = "PoroL-$Version.zip"
$dist = Join-Path $PSScriptRoot 'dist'
$target = Join-Path $dist 'cargo-target'
if ($WhatIf) {
    Write-Host "[WhatIf] $manifest · cargo test → cargo build --release --bin $BinName"
    Write-Host "[WhatIf] $helperManifest · cargo build --release --bin poro-updater"
    Write-Host "[WhatIf] $dist · $zipName, SHA-256, latest.json"
    if ($Publish) {
        Write-Host "[WhatIf] WSL Ubuntu $feedDir · 같은 버전 ZIP 거부 → ZIP 게시 → latest.json 교체"
        Write-Host "[WhatIf] HTTPS 검증 $feedBase/latest.json 및 $feedBase/$zipName"
    }
    return
}

function Invoke-Cargo {
    & cargo @args
    if ($LASTEXITCODE -ne 0) { throw "cargo 실패 ($LASTEXITCODE) $args" }
}

# Use the project's Cargo configuration and toolchain for the app build.
Push-Location -LiteralPath $project
try {
    $metadata = (Invoke-Cargo metadata --manifest-path $manifest --format-version 1 --no-deps | Out-String) | ConvertFrom-Json
    $appPackage = @($metadata.packages | Where-Object { [IO.Path]::GetFullPath($_.manifest_path) -ieq $manifest })
    if ($appPackage.Count -ne 1 -or $appPackage[0].version -cne $Version) {
        throw "프로젝트 루트 패키지의 Cargo.toml 버전을 $Version 으로 맞추세요."
    }
    Invoke-Cargo test --manifest-path $manifest --target-dir $target
    Invoke-Cargo build --release --manifest-path $manifest --target-dir $target --bin $BinName
    Invoke-Cargo build --release --manifest-path $helperManifest --target-dir $target --bin poro-updater
} finally {
    Pop-Location
}

$exeDir = Join-Path $target 'release'
$appExe = Join-Path $exeDir "$BinName.exe"
$helperExe = Join-Path $exeDir 'poro-updater.exe'
$appSize = (Get-Item -LiteralPath $appExe).Length
$helperSize = (Get-Item -LiteralPath $helperExe).Length
if ($appSize -eq 0 -or $helperSize -eq 0 -or ($appSize + $helperSize) -gt 256MB) {
    throw '패키지의 실행 파일이 비어 있거나 합계가 256 MiB를 넘습니다.'
}
$zip = Join-Path $dist $zipName
$latest = Join-Path $dist 'latest.json'
$token = [guid]::NewGuid().ToString('N')
$localZip = Join-Path $dist ".$token.zip"
$localLatest = Join-Path $dist ".$token.json"
$utf8 = [Text.UTF8Encoding]::new($false)
Add-Type -AssemblyName System.IO.Compression
Add-Type -AssemblyName System.IO.Compression.FileSystem

# Write both artifacts to unique files before exposing the usual local filenames.
try {
    $archive = [IO.Compression.ZipFile]::Open($localZip, [IO.Compression.ZipArchiveMode]::Create)
    try {
        [IO.Compression.ZipFileExtensions]::CreateEntryFromFile($archive, $appExe, 'PoroL.exe') | Out-Null
        [IO.Compression.ZipFileExtensions]::CreateEntryFromFile($archive, $helperExe, 'poro-updater.exe') | Out-Null
    } finally {
        $archive.Dispose()
    }
    if ((Get-Item -LiteralPath $localZip).Length -gt 256MB) { throw 'ZIP이 256 MiB를 넘습니다.' }
    $sha = (Get-FileHash -LiteralPath $localZip -Algorithm SHA256).Hash.ToLowerInvariant()
    $manifestJson = [ordered]@{ version = $Version; file = $zipName; sha256 = $sha; notes = $Notes } | ConvertTo-Json -Compress
    if ($utf8.GetByteCount($manifestJson) -gt 65536) { throw 'latest.json이 64 KiB를 넘습니다.' }
    [IO.File]::WriteAllText($localLatest, $manifestJson, $utf8)
    [IO.File]::Copy($localZip, $zip, $true)
    [IO.File]::Copy($localLatest, $latest, $true)
    Write-Host "릴리스 파일을 만들었습니다. $zip"
    if (-not $Publish) { return }

    function Invoke-Wsl([string]$ShellCommand, [string]$SourceFile) {
        # The command contains only ASCII paths and fixed shell syntax. Windows file
        # paths are opened by .NET and payload bytes go directly to Linux stdin.
        $start = New-Object Diagnostics.ProcessStartInfo
        $start.FileName = Join-Path $env:SystemRoot 'System32\wsl.exe'
        $start.Arguments = '-d Ubuntu -u root -e sh -c "' + $ShellCommand + '"'
        $start.UseShellExecute = $false
        $start.RedirectStandardInput = [bool]$SourceFile
        $process = [Diagnostics.Process]::Start($start)
        try {
            if ($SourceFile) {
                $pipe = $process.StandardInput.BaseStream
                try {
                    $source = [IO.File]::OpenRead($SourceFile)
                    try { $source.CopyTo($pipe) } finally { $source.Dispose() }
                } finally {
                    $pipe.Dispose()
                    $process.WaitForExit()
                }
            } else {
                $process.WaitForExit()
            }
            if ($process.ExitCode -ne 0) { throw "WSL 명령 실패 ($($process.ExitCode)). $ShellCommand" }
        } finally {
            $process.Dispose()
        }
    }

    $remoteZip = "$feedDir/$zipName"
    $tempZip = "$feedDir/.$token.zip"
    $tempLatest = "$feedDir/.$token.json"
    Invoke-Wsl "test -d $feedDir && test ! -e $remoteZip && test ! -L $remoteZip"
    try {
        Invoke-Wsl "umask 022; set -C; cat > $tempZip" $localZip
        Invoke-Wsl "umask 022; set -C; cat > $tempLatest" $localLatest
        $jsonSha = (Get-FileHash -LiteralPath $localLatest -Algorithm SHA256).Hash.ToLowerInvariant()
        Invoke-Wsl "printf '%s  %s\n' $sha $tempZip $jsonSha $tempLatest | sha256sum --check --status"
        # ln atomically claims the version without overwriting another publisher's ZIP.
        Invoke-Wsl "ln -T -- $tempZip $remoteZip && { mv -fT -- $tempLatest $feedDir/latest.json || { rm -f -- $remoteZip; exit 1; }; }"
    } finally {
        Invoke-Wsl "rm -f -- $tempZip $tempLatest"
    }

    $verifiedZip = Join-Path $dist ".$token.served.zip"
    $verifiedLatest = Join-Path $dist ".$token.served.json"
    $previousTls = [Net.ServicePointManager]::SecurityProtocol
    try {
        [Net.ServicePointManager]::SecurityProtocol = $previousTls -bor [Net.SecurityProtocolType]::Tls12
        $request = @{
            UseBasicParsing = $true
            MaximumRedirection = 0
            TimeoutSec = 180
            Headers = @{ 'Cache-Control' = 'no-cache' }
        }
        $stamp = [DateTime]::UtcNow.Ticks
        Invoke-WebRequest @request -Uri "$feedBase/latest.json?t=$stamp" -OutFile $verifiedLatest
        if ((Get-FileHash -LiteralPath $verifiedLatest -Algorithm SHA256).Hash -ne $jsonSha) {
            throw '공개 latest.json이 생성한 피드와 다릅니다.'
        }
        Invoke-WebRequest @request -Uri "$feedBase/${zipName}?t=$stamp" -OutFile $verifiedZip
        if ((Get-FileHash -LiteralPath $verifiedZip -Algorithm SHA256).Hash -ne $sha) {
            throw '공개 ZIP의 SHA-256이 일치하지 않습니다.'
        }
        Write-Host "공개 피드와 ZIP을 검증했습니다. $Version"
    } finally {
        [Net.ServicePointManager]::SecurityProtocol = $previousTls
        [IO.File]::Delete($verifiedZip)
        [IO.File]::Delete($verifiedLatest)
    }
} finally {
    [IO.File]::Delete($localZip)
    [IO.File]::Delete($localLatest)
}
