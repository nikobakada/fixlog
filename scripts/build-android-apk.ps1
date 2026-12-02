$ErrorActionPreference = "Stop"
Set-Location (Split-Path -Parent $PSScriptRoot)

Write-Host "=== [1/4] Generate app icons ===" -ForegroundColor Cyan
node scripts/gen-icons.js

Write-Host "=== [2/4] Build Rust WebAssembly UI ===" -ForegroundColor Cyan
rustup target add wasm32-unknown-unknown
cargo build -p repair-android-ui --target wasm32-unknown-unknown --release
wasm-bindgen --target web --out-dir android-app/dist/pkg target/wasm32-unknown-unknown/release/repair_android_ui.wasm

if (-not $env:ANDROID_HOME) {
    $defaultSdk = Join-Path $env:LOCALAPPDATA "Android\Sdk"
    if (Test-Path $defaultSdk) { $env:ANDROID_HOME = $defaultSdk }
}

if (-not $env:ANDROID_HOME -or -not (Test-Path $env:ANDROID_HOME)) {
    Write-Host ""
    Write-Host "[Info] Android SDK / NDK not found (ANDROID_HOME is not set)." -ForegroundColor Yellow
    Write-Host "  1. Cloud build: run cloud-build-apk.ps1 to let GitHub Actions build the APK."
    Write-Host "  2. Local build: install Android Studio (SDK + NDK) and JDK 17, then run this script again."
    exit 0
}

if (-not $env:NDK_HOME) {
    $ndkRoot = Join-Path $env:ANDROID_HOME "ndk"
    if (Test-Path $ndkRoot) {
        $latestNdk = Get-ChildItem $ndkRoot | Sort-Object Name -Descending | Select-Object -First 1
        if ($latestNdk) { $env:NDK_HOME = $latestNdk.FullName }
    }
}

Write-Host "=== [3/4] Install Android Rust targets and Tauri CLI ===" -ForegroundColor Cyan
rustup target add aarch64-linux-android armv7-linux-androideabi
if (-not (Get-Command cargo-tauri -ErrorAction SilentlyContinue)) {
    cargo install tauri-cli --version "^2.0.0"
}

Write-Host "=== [4/4] Init and build Android APK ===" -ForegroundColor Cyan
Push-Location android-app/src-tauri
try {
    if (-not (Test-Path "gen/android")) {
        cargo tauri android init
    }
    $mainKt = Get-ChildItem -Path "gen/android/app/src/main/java" -Recurse -Filter "MainActivity.kt" -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($mainKt -and (Test-Path "android-template/MainActivity.kt")) {
        Copy-Item -Path "android-template/MainActivity.kt" -Destination $mainKt.FullName -Force
    }
    cargo tauri android build --apk --target aarch64
    Write-Host "`nAPK built: android-app/src-tauri/gen/android/app/build/outputs/apk/" -ForegroundColor Green
} finally {
    Pop-Location
}