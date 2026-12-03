use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;
use web_sys::{Headers, HtmlElement, Request, RequestInit, RequestMode, Response};

use repair_core::models::{
    AppSettings, Customer, RecordFilter, RemoteBackupInfo, SyncReport, SyncVault,
    UpsertCustomerInput, UpsertRecordInput, WebDavConfig,
};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BootstrapPayload {
    pub vault: SyncVault,
    pub webdav: WebDavConfig,
    #[serde(default)]
    pub settings: AppSettings,
}

#[derive(Debug, Deserialize)]
struct ApiEnvelope<T> {
    pub ok: bool,
    pub data: Option<T>,
    pub error: Option<String>,
}

/// 检测当前是否运行在 Tauri v2 原生宿主中
pub fn is_tauri_runtime() -> bool {
    let Some(win) = web_sys::window() else {
        return false;
    };
    let tauri_obj = js_sys::Reflect::get(&win, &JsValue::from_str("__TAURI__")).ok();
    tauri_obj.is_some_and(|v| !v.is_undefined() && !v.is_null())
}

fn get_native_bridge() -> Option<JsValue> {
    let win = web_sys::window()?;
    let bridge = js_sys::Reflect::get(&win, &JsValue::from_str("FixLogNative")).ok()?;
    if bridge.is_undefined() || bridge.is_null() {
        None
    } else {
        Some(bridge)
    }
}

/// 跨端安全拨号：在安卓 APK 中直接通过原生 `Intent.ACTION_DIAL` 调起系统拨号盘，绝不用网页打开 `tel:xxx/`
pub fn platform_dial_phone(raw_phone: &str) -> Result<String, String> {
    let cleaned: String = raw_phone
        .chars()
        .filter(|c| {
            c.is_ascii_digit()
                || matches!(*c, '+' | '*' | '#' | ',' | ';' | '-')
        })
        .collect();

    if cleaned.is_empty() {
        return Err("电话号码为空".to_string());
    }

    if let Some(bridge) = get_native_bridge() {
        if let Ok(func_val) = js_sys::Reflect::get(&bridge, &JsValue::from_str("dialPhone")) {
            if let Ok(func) = func_val.dyn_into::<js_sys::Function>() {
                let res = func
                    .call1(&bridge, &JsValue::from_str(&cleaned))
                    .unwrap_or(JsValue::FALSE);
                if res.as_bool().unwrap_or(false) {
                    return Ok(format!("正在调起拨号：{}", cleaned));
                }
            }
        }
    }

    // 若在电脑桌面预览或未注入原生桥接，绝不在 Tauri WebView 内导航 tel:，改为复制号码并在普通手机浏览器下安全唤起
    let _ = platform_copy_text("客户电话", &cleaned);
    if !is_tauri_runtime() {
        if let Some(win) = web_sys::window() {
            let ua = win
                .navigator()
                .user_agent()
                .unwrap_or_default()
                .to_ascii_lowercase();
            if ua.contains("mobile") || ua.contains("android") || ua.contains("iphone") {
                let _ = win
                    .location()
                    .set_href(&format!("tel:{}", cleaned));
                return Ok(format!("正在拨号：{}", cleaned));
            }
        }
    }
    Ok(format!("已复制电话号码：{}", cleaned))
}

/// 跨端复制到系统剪贴板
pub fn platform_copy_text(label: &str, text: &str) -> bool {
    if let Some(bridge) = get_native_bridge() {
        if let Ok(func_val) = js_sys::Reflect::get(&bridge, &JsValue::from_str("copyText")) {
            if let Ok(func) = func_val.dyn_into::<js_sys::Function>() {
                if func
                    .call2(
                        &bridge,
                        &JsValue::from_str(label),
                        &JsValue::from_str(text),
                    )
                    .is_ok()
                {
                    return true;
                }
            }
        }
    }

    if let Some(win) = web_sys::window() {
        let clip = win.navigator().clipboard();
        let _ = clip.write_text(text);
        return true;
    }
    false
}

/// 跨端调起安卓原生分享面板（在桌面浏览器降级为复制到剪贴板）
pub fn platform_share_text(title: &str, text: &str) -> bool {
    if let Some(bridge) = get_native_bridge() {
        if let Ok(func_val) = js_sys::Reflect::get(&bridge, &JsValue::from_str("shareText")) {
            if let Ok(func) = func_val.dyn_into::<js_sys::Function>() {
                if let Ok(res) = func.call2(
                    &bridge,
                    &JsValue::from_str(title),
                    &JsValue::from_str(text),
                ) {
                    if res.as_bool().unwrap_or(false) {
                        return true;
                    }
                }
            }
        }
    }
    let _ = platform_copy_text(title, text);
    false
}

/// 跨端导出文件：在安卓端直接写入系统 `Download/FixLog/` 目录，在网页端触发浏览器下载
pub fn platform_save_export_file(
    filename: &str,
    mime_type: &str,
    content: &str,
) -> Result<String, String> {
    if let Some(bridge) = get_native_bridge() {
        if let Ok(func_val) =
            js_sys::Reflect::get(&bridge, &JsValue::from_str("saveToDownloads"))
        {
            if let Ok(func) = func_val.dyn_into::<js_sys::Function>() {
                if let Ok(res) = func.call3(
                    &bridge,
                    &JsValue::from_str(filename),
                    &JsValue::from_str(mime_type),
                    &JsValue::from_str(content),
                ) {
                    if let Some(s) = res.as_string() {
                        if let Some(path) = s.strip_prefix("OK:") {
                            return Ok(format!("已保存至手机目录：{}", path));
                        } else if let Some(err) = s.strip_prefix("ERR:") {
                            return Err(err.to_string());
                        }
                    }
                }
            }
        }
    }

    // 浏览器预览端 Blob 下载
    let parts = js_sys::Array::new();
    parts.push(&JsValue::from_str(content));
    let bag = web_sys::BlobPropertyBag::new();
    bag.set_type(mime_type);
    let blob = web_sys::Blob::new_with_str_sequence_and_options(&parts, &bag)
        .map_err(|_| "创建导出文件失败".to_string())?;
    let url = web_sys::Url::create_object_url_with_blob(&blob)
        .map_err(|_| "生成下载链接失败".to_string())?;
    if let Some(d) = web_sys::window().and_then(|w| w.document()) {
        if let Ok(a) = d.create_element("a") {
            let _ = a.set_attribute("href", &url);
            let _ = a.set_attribute("download", filename);
            if let Some(html_a) = a.dyn_ref::<HtmlElement>() {
                html_a.click();
            }
        }
    }
    let _ = web_sys::Url::revoke_object_url(&url);
    Ok(format!("已导出文件：{}", filename))
}

fn base64_encode(data: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity((data.len() + 2) / 3 * 4);
    for chunk in data.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[(n >> 18) as usize & 63] as char);
        out.push(TABLE[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            TABLE[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

/// 跨端导出二进制文件（真正的 `.xlsx`）：安卓端 base64 交给原生写入 Download，网页端用 Uint8Array + Blob 下载
pub fn platform_save_export_bytes(
    filename: &str,
    mime_type: &str,
    bytes: &[u8],
) -> Result<String, String> {
    if let Some(bridge) = get_native_bridge() {
        if let Ok(func_val) =
            js_sys::Reflect::get(&bridge, &JsValue::from_str("saveToDownloadsBase64"))
        {
            if let Ok(func) = func_val.dyn_into::<js_sys::Function>() {
                let b64 = base64_encode(bytes);
                if let Ok(res) = func.call3(
                    &bridge,
                    &JsValue::from_str(filename),
                    &JsValue::from_str(mime_type),
                    &JsValue::from_str(&b64),
                ) {
                    if let Some(s) = res.as_string() {
                        if let Some(path) = s.strip_prefix("OK:") {
                            return Ok(format!("已保存至手机目录：{}", path));
                        } else if let Some(err) = s.strip_prefix("ERR:") {
                            return Err(err.to_string());
                        }
                    }
                }
            }
        }
    }

    let u8arr = js_sys::Uint8Array::new_with_length(bytes.len() as u32);
    u8arr.copy_from(bytes);
    let parts = js_sys::Array::new();
    parts.push(&u8arr);
    let bag = web_sys::BlobPropertyBag::new();
    bag.set_type(mime_type);
    let blob = web_sys::Blob::new_with_u8_array_sequence_and_options(&parts, &bag)
        .map_err(|_| "创建导出文件失败".to_string())?;
    let url = web_sys::Url::create_object_url_with_blob(&blob)
        .map_err(|_| "生成下载链接失败".to_string())?;
    if let Some(d) = web_sys::window().and_then(|w| w.document()) {
        if let Ok(a) = d.create_element("a") {
            let _ = a.set_attribute("href", &url);
            let _ = a.set_attribute("download", filename);
            if let Some(html_a) = a.dyn_ref::<HtmlElement>() {
                html_a.click();
            }
        }
    }
    let _ = web_sys::Url::revoke_object_url(&url);
    Ok(format!("已导出文件：{}", filename))
}

/// 导出并调起系统分享（微信 / QQ 等）：安卓端保存后 `ACTION_SEND` 分享，网页端降级为下载
pub fn platform_share_export_bytes(
    filename: &str,
    mime_type: &str,
    bytes: &[u8],
    title: &str,
) -> Result<String, String> {
    if let Some(bridge) = get_native_bridge() {
        if let Ok(func_val) = js_sys::Reflect::get(&bridge, &JsValue::from_str("shareExportFile"))
        {
            if let Ok(func) = func_val.dyn_into::<js_sys::Function>() {
                let b64 = base64_encode(bytes);
                if let Ok(res) = func.call4(
                    &bridge,
                    &JsValue::from_str(filename),
                    &JsValue::from_str(mime_type),
                    &JsValue::from_str(&b64),
                    &JsValue::from_str(title),
                ) {
                    if let Some(s) = res.as_string() {
                        if s.starts_with("OK") {
                            return Ok("已调起分享面板，请选择微信 / QQ 等应用".to_string());
                        } else if let Some(err) = s.strip_prefix("ERR:") {
                            return Err(err.to_string());
                        }
                    }
                }
            }
        }
    }
    platform_save_export_bytes(filename, mime_type, bytes)
}

async fn tauri_invoke<A: Serialize, R: DeserializeOwned>(cmd: &str, args: &A) -> Result<R, String> {
    let win = web_sys::window().ok_or_else(|| "找不到全局 Window".to_string())?;
    let tauri = js_sys::Reflect::get(&win, &JsValue::from_str("__TAURI__"))
        .map_err(|_| "未找到 __TAURI__ 对象".to_string())?;
    let core = js_sys::Reflect::get(&tauri, &JsValue::from_str("core"))
        .map_err(|_| "未找到 __TAURI__.core".to_string())?;
    let invoke_fn: js_sys::Function = js_sys::Reflect::get(&core, &JsValue::from_str("invoke"))
        .map_err(|_| "未找到 invoke 函数".to_string())?
        .dyn_into()
        .map_err(|_| "invoke 不是合法函数".to_string())?;

    let args_json = serde_json::to_string(args).map_err(|e| e.to_string())?;
    let args_js = js_sys::JSON::parse(&args_json).map_err(|_| "序列化参数失败".to_string())?;

    let promise: js_sys::Promise = invoke_fn
        .call2(&core, &JsValue::from_str(cmd), &args_js)
        .map_err(js_err_to_string)?
        .dyn_into()
        .map_err(|_| "返回值不是 Promise".to_string())?;

    let result_js = JsFuture::from(promise).await.map_err(js_err_to_string)?;

    let json_str: String = js_sys::JSON::stringify(&result_js)
        .map_err(|_| "序列化响应结果失败".to_string())?
        .into();

    serde_json::from_str(&json_str).map_err(|e| format!("解析响应 JSON 失败: {}", e))
}

async fn http_json<B: Serialize, R: DeserializeOwned>(
    method: &str,
    path: &str,
    body: Option<&B>,
) -> Result<R, String> {
    let win = web_sys::window().ok_or_else(|| "找不到全局 Window".to_string())?;
    let opts = RequestInit::new();
    opts.set_method(method);
    opts.set_mode(RequestMode::SameOrigin);

    let headers = Headers::new().map_err(|_| "创建 Headers 失败".to_string())?;
    headers
        .set("Accept", "application/json")
        .map_err(|_| "设置 Accept 失败".to_string())?;

    if let Some(b) = body {
        headers
            .set("Content-Type", "application/json")
            .map_err(|_| "设置 Content-Type 失败".to_string())?;
        let payload = serde_json::to_string(b).map_err(|e| e.to_string())?;
        opts.set_body(&JsValue::from_str(&payload));
    }
    opts.set_headers(&headers);

    let req = Request::new_with_str_and_init(path, &opts)
        .map_err(|_| format!("构建请求 {} 失败", path))?;

    let resp_val = JsFuture::from(win.fetch_with_request(&req))
        .await
        .map_err(|e| format!("网络请求失败: {}", js_err_to_string(e)))?;
    let resp: Response = resp_val
        .dyn_into()
        .map_err(|_| "转换 Response 失败".to_string())?;

    let text_js = JsFuture::from(resp.text().map_err(|_| "读取响应体失败".to_string())?)
        .await
        .map_err(js_err_to_string)?;
    let text = text_js.as_string().unwrap_or_default();

    let env: ApiEnvelope<R> = serde_json::from_str(&text)
        .map_err(|e| format!("解析接口返回失败: {} ({})", e, text))?;

    if env.ok {
        env.data.ok_or_else(|| "接口未返回有效数据".to_string())
    } else {
        Err(env.error.unwrap_or_else(|| "操作失败".to_string()))
    }
}

fn js_err_to_string(val: JsValue) -> String {
    if let Some(s) = val.as_string() {
        return s;
    }
    if let Ok(msg) = js_sys::Reflect::get(&val, &JsValue::from_str("message")) {
        if let Some(s) = msg.as_string() {
            return s;
        }
    }
    js_sys::JSON::stringify(&val)
        .ok()
        .and_then(|s| s.as_string())
        .unwrap_or_else(|| "未知错误".to_string())
}

#[derive(Serialize)]
struct EmptyArgs {}

#[derive(Serialize)]
struct InputWrapper<T> {
    input: T,
}

#[derive(Serialize)]
struct IdWrapper<'a> {
    id: &'a str,
}

#[derive(Serialize)]
struct FilenameWrapper<'a> {
    filename: &'a str,
}

#[derive(Serialize)]
struct ConfigWrapper<'a> {
    config: &'a WebDavConfig,
}

#[derive(Serialize)]
struct OptionalConfigWrapper<'a> {
    config: Option<&'a WebDavConfig>,
}

#[derive(Serialize)]
struct SettingsWrapper<'a> {
    settings: &'a AppSettings,
}

#[derive(Serialize)]
struct VaultWrapper<'a> {
    vault: &'a SyncVault,
}

#[derive(Serialize)]
struct FilterWrapper<'a> {
    filter: &'a RecordFilter,
}

pub async fn api_bootstrap() -> Result<BootstrapPayload, String> {
    if is_tauri_runtime() {
        tauri_invoke("bootstrap_state", &EmptyArgs {}).await
    } else {
        http_json::<EmptyArgs, BootstrapPayload>("GET", "/api/bootstrap", None).await
    }
}

pub async fn api_upsert_record(input: UpsertRecordInput) -> Result<BootstrapPayload, String> {
    if is_tauri_runtime() {
        tauri_invoke("upsert_record", &InputWrapper { input }).await
    } else {
        http_json("POST", "/api/records", Some(&input)).await
    }
}

pub async fn api_delete_record(id: &str) -> Result<BootstrapPayload, String> {
    if is_tauri_runtime() {
        tauri_invoke("delete_record", &IdWrapper { id }).await
    } else {
        http_json::<EmptyArgs, BootstrapPayload>("DELETE", &format!("/api/records/{}", id), None)
            .await
    }
}

pub async fn api_restore_record(id: &str) -> Result<BootstrapPayload, String> {
    if is_tauri_runtime() {
        tauri_invoke("restore_record", &IdWrapper { id }).await
    } else {
        http_json::<EmptyArgs, BootstrapPayload>(
            "POST",
            &format!("/api/records/{}/restore", id),
            None,
        )
        .await
    }
}

pub async fn api_permanent_delete_record(id: &str) -> Result<BootstrapPayload, String> {
    if is_tauri_runtime() {
        tauri_invoke("permanent_delete_record", &IdWrapper { id }).await
    } else {
        http_json::<EmptyArgs, BootstrapPayload>(
            "DELETE",
            &format!("/api/records/{}/permanent", id),
            None,
        )
        .await
    }
}

pub async fn api_toggle_payment(id: &str) -> Result<BootstrapPayload, String> {
    if is_tauri_runtime() {
        tauri_invoke("toggle_record_payment", &IdWrapper { id }).await
    } else {
        http_json::<EmptyArgs, BootstrapPayload>(
            "POST",
            &format!("/api/records/{}/toggle-payment", id),
            None,
        )
        .await
    }
}

pub async fn api_settle_customer_unpaid(id: &str) -> Result<BootstrapPayload, String> {
    if is_tauri_runtime() {
        tauri_invoke("settle_customer_unpaid", &IdWrapper { id }).await
    } else {
        http_json::<EmptyArgs, BootstrapPayload>(
            "POST",
            &format!("/api/customers/{}/settle-unpaid", id),
            None,
        )
        .await
    }
}

pub async fn api_upsert_customer(input: UpsertCustomerInput) -> Result<Customer, String> {
    if is_tauri_runtime() {
        tauri_invoke("upsert_customer", &InputWrapper { input }).await
    } else {
        http_json("POST", "/api/customers", Some(&input)).await
    }
}

pub async fn api_delete_customer(id: &str) -> Result<(), String> {
    if is_tauri_runtime() {
        let _: serde_json::Value = tauri_invoke("delete_customer", &IdWrapper { id }).await?;
        Ok(())
    } else {
        let _: serde_json::Value = http_json::<EmptyArgs, serde_json::Value>(
            "DELETE",
            &format!("/api/customers/{}", id),
            None,
        )
        .await?;
        Ok(())
    }
}

pub async fn api_restore_customer(id: &str) -> Result<BootstrapPayload, String> {
    if is_tauri_runtime() {
        tauri_invoke("restore_customer", &IdWrapper { id }).await
    } else {
        http_json::<EmptyArgs, BootstrapPayload>(
            "POST",
            &format!("/api/customers/{}/restore", id),
            None,
        )
        .await
    }
}

pub async fn api_permanent_delete_customer(id: &str) -> Result<BootstrapPayload, String> {
    if is_tauri_runtime() {
        tauri_invoke("permanent_delete_customer", &IdWrapper { id }).await
    } else {
        http_json::<EmptyArgs, BootstrapPayload>(
            "DELETE",
            &format!("/api/customers/{}/permanent", id),
            None,
        )
        .await
    }
}

pub async fn api_empty_trash() -> Result<BootstrapPayload, String> {
    if is_tauri_runtime() {
        tauri_invoke("empty_trash", &EmptyArgs {}).await
    } else {
        http_json("POST", "/api/trash/empty", Some(&EmptyArgs {})).await
    }
}

pub async fn api_save_settings(settings: &AppSettings) -> Result<AppSettings, String> {
    if is_tauri_runtime() {
        tauri_invoke("save_app_settings", &SettingsWrapper { settings }).await
    } else {
        http_json("POST", "/api/settings", Some(settings)).await
    }
}

pub async fn api_save_webdav(config: &WebDavConfig) -> Result<WebDavConfig, String> {
    if is_tauri_runtime() {
        tauri_invoke("save_webdav_settings", &ConfigWrapper { config }).await
    } else {
        http_json("POST", "/api/webdav/config", Some(config)).await
    }
}

pub async fn api_test_webdav(config: &WebDavConfig) -> Result<String, String> {
    if is_tauri_runtime() {
        tauri_invoke("test_webdav", &ConfigWrapper { config }).await
    } else {
        http_json("POST", "/api/webdav/test", Some(config)).await
    }
}

pub async fn api_sync_webdav(config: Option<&WebDavConfig>) -> Result<SyncReport, String> {
    if is_tauri_runtime() {
        tauri_invoke("sync_webdav_now", &OptionalConfigWrapper { config }).await
    } else {
        http_json("POST", "/api/webdav/sync", config).await
    }
}

pub async fn api_list_webdav_backups() -> Result<Vec<RemoteBackupInfo>, String> {
    if is_tauri_runtime() {
        tauri_invoke("list_webdav_backups", &EmptyArgs {}).await
    } else {
        http_json::<EmptyArgs, Vec<RemoteBackupInfo>>("GET", "/api/webdav/backups", None).await
    }
}

pub async fn api_create_webdav_backup() -> Result<Vec<RemoteBackupInfo>, String> {
    if is_tauri_runtime() {
        tauri_invoke("create_webdav_backup_now", &EmptyArgs {}).await
    } else {
        http_json("POST", "/api/webdav/backup-now", Some(&EmptyArgs {})).await
    }
}

pub async fn api_restore_webdav_backup(filename: &str) -> Result<SyncReport, String> {
    if is_tauri_runtime() {
        tauri_invoke("restore_webdav_backup", &FilenameWrapper { filename }).await
    } else {
        http_json(
            "POST",
            "/api/webdav/restore",
            Some(&FilenameWrapper { filename }),
        )
        .await
    }
}

pub async fn api_import_vault(vault: &SyncVault) -> Result<BootstrapPayload, String> {
    if is_tauri_runtime() {
        tauri_invoke("import_vault_json", &VaultWrapper { vault }).await
    } else {
        http_json("POST", "/api/vault/import", Some(vault)).await
    }
}

pub async fn api_purge_tombstones() -> Result<BootstrapPayload, String> {
    if is_tauri_runtime() {
        tauri_invoke("purge_tombstones", &EmptyArgs {}).await
    } else {
        http_json("POST", "/api/data/purge", Some(&EmptyArgs {})).await
    }
}

pub async fn api_clear_all_data() -> Result<BootstrapPayload, String> {
    if is_tauri_runtime() {
        tauri_invoke("clear_all_data", &EmptyArgs {}).await
    } else {
        http_json("POST", "/api/data/clear", Some(&EmptyArgs {})).await
    }
}

pub async fn api_seed_demo() -> Result<BootstrapPayload, String> {
    if is_tauri_runtime() {
        tauri_invoke("seed_demo_data", &EmptyArgs {}).await
    } else {
        http_json("POST", "/api/demo/seed", Some(&EmptyArgs {})).await
    }
}

pub async fn api_export_csv(filter: &RecordFilter) -> Result<String, String> {
    if is_tauri_runtime() {
        tauri_invoke("export_csv_text", &FilterWrapper { filter }).await
    } else {
        http_json("POST", "/api/export/csv-text", Some(filter)).await
    }
}
