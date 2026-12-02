$ErrorActionPreference = "Stop"
Set-Location (Split-Path -Parent $PSScriptRoot)

Write-Host "=== [1/4] 生成应用图标 ===" -ForegroundColor Cyan
node scripts/gen-icons.js

Write-Host "=== [2/4] 编译 Rust 安卓端 WebAssembly 界面 ===" -ForegroundColor Cyan
rustup target add wasm32-unknown-unknown
cargo build -p repair-android-ui --target wasm32-unknown-unknown --release
wasm-bindgen --target web --out-dir android-app/dist/pkg target/wasm32-unknown-unknown/release/repair_android_ui.wasm

if (-not $env:ANDROID_HOME) {
    $defaultSdk = Join-Path $env:LOCALAPPDATA "Android\Sdk"
    if (Test-Path $defaultSdk) {
        $env:ANDROID_HOME = $defaultSdk
    }
}

if (-not $env:ANDROID_HOME -or -not (Test-Path $env:ANDROID_HOME)) {
    Write-Host ""
    Write-Host "[提示] 当前电脑尚未安装 Android SDK / NDK 或未设置 ANDROID_HOME。" -ForegroundColor Yellow
    Write-Host "您可以任选以下两种方式生成安卓 APK：" -ForegroundColor Yellow
    Write-Host "  1. 零配置云编译：将本项目推送到 GitHub，内置的 .github/workflows/build-android-apk.yml 会自动编译并生成 APK 下载包。"
    Write-Host "  2. 本机编译：安装 Android Studio (含 SDK + NDK) 与 JDK 17 后重新运行本脚本，即可直接打包出 APK。"
    exit 0
}

if (-not $env:NDK_HOME) {
    $ndkRoot = Join-Path $env:ANDROID_HOME "ndk"
    if (Test-Path $ndkRoot) {
        $latestNdk = Get-ChildItem $ndkRoot | Sort-Object Name -Descending | Select-Object -First 1
        if ($latestNdk) {
            $env:NDK_HOME = $latestNdk.FullName
        }
    }
}

Write-Host "=== [3/4] 安装 Rust 安卓交叉编译目标与 Tauri CLI ===" -ForegroundColor Cyan
rustup target add aarch64-linux-android armv7-linux-androideabi
if (-not (Get-Command cargo-tauri -ErrorAction SilentlyContinue)) {
    cargo install tauri-cli --version "^2.0.0"
}

Write-Host "=== [4/4] 初始化并打包安卓 APK ===" -ForegroundColor Cyan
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
    Write-Host "`nAPK 打包完成！输出目录：android-app/src-tauri/gen/android/app/build/outputs/apk/" -ForegroundColor Green
} finally {
    Pop-Location
}
