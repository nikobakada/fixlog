// Windows 桌面预览模式下隐藏控制台黑框
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    repair_android_app_lib::run();
}
