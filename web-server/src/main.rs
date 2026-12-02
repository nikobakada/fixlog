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
use serde::{Deserialize, Serialize};
use tower_http::cors::CorsLayer;
use tower_http::services::ServeDir;

use repair_core::models::{
    AppSettings, RecordFilter, RemoteBackupInfo, SyncVault, UpsertCustomerInput, UpsertRecordInput,
    WebDavConfig,
};
use repair_core::storage::{now_ms, LocalStore};
use repair_core::sync::{export_records_csv, merge_vaults};
use repair_core::webdav::{
    create_remote_backup_now, list_remote_backups, pull_from_webdav_into_store,
    restore_remote_backup, sync_bidirectional, test_webdav_connection,
};

#[derive(Clone)]
struct ServerState {
    store: LocalStore,
    dav_root: PathBuf,
    sync_lock: Arc<tokio::sync::Mutex<()>>,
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
    settings: AppSettings,
}

impl ServerState {
    fn snapshot_bootstrap(&self) -> BootstrapData {
        BootstrapData {
            vault: self.store.get_vault_snapshot(),
            webdav: self.store.get_webdav_config(),
            settings: self.store.get_app_settings(),
        }
    }

    fn spawn_auto_sync_if_needed(self: &Arc<Self>) {
        let cfg = self.store.get_webdav_config();
        if cfg.auto_sync && cfg.is_configured() && !is_self_builtin_dav(&cfg.server_url) {
            let st = self.clone();
            tokio::spawn(async move {
                let _g = st.sync_lock.lock().await;
                let _ = sync_bidirectional(&st.store, &cfg, "web-dashboard").await;
            });
        }
    }
}

async fn api_bootstrap(State(st): State<Arc<ServerState>>) -> impl IntoResponse {
    ApiResp::success(st.snapshot_bootstrap())
}

async fn api_upsert_record(
    State(st): State<Arc<ServerState>>,
    Json(input): Json<UpsertRecordInput>,
) -> Response {
    if let Err(e) = st.store.upsert_record(input) {
        return err_resp::<BootstrapData>(e).into_response();
    }
    sync_local_to_builtin_dav(&st);
    st.spawn_auto_sync_if_needed();
    ApiResp::success(st.snapshot_bootstrap()).into_response()
}

async fn api_delete_record(
    State(st): State<Arc<ServerState>>,
    AxumPath(id): AxumPath<String>,
) -> Response {
    if let Err(e) = st.store.delete_record(&id) {
        return err_resp::<BootstrapData>(e).into_response();
    }
    sync_local_to_builtin_dav(&st);
    st.spawn_auto_sync_if_needed();
    ApiResp::success(st.snapshot_bootstrap()).into_response()
}

async fn api_restore_record(
    State(st): State<Arc<ServerState>>,
    AxumPath(id): AxumPath<String>,
) -> Response {
    if let Err(e) = st.store.restore_record(&id) {
        return err_resp::<BootstrapData>(e).into_response();
    }
    sync_local_to_builtin_dav(&st);
    st.spawn_auto_sync_if_needed();
    ApiResp::success(st.snapshot_bootstrap()).into_response()
}

async fn api_permanent_delete_record(
    State(st): State<Arc<ServerState>>,
    AxumPath(id): AxumPath<String>,
) -> Response {
    if let Err(e) = st.store.permanent_delete_record(&id) {
        return err_resp::<BootstrapData>(e).into_response();
    }
    sync_local_to_builtin_dav(&st);
    st.spawn_auto_sync_if_needed();
    ApiResp::success(st.snapshot_bootstrap()).into_response()
}

async fn api_toggle_payment(
    State(st): State<Arc<ServerState>>,
    AxumPath(id): AxumPath<String>,
) -> Response {
    if let Err(e) = st.store.toggle_payment_status(&id) {
        return err_resp::<BootstrapData>(e).into_response();
    }
    sync_local_to_builtin_dav(&st);
    st.spawn_auto_sync_if_needed();
    ApiResp::success(st.snapshot_bootstrap()).into_response()
}

async fn api_settle_customer_unpaid(
    State(st): State<Arc<ServerState>>,
    AxumPath(id): AxumPath<String>,
) -> Response {
    if let Err(e) = st.store.settle_customer_unpaid(&id) {
        return err_resp::<BootstrapData>(e).into_response();
    }
    sync_local_to_builtin_dav(&st);
    st.spawn_auto_sync_if_needed();
    ApiResp::success(st.snapshot_bootstrap()).into_response()
}

async fn api_upsert_customer(
    State(st): State<Arc<ServerState>>,
    Json(input): Json<UpsertCustomerInput>,
) -> Response {
    match st.store.upsert_customer(input) {
        Ok(c) => {
            sync_local_to_builtin_dav(&st);
            st.spawn_auto_sync_if_needed();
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
            st.spawn_auto_sync_if_needed();
            ApiResp::success(serde_json::json!({ "deleted": id })).into_response()
        }
        Err(e) => err_resp::<serde_json::Value>(e).into_response(),
    }
}

async fn api_restore_customer(
    State(st): State<Arc<ServerState>>,
    AxumPath(id): AxumPath<String>,
) -> Response {
    if let Err(e) = st.store.restore_customer(&id) {
        return err_resp::<BootstrapData>(e).into_response();
    }
    sync_local_to_builtin_dav(&st);
    st.spawn_auto_sync_if_needed();
    ApiResp::success(st.snapshot_bootstrap()).into_response()
}

async fn api_permanent_delete_customer(
    State(st): State<Arc<ServerState>>,
    AxumPath(id): AxumPath<String>,
) -> Response {
    if let Err(e) = st.store.permanent_delete_customer(&id) {
        return err_resp::<BootstrapData>(e).into_response();
    }
    sync_local_to_builtin_dav(&st);
    st.spawn_auto_sync_if_needed();
    ApiResp::success(st.snapshot_bootstrap()).into_response()
}

async fn api_empty_trash(State(st): State<Arc<ServerState>>) -> Response {
    if let Err(e) = st.store.empty_trash() {
        return err_resp::<BootstrapData>(e).into_response();
    }
    sync_local_to_builtin_dav(&st);
    st.spawn_auto_sync_if_needed();
    ApiResp::success(st.snapshot_bootstrap()).into_response()
}

async fn api_save_settings(
    State(st): State<Arc<ServerState>>,
    Json(settings): Json<AppSettings>,
) -> Response {
    match st.store.save_app_settings(settings) {
        Ok(saved) => ApiResp::success(saved).into_response(),
        Err(e) => err_resp::<AppSettings>(e).into_response(),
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

async fn api_pull_webdav(
    State(st): State<Arc<ServerState>>,
    maybe_cfg: Option<Json<Option<WebDavConfig>>>,
) -> Response {
    let _g = st.sync_lock.lock().await;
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

async fn api_sync_webdav(
    State(st): State<Arc<ServerState>>,
    maybe_cfg: Option<Json<Option<WebDavConfig>>>,
) -> Response {
    let _g = st.sync_lock.lock().await;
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

async fn api_list_webdav_backups(State(st): State<Arc<ServerState>>) -> Response {
    let cfg = st.store.get_webdav_config();
    match list_remote_backups(&cfg).await {
        Ok(list) => ApiResp::success(list).into_response(),
        Err(e) => err_resp::<Vec<RemoteBackupInfo>>(e).into_response(),
    }
}

async fn api_create_webdav_backup(State(st): State<Arc<ServerState>>) -> Response {
    let _g = st.sync_lock.lock().await;
    let cfg = st.store.get_webdav_config();
    match create_remote_backup_now(&st.store, &cfg, "web-dashboard").await {
        Ok(list) => ApiResp::success(list).into_response(),
        Err(e) => err_resp::<Vec<RemoteBackupInfo>>(e).into_response(),
    }
}

#[derive(Deserialize)]
struct RestoreReq {
    filename: String,
}

async fn api_restore_webdav_backup(
    State(st): State<Arc<ServerState>>,
    Json(req): Json<RestoreReq>,
) -> Response {
    let _g = st.sync_lock.lock().await;
    let cfg = st.store.get_webdav_config();
    match restore_remote_backup(&st.store, &cfg, &req.filename, "web-dashboard").await {
        Ok(rep) => {
            sync_local_to_builtin_dav(&st);
            ApiResp::success(rep).into_response()
        }
        Err(e) => err_resp::<serde_json::Value>(e).into_response(),
    }
}

async fn api_import_vault_json(
    State(st): State<Arc<ServerState>>,
    Json(incoming): Json<SyncVault>,
) -> Response {
    if let Err(e) = st.store.import_and_merge_vault(incoming, "web-import") {
        return err_resp::<BootstrapData>(e).into_response();
    }
    sync_local_to_builtin_dav(&st);
    ApiResp::success(st.snapshot_bootstrap()).into_response()
}

async fn api_purge_tombstones(State(st): State<Arc<ServerState>>) -> Response {
    if let Err(e) = st.store.purge_deleted_tombstones() {
        return err_resp::<BootstrapData>(e).into_response();
    }
    sync_local_to_builtin_dav(&st);
    ApiResp::success(st.snapshot_bootstrap()).into_response()
}

async fn api_clear_all_data(State(st): State<Arc<ServerState>>) -> Response {
    if let Err(e) = st.store.clear_all_local_data() {
        return err_resp::<BootstrapData>(e).into_response();
    }
    sync_local_to_builtin_dav(&st);
    ApiResp::success(st.snapshot_bootstrap()).into_response()
}

async fn api_seed_demo(State(st): State<Arc<ServerState>>) -> Response {
    if let Err(e) = st.store.seed_sample_data() {
        return err_resp::<BootstrapData>(e).into_response();
    }
    sync_local_to_builtin_dav(&st);
    ApiResp::success(st.snapshot_bootstrap()).into_response()
}

async fn api_export_csv_text(
    State(st): State<Arc<ServerState>>,
    Json(filter): Json<RecordFilter>,
) -> Response {
    let records = st.store.query_records(&filter);
    let csv = export_records_csv(&records);
    ApiResp::success(csv).into_response()
}

// ======================= 内置标准 RFC 4918 WebDAV 服务端点 (`/dav/...`) =======================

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

fn encode_href_seg(seg: &str) -> String {
    let mut out = String::with_capacity(seg.len());
    for b in seg.as_bytes() {
        match *b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*b as char);
            }
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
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
    let default_dir = st.dav_root.join("FixLog");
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
    headers: HeaderMap,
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
            let depth = headers
                .get("Depth")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("1")
                .trim();

            let base_href = if subpath.trim_matches('/').is_empty() {
                "/dav/".to_string()
            } else if is_dir {
                format!("/dav/{}/", subpath.trim_matches('/'))
            } else {
                format!("/dav/{}", subpath.trim_matches('/'))
            };

            let mut responses = String::new();
            let self_type = if is_dir { "<D:collection/>" } else { "" };
            let self_len = if !is_dir {
                std::fs::metadata(&target)
                    .map(|m| format!("<D:getcontentlength>{}</D:getcontentlength>", m.len()))
                    .unwrap_or_default()
            } else {
                String::new()
            };

            responses.push_str(&format!(
                r#"  <D:response>
    <D:href>{base_href}</D:href>
    <D:propstat>
      <D:prop>
        <D:resourcetype>{self_type}</D:resourcetype>
        {self_len}
      </D:prop>
      <D:status>HTTP/1.1 200 OK</D:status>
    </D:propstat>
  </D:response>
"#
            ));

            if is_dir && depth != "0" {
                if let Ok(read_dir) = std::fs::read_dir(&target) {
                    for entry in read_dir.flatten() {
                        let fname = entry.file_name().to_string_lossy().to_string();
                        if let Ok(meta) = entry.metadata() {
                            let child_is_dir = meta.is_dir();
                            let child_href = if child_is_dir {
                                format!("{}{}/", base_href, encode_href_seg(&fname))
                            } else {
                                format!("{}{}", base_href, encode_href_seg(&fname))
                            };
                            let c_type = if child_is_dir { "<D:collection/>" } else { "" };
                            let c_len = if !child_is_dir {
                                format!("<D:getcontentlength>{}</D:getcontentlength>", meta.len())
                            } else {
                                String::new()
                            };
                            responses.push_str(&format!(
                                r#"  <D:response>
    <D:href>{child_href}</D:href>
    <D:propstat>
      <D:prop>
        <D:resourcetype>{c_type}</D:resourcetype>
        {c_len}
      </D:prop>
      <D:status>HTTP/1.1 200 OK</D:status>
    </D:propstat>
  </D:response>
"#
                            ));
                        }
                    }
                }
            }

            let xml = format!(
                r#"<?xml version="1.0" encoding="utf-8"?>
<D:multistatus xmlns:D="DAV:">
{responses}</D:multistatus>"#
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

    let state = Arc::new(ServerState {
        store,
        dav_root,
        sync_lock: Arc::new(tokio::sync::Mutex::new(())),
    });
    sync_local_to_builtin_dav(&state);

    let web_static_dir = resolve_dir_candidates(&["web-server/static", "static"]);
    let mobile_dist_dir = resolve_dir_candidates(&["android-app/dist", "../android-app/dist"]);

    let app = Router::new()
        .route("/api/bootstrap", get(api_bootstrap))
        .route("/api/records", post(api_upsert_record))
        .route("/api/records/{id}", delete(api_delete_record))
        .route("/api/records/{id}/restore", post(api_restore_record))
        .route("/api/records/{id}/permanent", delete(api_permanent_delete_record))
        .route("/api/records/{id}/toggle-payment", post(api_toggle_payment))
        .route("/api/customers", post(api_upsert_customer))
        .route("/api/customers/{id}", delete(api_delete_customer))
        .route("/api/customers/{id}/restore", post(api_restore_customer))
        .route("/api/customers/{id}/permanent", delete(api_permanent_delete_customer))
        .route("/api/trash/empty", post(api_empty_trash))
        .route(
            "/api/customers/{id}/settle-unpaid",
            post(api_settle_customer_unpaid),
        )
        .route("/api/settings", post(api_save_settings))
        .route("/api/webdav/config", post(api_save_webdav_config))
        .route("/api/webdav/test", post(api_test_webdav))
        .route("/api/webdav/pull", post(api_pull_webdav))
        .route("/api/webdav/sync", post(api_sync_webdav))
        .route("/api/webdav/backups", get(api_list_webdav_backups))
        .route("/api/webdav/backup-now", post(api_create_webdav_backup))
        .route("/api/webdav/restore", post(api_restore_webdav_backup))
        .route("/api/vault/import", post(api_import_vault_json))
        .route("/api/data/purge", post(api_purge_tombstones))
        .route("/api/data/clear", post(api_clear_all_data))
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
    println!("  FixLog Web Dashboard & Built-in WebDAV Server Started");
    println!("  Web Dashboard : http://127.0.0.1:{}", port);
    println!("  Mobile App UI : http://127.0.0.1:{}/mobile/", port);
    println!("  Built-in DAV  : http://127.0.0.1:{}/dav/", port);
    println!("==========================================================");

    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .expect("绑定端口失败，请检查端口是否被占用");
    axum::serve(listener, app).await.expect("Web 服务运行异常");
}
