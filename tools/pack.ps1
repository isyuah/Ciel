#Requires -Version 7.3
# Run from the repository root after cargo build --release --locked.
param(
    [string]$Destination = 'target/distribution',
    [string]$Previous,
    [string]$Notes,
    [string]$Tag,
    [string]$VpkPath = 'target/vpk'
)
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true

function Get-Asset([string]$Path) {
    $file = Get-Item -LiteralPath $Path
    return [ordered]@{
        file = $file.Name
        size = $file.Length
        sha256 = (Get-FileHash -LiteralPath $file.FullName -Algorithm SHA256).Hash
    }
}

function Get-PackageContents([string]$Path) {
    $archive = [IO.Compression.ZipFile]::OpenRead($Path)
    try {
        foreach ($entry in $archive.Entries) {
            $stream = $entry.Open()
            try {
                $hash = [Convert]::ToHexString([Security.Cryptography.SHA256]::HashData($stream))
                "$hash $($entry.FullName)"
            } finally { $stream.Dispose() }
        }
    } finally { $archive.Dispose() }
}

function Get-Delta($Old, $Full, $Patch, $Work) {
    $rebuilt = Join-Path $Work $Full.file
    $updater = Get-ChildItem -Path $VpkPath -Filter Update.exe -Recurse -Force | Select-Object -First 1
    $process = Start-Process -FilePath $updater.FullName -WindowStyle Hidden -PassThru -Wait -ArgumentList @(
        'patch', '--old', ('"' + (Join-Path $packages $Old.full.file) + '"'),
        '--delta', ('"' + (Join-Path $packages $Patch.file) + '"'), '--output', ('"' + $rebuilt + '"')
    )
    if ($process.ExitCode -ne 0) { throw 'Velopack 增量还原失败' }
    # Velopack reorders ZIP entries during reconstruction. Check every payload
    # before signing the two different archive hashes.
    $expected = Get-PackageContents (Join-Path $packages $Full.file)
    $actual = Get-PackageContents $rebuilt
    if (Compare-Object $expected $actual -CaseSensitive) { throw '增量还原内容与完整包不一致' }
    return [ordered]@{
        from = $Old.version
        base = $Old.full
        previous_rebuilt = $Old.delta.rebuilt
        patch = $Patch
        rebuilt = Get-Asset $rebuilt
    }
}

$metadata = cargo metadata --no-deps --format-version 1 --locked | ConvertFrom-Json
$version = ($metadata.packages | Where-Object name -eq ciel).version
if (!$version -or $version.Contains('+') -or ($Tag -and $Tag -cne "v$version")) {
    throw "版本号需与 Cargo.toml 一致，预期标签 v$version（不支持 + 构建元数据）"
}
if (Test-Path -LiteralPath $Destination) { throw "请选择新的输出目录，$Destination 已存在" }
$work = [IO.Directory]::CreateTempSubdirectory('ciel-pack-').FullName
try {
    $inputDir = (New-Item -Type Directory -Path (Join-Path $work 'input')).FullName
    $packages = (New-Item -Type Directory -Path (Join-Path $work 'packages')).FullName
    Copy-Item -LiteralPath target/release/ciel.exe -Destination $inputDir
    $old = $null
    if ($Previous) {
        $oldPath = Join-Path $Previous 'latest.json'
        node tools/update-signature.mjs verify $oldPath
        $old = Get-Content -Raw -LiteralPath $oldPath | ConvertFrom-Json
        if ($old.app -cne 'CielApp' -or $old.platform -cne 'win-x64' -or $old.channel -cne 'stable' -or
            [semver]$old.version -ge [semver]$version -or $old.full.file -cne "CielApp-$($old.version)-full.nupkg") {
            throw '前一版更新清单与目标不匹配'
        }
        $base = Join-Path $Previous $old.full.file
        $asset = Get-Asset $base
        if ($asset.sha256 -ne $old.full.sha256 -or $asset.size -ne $old.full.size) { throw '前一版完整包校验失败' }
        Copy-Item -LiteralPath $base -Destination $packages
    }
    if (!$Notes) {
        $range = if ($old) { "v$($old.version)..HEAD" } else { 'HEAD' }
        $Notes = (git log -40 --no-merges '--format=- %s' $range) -join [Environment]::NewLine
    }
    $notesPath = Join-Path $work 'notes.md'
    Set-Content -LiteralPath $notesPath -Value $Notes -NoNewline -Encoding utf8NoBOM
    & (Join-Path $VpkPath 'vpk.exe') pack --packId CielApp --packTitle Ciel --packAuthors isyuah --packVersion $version --packDir $inputDir --mainExe ciel.exe --outputDir $packages --runtime win-x64 --icon assets/ciel.ico --aumid dev.ciel.desktop --noPortable --releaseNotes $notesPath
    $full = Get-Asset (Join-Path $packages "CielApp-$version-full.nupkg")
    $setup = Get-Asset (Join-Path $packages 'CielApp-win-Setup.exe')
    $manifest = [ordered]@{
        app = 'CielApp'
        platform = 'win-x64'
        channel = if ($version.Contains('-')) { 'preview' } else { 'stable' }
        version = $version
        expires = [DateTimeOffset]::UtcNow.AddDays(365).ToUnixTimeSeconds()
        notes = $Notes
        setup = $setup
        full = $full
        delta = $null
    }
    $assets = @($setup.file, $full.file)
    if ($old) {
        $patch = Get-Asset (Join-Path $packages "CielApp-$version-delta.nupkg")
        if ($patch.size -lt $full.size) {
            $manifest.delta = Get-Delta $old $full $patch $work
            $assets += $patch.file
        }
    }
    $json = ConvertTo-Json $manifest -Depth 6
    if ([Text.Encoding]::UTF8.GetByteCount($json) -gt 256KB) { throw '更新清单超过 256 KiB' }
    $outputDir = New-Item -Type Directory -Path $Destination
    foreach ($name in $assets) { Copy-Item -LiteralPath (Join-Path $packages $name) -Destination $outputDir.FullName }
    Set-Content -LiteralPath (Join-Path $outputDir.FullName 'latest.json') -Value $json -NoNewline -Encoding utf8NoBOM
} finally {
    $tempRoot = [IO.Path]::GetFullPath([IO.Path]::GetTempPath()).TrimEnd([IO.Path]::DirectorySeparatorChar)
    if ((Split-Path $work -Parent) -eq $tempRoot -and (Split-Path $work -Leaf) -like 'ciel-pack-*') {
        Remove-Item -LiteralPath $work -Recurse -Force
    }
}
