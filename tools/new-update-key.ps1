#Requires -Version 7.3
# Run once with pwsh -File tools/new-update-key.ps1. Upload the entire private
# PKCS#8 PEM to CIEL_UPDATE_PRIVATE_KEY. Only the SPKI public key goes in Git.
param(
    [string]$KeyDirectory = (Join-Path ([Environment]::GetFolderPath('UserProfile')) '.ciel-signing')
)
$ErrorActionPreference = 'Stop'

function Find-OpenSSL {
    $command = Get-Command openssl -CommandType Application -ErrorAction SilentlyContinue
    if ($command) { return $command.Source }
    if ($IsWindows) {
        $git = Get-Command git -CommandType Application -ErrorAction SilentlyContinue
        if ($git) {
            $bundled = Join-Path (Split-Path $git.Source -Parent) '../usr/bin/openssl.exe'
            if (Test-Path -LiteralPath $bundled -PathType Leaf) { return $bundled }
        }
    }
    throw '找不到 OpenSSL，请安装 OpenSSL 或 Git for Windows。'
}

function New-PrivateDirectory([string]$Path) {
    if ($IsWindows) {
        $user = [Security.Principal.WindowsIdentity]::GetCurrent().User
        $security = [Security.AccessControl.DirectorySecurity]::new()
        $security.SetAccessRuleProtection($true, $false)
        $security.AddAccessRule([Security.AccessControl.FileSystemAccessRule]::new(
            $user, 'FullControl', 'ContainerInherit, ObjectInherit', 'None', 'Allow'
        ))
        [IO.FileSystemAclExtensions]::Create([IO.DirectoryInfo]::new($Path), $security)
    } else {
        [void][IO.Directory]::CreateDirectory($Path, [IO.UnixFileMode]::UserRead -bor
            [IO.UnixFileMode]::UserWrite -bor [IO.UnixFileMode]::UserExecute)
    }
}

$project = Split-Path $PSScriptRoot -Parent
$privateName = 'ciel-update-private.pem'
$publicName = 'update-public.pem'
$publicKey = Join-Path $project "assets/$publicName"
$directory = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($KeyDirectory)
$relative = [IO.Path]::GetRelativePath($project, $directory)
if (![IO.Path]::IsPathRooted($relative) -and $relative.Split([IO.Path]::DirectorySeparatorChar)[0] -ne '..') {
    throw '请选择 Ciel 仓库以外的密钥目录。'
}
foreach ($path in @($publicKey, $directory)) {
    if (Test-Path -LiteralPath $path) { throw "已存在，停止生成以免覆盖：$path" }
}

$openssl = Find-OpenSSL
$staging = Join-Path (Split-Path $directory -Parent) ([IO.Path]::GetRandomFileName())
New-PrivateDirectory $staging
try {
    $private = Join-Path $staging $privateName
    $public = Join-Path $staging $publicName
    & $openssl genpkey -algorithm ED25519 -out $private
    if ($LASTEXITCODE) { throw '生成 Ed25519 私钥失败。' }
    & $openssl pkey -in $private -pubout -out $public
    if ($LASTEXITCODE) { throw '导出 Ed25519 公钥失败。' }

    # Publish the pair together. A concurrent invocation cannot replace it.
    [IO.Directory]::Move($staging, $directory)
} finally {
    if ([IO.Directory]::Exists($staging)) {
        [IO.File]::Delete($private)
        [IO.File]::Delete($public)
        [IO.Directory]::Delete($staging)
    }
}

$savedPublicKey = Join-Path $directory $publicName
try {
    [IO.File]::Copy($savedPublicKey, $publicKey)
} catch {
    throw "密钥已保存在 $directory。请核对后将 $savedPublicKey 复制到 $publicKey。复制失败：$($_.Exception.Message)"
}

Write-Host "密钥已保存至 $directory，请加密备份。"
Write-Host "请将公钥提交到 Git：$publicKey"
Write-Host "将 $privateName 的完整内容保存为 GitHub Actions Secret CIEL_UPDATE_PRIVATE_KEY。"
