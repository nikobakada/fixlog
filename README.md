# 修记 · 维修管家 (Repair Tracker) — Rust 安卓端 + 高性能 WebDAV 网页端

一套专为日常设备与家电维修场景打造的**全栈 Rust 维修记录、客户管理、对账统计与 WebDAV 云同步系统**。同时覆盖 **企业/单位维保**（如某公司某房间的空调、打印机维修，支持月底统一对账）与 **个人家庭维修**（如居民家电维修当场结清）。

---

## ✨ 核心功能亮点

1. **手填记录直观顺手（兼顾公司与个人客户）**
   - 手填核心要素：**房间号**、**维修日期**（支持今天/昨天快捷点选）、**维修内容**（支持快捷词条一键追加 + 自由手填）、**单价**（精确到“分”存储，彻底杜绝浮点金额误差）、**备注**及**结算状态**（已结清 / 待结账）。
   - **老客户一键带出 & 新客户自动建档**：记账时可按手机号/姓名/公司名快速选中已创建的客户（并自动推荐该客户历史填过的房间号）；若是新客户，直接填好保存即可自动归入客户档案库。
2. **多维度秒级精准查找与对账汇总**
   - 支持按已创建客户直接筛选，或按 **手机号**（支持前缀/后四位）、**客户姓名**、**公司名称**、**维修日期**（单日精确查找或起止日期区间）及房间号/维修内容综合关键词组合检索。
   - 实时计算当前筛选结果的 **总单数、总金额、已结清金额、待结账金额**，月底给合作公司拉对账单一目了然。
3. **WebDAV 双向无损合并同步**
   - 完整实现 RFC 4918 WebDAV 客户端协议（`PROPFIND` / `MKCOL` 自动建目录 / `GET` / `PUT`），支持 **坚果云**、**Nextcloud**、**Alist / OpenList**、**群晖 NAS** 等所有标准 WebDAV 服务。
   - 采用实体级 `UUID + updated_at + deleted_at` 墓碑合并算法：多端离线修改同步时逐条合并，绝不互相覆盖丢单。
4. **高性能网页端看板（Rust `axum` 单文件服务）**
   - 网页端可直接连接并读取 WebDAV 中同步的 `repair_data.json` 展示历史记录，彻底规避纯浏览器访问坚果云等 WebDAV 时的跨域（CORS）限制；同时也支持直接打开本地同步盘中的 JSON 文件。
   - 支持宽屏多条件筛选、**一键导出 Excel 兼容的 CSV 对账表**、**A4 排版打印对账单**，并**内置标准局域网 WebDAV 服务端点 (`/dav/`)** 与 **安卓端真机交互预览抽屉 (`/mobile/`)**。

---

## 📂 项目目录结构

```text
rjian/
├── crates/
│   └── repair-core/          # 100% Rust 核心引擎（数据模型、多维检索、原子存储、WebDAV 协议与无损合并）
├── android-app/              # 100% Rust 安卓应用（Tauri v2 原生宿主 + Rust WebAssembly 移动端 UI）
│   ├── app-ui/               # Rust (wasm32-unknown-unknown) 移动端响应式界面源码
│   ├── dist/                 # 编译生成的移动端前端与 WASM 产物
│   └── src-tauri/            # Tauri v2 Android / Desktop 原生宿主与系统命令层
├── web-server/               # 高性能网页端服务（Rust Axum + 宽屏数据看板 + 内置 WebDAV 服务端）
│   ├── src/main.rs           # 单文件高性能 HTTP API 与内置 /dav/ WebDAV 服务
│   └── static/               # 网页端宽屏管理看板界面（支持筛选、对账、导出 CSV、A4 打印）
├── scripts/
│   ├── gen-icons.js          # 生成标准 RGBA 应用图标
│   └── build-android-apk.ps1 # 本机一键编译打包 Android APK 脚本
├── .github/workflows/
│   └── build-android-apk.yml # GitHub Actions 云端零配置自动编译 APK 工作流
└── 启动网页端看板.bat          # Windows 双击一键启动网页端与安卓真机预览
```

---

## 🚀 快速开始

### 1. 启动网页端工作台 & 立即预览安卓端界面（已在当前电脑编译就绪）

直接双击项目根目录下的 **`启动网页端看板.bat`**，或在终端执行：

```powershell
.\target\release\repair-web-server.exe
```

启动后在浏览器访问：
- **电脑网页端看板**：`http://127.0.0.1:3080`
- **安卓 App 真机交互预览**：点击网页右上角 **「📱 安卓端预览」**，或用手机/浏览器直接访问 `http://127.0.0.1:3080/mobile/`
- **内置 WebDAV 同步源**：`http://<电脑局域网IP>:3080/dav/`

> 💡 首次打开若数据为空，可点击页面上的 **「✨ 导入示例数据体验」** 立即体验公司客户与个人家电维修的查找与对账效果。

---

### 2. 编译生成安卓安装包 (`.apk`)

由于安卓 APK 交叉编译需要 Android SDK / NDK，本项目同时提供 **云端免环境自动打包** 与 **本地打包** 两种方式：

#### 方式 A：GitHub Actions 云端自动打包（无需在本机安装 10GB Android Studio，推荐）
1. 将本仓库推送到您的 GitHub 仓库（`main` 或 `master` 分支）。
2. 内置工作流 [build-android-apk.yml](.github/workflows/build-android-apk.yml) 会自动配置 JDK 17、Android SDK/NDK 与 Rust 交叉编译链，编译并上传 `repair-tracker-android-apk` 产物，直接下载安装到安卓手机即可。

#### 方式 B：Windows 本机打包
1. 安装 Android Studio（勾选 Android SDK Platform 34 与 **NDK (Side by side)**）及 JDK 17。
2. 在 PowerShell 中执行一键打包脚本：
   ```powershell
   powershell -ExecutionPolicy Bypass -File .\scripts\build-android-apk.ps1
   ```
3. 生成的 APK 位于：`android-app/src-tauri/gen/android/app/build/outputs/apk/`。

---

## ☁️ WebDAV 同步配置说明

### 使用坚果云（推荐公网跨设备同步）
1. 登录坚果云网页版 → 右上角「账户信息」→「安全选项」→「第三方应用管理」→ 添加应用密码。
2. 在 **安卓 App「WebDAV同步」页** 与 **网页端「WebDAV 数据源」页** 填入相同配置：
   - **服务器地址**：`https://dav.jianguoyun.com/dav/`
   - **用户名**：您的坚果云注册邮箱
   - **密码**：刚才生成的 **应用专用密码**
   - **同步目录**：`/RepairTracker/`
3. 在安卓端开启「保存后自动同步」，之后在电脑网页端点击 **「☁️ 读取 WebDAV 数据」** 即可直接呈现手机上保存的所有维修记录。

### 使用网页端内置 WebDAV（免注册局域网直连同步）
1. 在电脑上运行 `启动网页端看板.bat`（假设电脑局域网 IP 为 `192.168.1.100`）。
2. 在安卓 App 的 WebDAV 服务器地址中填写 `http://192.168.1.100:3080/dav/`，目录保持 `/RepairTracker/`，点击同步后电脑网页端即刻自动合并并展示全部记录。
