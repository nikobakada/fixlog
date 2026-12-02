param(
    [string]$RepoUrl = ""
)

$ErrorActionPreference = "Stop"
Set-Location (Split-Path -Parent $PSScriptRoot)

Write-Host "==========================================================" -ForegroundColor Cyan
Write-Host "  FixLog - push to GitHub and build signed APK in the cloud" -ForegroundColor Cyan
Write-Host "==========================================================" -ForegroundColor Cyan

if (-not (Test-Path ".git")) {
    git init -b main
}

$gitName = git config user.name
if (-not $gitName) { git config user.name "FixLog Builder" }
$gitEmail = git config user.email
if (-not $gitEmail) { git config user.email "builder@fixlog.local" }

git add -A
$status = git status --porcelain
if ($status) {
    git commit -m "chore: FixLog update"
}

$existingRemote = ""
try { $existingRemote = (git remote get-url origin 2>$null) } catch {}

if (-not $RepoUrl -and -not $existingRemote) {
    $RepoUrl = Read-Host "GitHub repository URL (e.g. https://github.com/<user>/fixlog.git)"
}

if ($RepoUrl) {
    $RepoUrl = $RepoUrl.Trim()
    if ($existingRemote) { git remote set-url origin $RepoUrl } else { git remote add origin $RepoUrl }
}

$finalRemote = (git remote get-url origin).Trim()
if (-not $finalRemote) {
    Write-Host "No remote repository configured." -ForegroundColor Red
    exit 1
}

Write-Host "`nPushing to GitHub to trigger the Android build workflow..." -ForegroundColor Cyan
git branch -M main
git push -u origin main

$webRepo = $finalRemote -replace '\.git$', ''
if ($webRepo -match '^git@github\.com:(.+)$') { $webRepo = "https://github.com/$($Matches[1])" }

Write-Host "`nPushed. GitHub Actions is building the signed APK (about 6-10 minutes):" -ForegroundColor Green
Write-Host "  Build progress : $webRepo/actions" -ForegroundColor Yellow
Write-Host "  Download APK   : $webRepo/releases/tag/v1.0.0-latest" -ForegroundColor Green
Start-Process "$webRepo/actions"