param(
    [string]$RepoUrl = ""
)

$ErrorActionPreference = "Stop"
Set-Location (Split-Path -Parent $PSScriptRoot)

Write-Host "==========================================================" -ForegroundColor Cyan
Write-Host "  ☁️ 修记 · 维修管家 — GitHub Actions 云端自动打包并签名 APK" -ForegroundColor Cyan
Write-Host "==========================================================" -ForegroundColor Cyan

if (-not (Test-Path ".git")) {
    git init -b main
}

$gitName = git config user.name
if (-not $gitName) { git config user.name "RepairTracker Builder" }
$gitEmail = git config user.email
if (-not $gitEmail) { git config user.email "builder@repairtracker.local" }

git add -A
$status = git status --porcelain
if ($status) {
    git commit -m "chore: prepare Rust Android APK & WebDAV cloud build"
}

$existingRemote = ""
try { $existingRemote = (git remote get-url origin 2>$null) } catch {}

if (-not $RepoUrl -and -not $existingRemote) {
    Write-Host ""
    Write-Host "请在 GitHub 新建一个空仓库（建议设为 Public 以便免额度高速云编译并直接下载 APK），例如：" -ForegroundColor Yellow
    Write-Host "  https://github.com/new" -ForegroundColor Green
    Write-Host ""
    $RepoUrl = Read-Host "请粘贴您的 GitHub 仓库地址 (例如 https://github.com/您的用户名/repair-tracker.git)"
}

if ($RepoUrl) {
    $RepoUrl = $RepoUrl.Trim()
    if ($existingRemote) {
        git remote set-url origin $RepoUrl
    } else {
        git remote add origin $RepoUrl
    }
}

$finalRemote = (git remote get-url origin).Trim()
if (-not $finalRemote) {
    Write-Host "未填写远程仓库地址，已退出。" -ForegroundColor Red
    exit 1
}

Write-Host "`n正在推送代码到 GitHub 触发云端安卓编译工作流..." -ForegroundColor Cyan
git branch -M main
git push -u origin main --force

# 解析 owner/repo 用于展示 Actions 与 Releases 链接
$webRepo = $finalRemote -replace '\.git$', ''
if ($webRepo -match '^git@github\.com:(.+)$') {
    $webRepo = "https://github.com/$($Matches[1])"
}

Write-Host "`n✅ 推送成功！GitHub 云端服务器已开始自动编译并签名 APK（首次约需 6~10 分钟）：" -ForegroundColor Green
Write-Host "  📊 查看实时编译进度 : $webRepo/actions" -ForegroundColor Yellow
Write-Host "  📦 下载已签名安装包 : $webRepo/releases/tag/v1.0.0-latest" -ForegroundColor Green
Start-Process "$webRepo/actions"
