[CmdletBinding()]
param(
    [string]$ProjectPath = (Join-Path $PSScriptRoot 'src-tauri'),
    [Parameter(Mandatory = $true)][string]$Version,
    [ValidatePattern('\A[A-Za-z0-9_-]+\z')][string]$BinName = 'PoroL',
    [string]$Notes = '',
    [string]$PrivateKeyPath = (Join-Path $HOME '.porol\update.key'),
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

$repo = 'SkyRain1225/PoroL'
$tag = "v$Version"
$prerelease = $Version.Split('+')[0].Contains('-')
$zipName = "PoroL-$Version.zip"
$dist = Join-Path $PSScriptRoot 'dist'
$target = Join-Path $dist 'cargo-target'
if ($WhatIf) {
    Write-Host "[WhatIf] 키와 두 버전 확인 → UI 빌드 → Cargo 테스트·빌드 → ZIP 및 latest.json 생성 → 서명·검증"
    Write-Host "[WhatIf] $dist · $zipName, latest.json, latest.json.sig"
    if ($Publish) { Write-Host "[WhatIf] $repo · 새 태그 $tag 게시 (prerelease=$prerelease)" }
    return
}

if ($Publish -and -not (Get-Command gh.exe -CommandType Application -ErrorAction SilentlyContinue)) {
    throw '-Publish에는 GitHub CLI(gh)가 필요합니다. 설치하고 gh auth login을 실행하세요.'
}
$publicKey = Join-Path $PSScriptRoot 'updater-kit\update.pub'
if ([string]::IsNullOrWhiteSpace([IO.File]::ReadAllText($publicKey))) {
    throw 'updater-kit/update.pub에 Tauri 공개키를 먼저 설정하세요.'
}
$key = Get-Item -LiteralPath $PrivateKeyPath
if ($key -isnot [IO.FileInfo]) { throw '개인키 파일을 지정하세요.' }
$repoPrefix = [IO.Path]::GetFullPath($PSScriptRoot).TrimEnd('\') + '\'
if ($key.FullName.StartsWith($repoPrefix, [StringComparison]::OrdinalIgnoreCase)) {
    throw '개인키는 저장소 밖에 보관하세요.'
}
# Avoid a junction or symlink redirecting an external path into the repository.
for ($item = $key; $null -ne $item; $item = $parent) {
    if ($item.Attributes -band [IO.FileAttributes]::ReparsePoint) {
        throw '개인키의 실제 경로를 지정하세요. 링크 경로는 사용할 수 없습니다.'
    }
    if ($item -is [IO.FileInfo]) { $parent = $item.Directory } else { $parent = $item.Parent }
}
$conf = Get-Content -Raw -Encoding UTF8 -LiteralPath (Join-Path $project 'tauri.conf.json') | ConvertFrom-Json
if ($conf.version -cne $Version) { throw "tauri.conf.json 버전을 $Version 으로 맞추세요." }
if (-not (Test-Path -LiteralPath (Join-Path $PSScriptRoot 'node_modules\.bin\tauri.cmd'))) {
    throw '저장소 루트에서 npm ci를 실행해 Tauri CLI를 설치하세요.'
}

function Invoke-Cargo {
    & cargo @args
    if ($LASTEXITCODE -ne 0) { throw "cargo 실패 ($LASTEXITCODE) $args" }
}

# Read bounded chunks, retaining enough overlap for a match across reads.
function Assert-NoProfileString($Path, [string[]]$Needles) {
    $overlap = ($Needles | Measure-Object -Property Length -Maximum).Maximum - 1
    $buffer = [char[]]::new(65536)
    foreach ($offset in 0, 1, 2) {
        $stream = [IO.File]::OpenRead($Path)
        try {
            # UTF-8 includes ASCII. UTF-16LE strings can begin at either byte parity.
            $encoding = [Text.Encoding]::UTF8
            if ($offset -gt 0) {
                $encoding = [Text.Encoding]::Unicode
                $stream.Position = $offset - 1
            }
            $reader = [IO.StreamReader]::new($stream, $encoding, $false)
            try {
                $tail = ''
                while (($count = $reader.Read($buffer, 0, $buffer.Length)) -gt 0) {
                    $chunk = $tail + [string]::new($buffer, 0, $count)
                    foreach ($needle in $Needles) {
                        if ($chunk.IndexOf($needle, [StringComparison]::OrdinalIgnoreCase) -ge 0) {
                            throw '릴리즈 실행 파일에 빌드 계정 정보가 포함되어 있습니다.'
                        }
                    }
                    $tail = $chunk.Substring([Math]::Max(0, $chunk.Length - $overlap))
                }
            } finally { $reader.Dispose() }
        } finally { $stream.Dispose() }
    }
}

$profileRoot = [IO.Path]::GetFullPath($env:USERPROFILE)
$repoRoot = [IO.Path]::GetFullPath($PSScriptRoot)
$privacyFlags = @("--remap-path-prefix=$profileRoot=/build/user", "--remap-path-prefix=$repoRoot=/build/src",
                  '-C', 'link-arg=/PDBALTPATH:%_PDB%')
$previousFlags = [Environment]::GetEnvironmentVariable('CARGO_ENCODED_RUSTFLAGS')
$configFile = $null
Push-Location -LiteralPath $project
try {
    $metadata = (Invoke-Cargo metadata --manifest-path $manifest --format-version 1 --no-deps | Out-String) | ConvertFrom-Json
    $appPackage = @($metadata.packages | Where-Object { [IO.Path]::GetFullPath($_.manifest_path) -ieq $manifest })
    if ($appPackage.Count -ne 1 -or $appPackage[0].version -cne $Version) {
        throw "Cargo.toml 버전을 $Version 으로 맞추세요."
    }
    & npm.cmd --prefix (Join-Path $PSScriptRoot 'ui') run build
    if ($LASTEXITCODE -ne 0) { throw 'UI 빌드에 실패했습니다.' }
    $cargoOptions = @()
    if ($null -ne $previousFlags -or $null -ne $env:RUSTFLAGS) {
        # Preserve Cargo's environment precedence and argument boundaries.
        $separator = [char]31
        $flags = @()
        if ($previousFlags) { $flags = $previousFlags.Split($separator) }
        elseif ($null -eq $previousFlags -and $env:RUSTFLAGS) {
            $flags = $env:RUSTFLAGS.Split([char]' ', [StringSplitOptions]::RemoveEmptyEntries)
        }
        $env:CARGO_ENCODED_RUSTFLAGS = (@($flags) + $privacyFlags) -join $separator
    } else {
        # Cargo merges config arrays. No target-specific rustflags are set in this workspace.
        $configFile = [IO.Path]::GetTempFileName()
        $array = ConvertTo-Json -InputObject $privacyFlags -Compress
        [IO.File]::WriteAllText($configFile, "[build]`nrustflags = $array`n")
        $cargoOptions = @('--config', $configFile)
    }
    $hostInfo = & rustc -vV
    if ($LASTEXITCODE -ne 0) { throw 'rustc host lookup failed' }
    $hostLine = @($hostInfo | Where-Object { $_ -cmatch '^host: [a-zA-Z0-9_]+-pc-windows-msvc$' })
    if ($hostLine.Count -ne 1) { throw 'Expected a Windows MSVC host toolchain' }
    $releaseTarget = $hostLine[0].Substring(6)
    $exeDir = Join-Path (Join-Path $target $releaseTarget) 'release'
    $appExe = Join-Path $exeDir "$BinName.exe"
    $helperExe = Join-Path $exeDir 'poro-updater.exe'
    Invoke-Cargo @cargoOptions test --target $releaseTarget --manifest-path $manifest --target-dir $target
    foreach ($path in @($appExe, $helperExe, (Join-Path $exeDir 'verify-feed.exe'))) {
        if ([IO.File]::Exists($path)) { [IO.File]::Delete($path) }
    }
    Invoke-Cargo @cargoOptions build --release --target $releaseTarget --manifest-path $manifest --target-dir $target --bin $BinName
    Invoke-Cargo @cargoOptions build --release --target $releaseTarget --manifest-path $helperManifest --target-dir $target --bins
} finally {
    [Environment]::SetEnvironmentVariable('CARGO_ENCODED_RUSTFLAGS', $previousFlags)
    Pop-Location
    if ($configFile) { [IO.File]::Delete($configFile) }
}
foreach ($path in @($appExe, $helperExe)) {
    if (-not [IO.File]::Exists($path)) { throw "Missing release executable: $path" }
    $fileVersion = [Diagnostics.FileVersionInfo]::GetVersionInfo($path).FileVersion
    if (($path -eq $appExe -or $fileVersion) -and $fileVersion -cne $Version) {
        throw "Unexpected file version '$fileVersion' for $path (expected $Version)"
    }
}
$appSize = (Get-Item -LiteralPath $appExe).Length
$helperSize = (Get-Item -LiteralPath $helperExe).Length
if ($appSize -eq 0 -or $helperSize -eq 0 -or ($appSize + $helperSize) -gt 256MB) {
    throw '패키지의 실행 파일이 비어 있거나 합계가 256 MiB를 넘습니다.'
}
$needles = @($profileRoot.Replace('/', '\'), $profileRoot.Replace('\', '/'),
             [IO.Path]::GetFileName($profileRoot), [Environment]::UserName) |
    Where-Object { $_ } | Select-Object -Unique
foreach ($exe in @($appExe, $helperExe)) { Assert-NoProfileString $exe $needles }
$stage = Join-Path $dist ([guid]::NewGuid().ToString('N'))
[IO.Directory]::CreateDirectory($stage) | Out-Null
$localZip = Join-Path $stage $zipName
$localLatest = Join-Path $stage 'latest.json'
$signature = "$localLatest.sig"
$notesFile = Join-Path $stage 'notes.txt'
$utf8 = [Text.UTF8Encoding]::new($false)
Add-Type -AssemblyName System.IO.Compression
Add-Type -AssemblyName System.IO.Compression.FileSystem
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

    Push-Location -LiteralPath $PSScriptRoot
    try {
        & npx.cmd --no-install tauri signer sign --private-key-path $key.FullName $localLatest
        if ($LASTEXITCODE -ne 0) { throw 'latest.json 서명에 실패했습니다.' }
    } finally {
        Pop-Location
    }
    & (Join-Path $exeDir 'verify-feed.exe') $localLatest $signature
    if ($LASTEXITCODE -ne 0) { throw '내장 공개키로 latest.json 서명을 검증할 수 없습니다.' }

    $assets = @($localZip, $localLatest, $signature)
    foreach ($asset in $assets) {
        [IO.File]::Copy($asset, (Join-Path $dist ([IO.Path]::GetFileName($asset))), $true)
    }
    if ($Publish) {
        $refs = & gh.exe api "repos/$repo/git/matching-refs/tags/$tag" --paginate --jq '.[].ref'
        if ($LASTEXITCODE -ne 0) { throw 'GitHub 태그 조회에 실패했습니다.' }
        if ($refs -ccontains "refs/tags/$tag") { throw "이미 사용 중인 태그입니다. $tag" }
        [IO.File]::WriteAllText($notesFile, $Notes, $utf8)
        $options = @('--repo', $repo, '--title', $tag, '--notes-file', $notesFile)
        if ($prerelease) { $options += @('--prerelease', '--latest=false') }
        & gh.exe release create $tag @assets @options
        if ($LASTEXITCODE -ne 0) { throw "GitHub Release 게시 실패. $repo 의 $tag 상태를 확인하세요." }
    } else {
        Write-Host "https://github.com/$repo/releases/new 에서 새 태그 $tag 로 릴리스를 만들고 아래 세 파일을 업로드하세요."
        foreach ($asset in $assets) { Write-Host (Join-Path $dist ([IO.Path]::GetFileName($asset))) }
        if ($prerelease) { Write-Host 'Set as a pre-release를 선택하세요.' }
    }
} finally {
    foreach ($path in @($localZip, $localLatest, $signature, $notesFile)) { [IO.File]::Delete($path) }
    [IO.Directory]::Delete($stage)
}
