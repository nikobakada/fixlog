use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;
use web_sys::{Headers, Request, RequestInit, RequestMode, Response};

use repair_core::models::{
    Customer, RecordFilter, SyncReport, SyncVault, UpsertCustomerInput, UpsertRecordInput,
    WebDavConfig,
};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BootstrapPayload {
    pub vault: SyncVault,
    pub webdav: WebDavConfig,
}

#[derive(Debug, Deserialize)]
struct ApiEnvelope<T> {
    pub ok: bool,
    pub data: Option<T>,
    pub error: Option<String>,
}

/// 检测当前是否运行在 Tauri v2 原生宿主（Android APK / 桌面端）中
pub fn is_tauri_runtime() -> bool {
    let Some(win) = web_sys::window() else {
        return false;
    };
    let tauri_obj = js_sys::Reflect::get(&win, &JsValue::from_str("__TAURI__")).ok();
    tauri_obj.map_or(false, |v| !v.is_undefined() && !v.is_null())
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
        .map_err(|e| js_err_to_string(e))?
        .dyn_into()
        .map_err(|_| "返回值不是 Promise".to_string())?;

    let result_js = JsFuture::from(promise)
        .await
        .map_err(|e| js_err_to_string(e))?;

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
        .map_err(|e| js_err_to_string(e))?;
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
struct ConfigWrapper<'a> {
    config: &'a WebDavConfig,
}

#[derive(Serialize)]
struct OptionalConfigWrapper<'a> {
    config: Option<&'a WebDavConfig>,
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
        http_json::<EmptyArgs, BootstrapPayload>(
            "DELETE",
            &format!("/api/records/{}", id),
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
