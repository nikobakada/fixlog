@echo off
chcp 65001 >nul
title FixLog Cloud APK Build
cd /d "%~dp0"
powershell -NoProfile -ExecutionPolicy Bypass -File ".\scripts\cloud-build-apk.ps1"
pause
