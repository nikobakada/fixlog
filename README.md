# FixLog

基于 **Rust** 构建的轻量级维修记录、客户档案、对账统计与 WebDAV 云同步系统，包含 **Android 客户端（Material Design 3）** 与 **高性能网页端数据工作台**。

适用于企业/单位日常设备维保（支持月结对账与一键生成微信对账单）及个人家庭家电维修记录。

---

## 核心特性

### 1. Android 客户端（Tauri v2 + Rust WebAssembly + Material Design 3）
- **Material Design 3 界面**：支持跟随系统 / 浅色 / 深色模式与 4 套 Material You 主题色板（靛蓝、青碧、紫韵、琥珀），纯内联矢量图标，离线零依赖。
- **多级导航栈与原生返回手势**：底部四栏为「记录 / 对账 / 客户 / 设置」，所有二级页面支持安卓系统侧滑逐级返回；首页二次返回回到桌面，支持未保存编辑拦截提醒。
- **自研快捷日历选择器**：替代系统原生日期控件，支持「今天 / 昨天 / 前天 / 本月1日」一键直达、**左右滑动切换月份**与年月网格快速跳转。
- **带预设单价的常用快捷词条**：可在设置中自定义常用维修项目与可选预设单价，记账点选词条时自动填入内容与金额，且随时可直接手动修改。
- **完整时间戳与一键拨号**：每条维修记录自动保存并展示 **填写时间** 与 **修改时间**；点击客户电话通过原生 `Intent.ACTION_DIAL` 直接唤起系统拨号盘。
- **对账统计与回收站**：内置「对账」专页（时段汇总、待结账客户列表、一键整户结清、一键复制/分享微信对账单）；默认开启 **60 天回收站**（可自定义 15/30/60/90 天），误删记录与客户可随时恢复。
- **WebDAV 自动同步与多版本保留**：位于「设置 → WebDAV 云同步与备份」，支持坚果云、Nextcloud、Alist、群晖 NAS 及内置服务；默认开启后台无阻塞自动同步，按时间保留最新 **3 / 5 / 10 份**历史快照并支持应用内一键恢复。
- **原生本地导出与导入**：支持将 CSV 对账单与完整 JSON 备份直接保存至手机 `Download/FixLog/` 目录，并支持从本地 JSON 文件无损合并导入。

### 2. 网页端数据工作台（Rust `axum`）
- 单文件高性能服务（默认端口 `3080`），服务端代理直连 WebDAV（无跨域限制），直接展示并同步手机端记录。
- 支持多条件组合检索（手机号、姓名、公司名、房间号、维修日期/区间）、导出 Excel 兼容 UTF-8 BOM CSV、A4 打印对账单。
- 内置标准 RFC 4918 WebDAV 服务端点（`/dav/`）及移动端真机预览入口（`/mobile/`）。

---

## 项目结构

```text
fixlog/
├── crates/repair-core/               # 共享纯 Rust 核心库（数据模型、多维查询、原子存储、回收站、WebDAV 同步）
├── android-app/
│   ├── app-ui/                       # Rust WebAssembly Material Design 3 移动端界面
│   ├── dist/                         # 移动端静态资源与编译产物
│   └── src-tauri/                    # Tauri v2 原生宿主与安卓定制 MainActivity.kt
├── web-server/                       # Rust Axum 网页端看板与内置 WebDAV 服务
├── scripts/                          # 本地/云端打包与图标生成脚本
└── .github/workflows/                # GitHub Actions 自动编译并签名 ARM64 APK
```

---

## 快速开始

### 启动电脑网页端工作台
- Windows 直接双击根目录 `启动网页端看板.bat`，或命令行运行：
  ```bash
  cargo run -p repair-web-server --release
  ```
- 启动后访问：
  - 网页端工作台：`http://127.0.0.1:3080`
  - 手机端实时预览：`http://127.0.0.1:3080/mobile/`
  - 内置局域网 WebDAV：`http://<本机局域网IP>:3080/dav/`

### 下载或自行打包 Android APK
- **直接下载**：前往本仓库 [Releases](https://github.com/nikobakada/fixlog/releases/tag/v1.0.0-latest) 下载最新已签名 ARM64 安装包 `fixlog_v1.0.0_arm64.apk`。
- **云端自动打包**：双击 `一键云端打包APK.bat` 推送至 `main` 分支，GitHub Actions 将自动编译、zipalign 并完成 V1/V2/V3 签名后更新 Release。
- **修改移动端界面后重新编译 WASM**：
  ```bash
  cargo build -p repair-android-ui --target wasm32-unknown-unknown --release
  wasm-bindgen --target web --out-dir android-app/dist/pkg target/wasm32-unknown-unknown/release/repair_android_ui.wasm
  ```

---

## WebDAV 同步配置说明

1. **坚果云 / Nextcloud / Alist**：在「设置 → WebDAV 云同步与备份」中填写服务器地址（如 `https://dav.jianguoyun.com/dav/`）、账号、应用专用密码与远端目录（默认 `/FixLog/`），开启自动同步即可。
2. **局域网零配置同步**：电脑运行 FixLog 网页端后，手机在同一 Wi-Fi 下将 WebDAV 地址设为 `http://<电脑IP>:3080/dav/` 即可双向同步。
3. **版本保留策略**：云端主文件为 `repair_data.json`，每次数据变更同步时会生成带时间戳的历史快照 `repair_backup_YYYYMMDD_HHMMSS.json`，并按设置自动保留最新 3 / 5 / 10 份。
