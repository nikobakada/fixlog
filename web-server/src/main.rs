use std::env;
use std::net::SocketAddr;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path as AxumPath, State};
use axum::http::{header, HeaderMap, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, delete, get, post};
use axum::{Json, Router};
use serde::Serialize;
use tower_http::cors::CorsLayer;
use tower_http::services::ServeDir;

use repair_core::models::{
    RecordFilter, SyncVault, UpsertCustomerInput, UpsertRecordInput, WebDavConfig,
};
use repair_core::storage::{now_ms, LocalStore};
use repair_core::sync::{export_records_csv, merge_vaults};
use repair_core::webdav::{
    pull_from_webdav_into_store, sync_bidirectional, test_webdav_connection,
};

#[derive(Clone)]
struct ServerState {
    store: LocalStore,
    dav_root: PathBuf,
}

#[derive(Serialize)]
struct ApiResp<T: Serialize> {
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    data: Option<T>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

impl<T: Serialize> ApiResp<T> {
    fn success(data: T) -> Json<Self> {
        Json(Self {
            ok: true,
            data: Some(data),
            error: None,
        })
    }
}

fn err_resp<T: Serialize>(msg: impl Into<String>) -> (StatusCode, Json<ApiResp<T>>) {
    (
        StatusCode::BAD_REQUEST,
        Json(ApiResp {
            ok: false,
            data: None,
            error: Some(msg.into()),
        }),
    )
}

#[derive(Serialize)]
struct BootstrapData {
    vault: SyncVault,
    webdav: WebDavConfig,
}

async fn api_bootstrap(State(st): State<Arc<ServerState>>) -> impl IntoResponse {
    // 如果已配置外部 WebDAV 且开启了自动同步，在看板请求或手动刷新时可保持最新
    ApiResp::success(BootstrapData {
        vault: st.store.get_vault_snapshot(),
        webdav: st.store.get_webdav_config(),
    })
}

async fn api_upsert_record(
    State(st): State<Arc<ServerState>>,
    Json(input): Json<UpsertRecordInput>,
) -> Response {
    if let Err(e) = st.store.upsert_record(input) {
        return err_resp::<BootstrapData>(e).into_response();
    }
    sync_local_to_builtin_dav(&st);
    let cfg = st.store.get_webdav_config();
    if cfg.auto_sync && cfg.is_configured() && !is_self_builtin_dav(&cfg.server_url) {
        let _ = sync_bidirectional(&st.store, &cfg, "web-dashboard").await;
    }
    ApiResp::success(BootstrapData {
        vault: st.store.get_vault_snapshot(),
        webdav: st.store.get_webdav_config(),
    })
    .into_response()
}

async fn api_delete_record(
    State(st): State<Arc<ServerState>>,
    AxumPath(id): AxumPath<String>,
) -> Response {
    if let Err(e) = st.store.delete_record(&id) {
        return err_resp::<BootstrapData>(e).into_response();
    }
    sync_local_to_builtin_dav(&st);
    let cfg = st.store.get_webdav_config();
    if cfg.auto_sync && cfg.is_configured() && !is_self_builtin_dav(&cfg.server_url) {
        let _ = sync_bidirectional(&st.store, &cfg, "web-dashboard").await;
    }
    ApiResp::success(BootstrapData {
        vault: st.store.get_vault_snapshot(),
        webdav: st.store.get_webdav_config(),
    })
    .into_response()
}

async fn api_toggle_payment(
    State(st): State<Arc<ServerState>>,
    AxumPath(id): AxumPath<String>,
) -> Response {
    if let Err(e) = st.store.toggle_payment_status(&id) {
        return err_resp::<BootstrapData>(e).into_response();
    }
    sync_local_to_builtin_dav(&st);
    let cfg = st.store.get_webdav_config();
    if cfg.auto_sync && cfg.is_configured() && !is_self_builtin_dav(&cfg.server_url) {
        let _ = sync_bidirectional(&st.store, &cfg, "web-dashboard").await;
    }
    ApiResp::success(BootstrapData {
        vault: st.store.get_vault_snapshot(),
        webdav: st.store.get_webdav_config(),
    })
    .into_response()
}

async fn api_upsert_customer(
    State(st): State<Arc<ServerState>>,
    Json(input): Json<UpsertCustomerInput>,
) -> Response {
    match st.store.upsert_customer(input) {
        Ok(c) => {
            sync_local_to_builtin_dav(&st);
            let cfg = st.store.get_webdav_config();
            if cfg.auto_sync && cfg.is_configured() && !is_self_builtin_dav(&cfg.server_url) {
                let _ = sync_bidirectional(&st.store, &cfg, "web-dashboard").await;
            }
            ApiResp::success(c).into_response()
        }
        Err(e) => err_resp::<serde_json::Value>(e).into_response(),
    }
}

async fn api_delete_customer(
    State(st): State<Arc<ServerState>>,
    AxumPath(id): AxumPath<String>,
) -> Response {
    match st.store.delete_customer(&id) {
        Ok(()) => {
            sync_local_to_builtin_dav(&st);
            let cfg = st.store.get_webdav_config();
            if cfg.auto_sync && cfg.is_configured() && !is_self_builtin_dav(&cfg.server_url) {
                let _ = sync_bidirectional(&st.store, &cfg, "web-dashboard").await;
            }
            ApiResp::success(serde_json::json!({ "deleted": id })).into_response()
        }
        Err(e) => err_resp::<serde_json::Value>(e).into_response(),
    }
}

async fn api_save_webdav_config(
    State(st): State<Arc<ServerState>>,
    Json(cfg): Json<WebDavConfig>,
) -> Response {
    match st.store.save_webdav_config(cfg) {
        Ok(saved) => ApiResp::success(saved).into_response(),
        Err(e) => err_resp::<WebDavConfig>(e).into_response(),
    }
}

async fn api_test_webdav(Json(cfg): Json<WebDavConfig>) -> Response {
    match test_webdav_connection(&cfg).await {
        Ok(msg) => ApiResp::success(msg).into_response(),
        Err(e) => err_resp::<String>(e).into_response(),
    }
}

/// 直接从 WebDAV 拉取同步好的 `repair_data.json` 并刷新网页端展示
async fn api_pull_webdav(
    State(st): State<Arc<ServerState>>,
    maybe_cfg: Option<Json<Option<WebDavConfig>>>,
) -> Response {
    let cfg = if let Some(Json(Some(c))) = maybe_cfg {
        match st.store.save_webdav_config(c) {
            Ok(s) => s,
            Err(e) => return err_resp::<serde_json::Value>(e).into_response(),
        }
    } else {
        st.store.get_webdav_config()
    };

    match pull_from_webdav_into_store(&st.store, &cfg).await {
        Ok(rep) => ApiResp::success(rep).into_response(),
        Err(e) => err_resp::<serde_json::Value>(e).into_response(),
    }
}

/// 与 WebDAV 进行双向无损合并同步
async fn api_sync_webdav(
    State(st): State<Arc<ServerState>>,
    maybe_cfg: Option<Json<Option<WebDavConfig>>>,
) -> Response {
    let cfg = if let Some(Json(Some(c))) = maybe_cfg {
        match st.store.save_webdav_config(c) {
            Ok(s) => s,
            Err(e) => return err_resp::<serde_json::Value>(e).into_response(),
        }
    } else {
        st.store.get_webdav_config()
    };

    match sync_bidirectional(&st.store, &cfg, "web-dashboard").await {
        Ok(rep) => ApiResp::success(rep).into_response(),
        Err(e) => err_resp::<serde_json::Value>(e).into_response(),
    }
}

/// 支持用户在网页端直接上传/拖入从 WebDAV 下载的 `repair_data.json`
async fn api_import_vault_json(
    State(st): State<Arc<ServerState>>,
    Json(incoming): Json<SyncVault>,
) -> Response {
    let local = st.store.get_vault_snapshot();
    let merged = merge_vaults(&local, Some(&incoming), now_ms(), "web-import");
    if let Err(e) = st.store.replace_vault(merged.merged_vault) {
        return err_resp::<BootstrapData>(e).into_response();
    }
    sync_local_to_builtin_dav(&st);
    ApiResp::success(BootstrapData {
        vault: st.store.get_vault_snapshot(),
        webdav: st.store.get_webdav_config(),
    })
    .into_response()
}

async fn api_seed_demo(State(st): State<Arc<ServerState>>) -> Response {
    if let Err(e) = st.store.seed_sample_data() {
        return err_resp::<BootstrapData>(e).into_response();
    }
    sync_local_to_builtin_dav(&st);
    ApiResp::success(BootstrapData {
        vault: st.store.get_vault_snapshot(),
        webdav: st.store.get_webdav_config(),
    })
    .into_response()
}

async fn api_export_csv_text(
    State(st): State<Arc<ServerState>>,
    Json(filter): Json<RecordFilter>,
) -> Response {
    let records = st.store.query_records(&filter);
    let csv = export_records_csv(&records);
    ApiResp::success(csv).into_response()
}

// ======================= 内置轻量级 RFC 4918 WebDAV 服务端点 (`/dav/...`) =======================
// 既方便没有第三方网盘的用户局域网自建同步，也支持安卓端直接把 WebDAV 地址填为 http://<电脑IP>:3080/dav/

fn is_self_builtin_dav(url: &str) -> bool {
    let u = url.trim().to_lowercase();
    (u.contains("127.0.0.1:3080") || u.contains("localhost:3080")) && u.contains("/dav")
}

fn sanitize_rel_path(raw: &str) -> Result<PathBuf, StatusCode> {
    let decoded = percent_decode_utf8(raw);
    let mut clean = PathBuf::new();
    for comp in Path::new(&decoded).components() {
        match comp {
            Component::Normal(seg) => clean.push(seg),
            Component::CurDir | Component::RootDir => {}
            Component::ParentDir | Component::Prefix(_) => return Err(StatusCode::FORBIDDEN),
        }
    }
    Ok(clean)
}

fn percent_decode_utf8(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(h), Some(l)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                out.push((h << 4) | l);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn sync_local_to_builtin_dav(st: &ServerState) {
    let default_dir = st.dav_root.join("RepairTracker");
    let _ = std::fs::create_dir_all(&default_dir);
    if let Ok(json) = serde_json::to_vec_pretty(&st.store.get_vault_snapshot()) {
        let _ = std::fs::write(default_dir.join("repair_data.json"), json);
    }
}

async fn handle_dav_root(
    State(st): State<Arc<ServerState>>,
    method: Method,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    handle_dav_inner(st, String::new(), method, headers, body).await
}

async fn handle_dav_subpath(
    State(st): State<Arc<ServerState>>,
    AxumPath(subpath): AxumPath<String>,
    method: Method,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    handle_dav_inner(st, subpath, method, headers, body).await
}

async fn handle_dav_inner(
    st: Arc<ServerState>,
    subpath: String,
    method: Method,
    _headers: HeaderMap,
    body: Bytes,
) -> Response {
    let rel = match sanitize_rel_path(&subpath) {
        Ok(p) => p,
        Err(code) => return code.into_response(),
    };
    let target = st.dav_root.join(&rel);

    match method.as_str() {
        "OPTIONS" => (
            StatusCode::OK,
            [
                ("DAV", "1, 2"),
                ("MS-Author-Via", "DAV"),
                (
                    "Allow",
                    "OPTIONS, GET, HEAD, PUT, DELETE, MKCOL, PROPFIND",
                ),
            ],
            "",
        )
            .into_response(),

        "PROPFIND" => {
            if !target.exists() {
                return StatusCode::NOT_FOUND.into_response();
            }
            let is_dir = target.is_dir();
            let href = if subpath.is_empty() {
                "/dav/".to_string()
            } else {
                format!("/dav/{}", subpath)
            };
            let restype = if is_dir { "<D:collection/>" } else { "" };
            let xml = format!(
                r#"<?xml version="1.0" encoding="utf-8"?>
<D:multistatus xmlns:D="DAV:">
  <D:response>
    <D:href>{href}</D:href>
    <D:propstat>
      <D:prop>
        <D:resourcetype>{restype}</D:resourcetype>
      </D:prop>
      <D:status>HTTP/1.1 200 OK</D:status>
    </D:propstat>
  </D:response>
</D:multistatus>"#
            );
            (
                StatusCode::MULTI_STATUS,
                [(header::CONTENT_TYPE, "application/xml; charset=utf-8")],
                xml,
            )
                .into_response()
        }

        "MKCOL" => {
            if target.exists() {
                return StatusCode::METHOD_NOT_ALLOWED.into_response();
            }
            match tokio::fs::create_dir_all(&target).await {
                Ok(_) => StatusCode::CREATED.into_response(),
                Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
            }
        }

        "GET" | "HEAD" => {
            if !target.is_file() {
                return StatusCode::NOT_FOUND.into_response();
            }
            if method == Method::HEAD {
                return StatusCode::OK.into_response();
            }
            match tokio::fs::read(&target).await {
                Ok(bytes) => (
                    StatusCode::OK,
                    [(header::CONTENT_TYPE, "application/json; charset=utf-8")],
                    bytes,
                )
                    .into_response(),
                Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
            }
        }

        "PUT" => {
            if let Some(parent) = target.parent() {
                let _ = tokio::fs::create_dir_all(parent).await;
            }
            if tokio::fs::write(&target, &body).await.is_err() {
                return StatusCode::INTERNAL_SERVER_ERROR.into_response();
            }
            // 若上传的是 repair_data.json，自动合并到网页端内存快照，使网页端无需额外操作即可实时看见安卓同步内容！
            if target
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n == "repair_data.json")
            {
                if let Ok(remote_vault) = serde_json::from_slice::<SyncVault>(&body) {
                    let local = st.store.get_vault_snapshot();
                    let merged = merge_vaults(&local, Some(&remote_vault), now_ms(), "dav-put");
                    let _ = st.store.replace_vault(merged.merged_vault.clone());
                    if let Ok(merged_bytes) = serde_json::to_vec_pretty(&merged.merged_vault) {
                        let _ = tokio::fs::write(&target, merged_bytes).await;
                    }
                }
            }
            StatusCode::CREATED.into_response()
        }

        "DELETE" => {
            if target.is_file() {
                let _ = tokio::fs::remove_file(&target).await;
                StatusCode::NO_CONTENT.into_response()
            } else if target.is_dir() {
                let _ = tokio::fs::remove_dir_all(&target).await;
                StatusCode::NO_CONTENT.into_response()
            } else {
                StatusCode::NOT_FOUND.into_response()
            }
        }

        _ => StatusCode::METHOD_NOT_ALLOWED.into_response(),
    }
}

fn resolve_dir_candidates(candidates: &[&str]) -> PathBuf {
    for c in candidates {
        let p = PathBuf::from(c);
        if p.exists() {
            return p;
        }
    }
    PathBuf::from(candidates[0])
}

#[tokio::main]
async fn main() {
    let port: u16 = env::var("PORT")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(3080);

    let data_dir = env::var("REPAIR_DATA_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("data"));
    let dav_root = data_dir.join("dav");
    std::fs::create_dir_all(&dav_root).expect("无法创建内置 WebDAV 目录");

    let store = LocalStore::open(&data_dir).expect("无法初始化维修数据库");

    let state = Arc::new(ServerState { store, dav_root });
    sync_local_to_builtin_dav(&state);

    let web_static_dir = resolve_dir_candidates(&["web-server/static", "static"]);
    let mobile_dist_dir = resolve_dir_candidates(&["android-app/dist", "../android-app/dist"]);

    let app = Router::new()
        .route("/api/bootstrap", get(api_bootstrap))
        .route("/api/records", post(api_upsert_record))
        .route("/api/records/{id}", delete(api_delete_record))
        .route("/api/records/{id}/toggle-payment", post(api_toggle_payment))
        .route("/api/customers", post(api_upsert_customer))
        .route("/api/customers/{id}", delete(api_delete_customer))
        .route("/api/webdav/config", post(api_save_webdav_config))
        .route("/api/webdav/test", post(api_test_webdav))
        .route("/api/webdav/pull", post(api_pull_webdav))
        .route("/api/webdav/sync", post(api_sync_webdav))
        .route("/api/vault/import", post(api_import_vault_json))
        .route("/api/demo/seed", post(api_seed_demo))
        .route("/api/export/csv-text", post(api_export_csv_text))
        .route("/dav", any(handle_dav_root))
        .route("/dav/", any(handle_dav_root))
        .route("/dav/{*subpath}", any(handle_dav_subpath))
        .nest_service("/mobile", ServeDir::new(mobile_dist_dir))
        .fallback_service(ServeDir::new(web_static_dir))
        .layer(CorsLayer::permissive())
        .with_state(state);

    let addr = SocketAddr::from(([0, 0, 0, 0], port));
    println!("==========================================================");
    println!("  🔧 修记 · 维修管家 网页端服务已启动！");
    println!("  📊 电脑网页端数据看板 : http://127.0.0.1:{}", port);
    println!("  📱 安卓端真机交互预览 : http://127.0.0.1:{}/mobile/", port);
    println!("  ☁️ 内置 WebDAV 同步源 : http://127.0.0.1:{}/dav/", port);
    println!("==========================================================");

    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .expect("绑定端口失败，请检查端口是否被占用");
    axum::serve(listener, app).await.expect("Web 服务运行异常");
}
