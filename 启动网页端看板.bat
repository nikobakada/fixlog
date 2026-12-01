@echo off
chcp 65001 >nul
cd /d "%~dp0"
echo ==========================================================
echo   正在启动「修记 · 维修管家」高性能网页端与内置 WebDAV 服务...
echo ==========================================================
if exist "target\release\repair-web-server.exe" (
    start "" "http://127.0.0.1:3080"
    "target\release\repair-web-server.exe"
) else (
    echo 首次运行正在编译 Release 高性能版本，请稍候...
    cargo run -p repair-web-server --release
)
pause
