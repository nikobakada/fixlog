@echo off
chcp 65001 >nul
title FixLog Web Dashboard
cd /d "%~dp0"
echo ==========================================================
echo   FixLog - Web dashboard and built-in WebDAV server
echo ==========================================================
if not exist "target\release\repair-web-server.exe" goto build
goto run
:build
echo First run: building release binary, please wait...
cargo build -p repair-web-server --release
if errorlevel 1 goto fail
:run
start "" "http://127.0.0.1:3080"
"target\release\repair-web-server.exe"
goto end
:fail
echo Build failed. Please check the Rust toolchain.
:end
pause
