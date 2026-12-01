use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, State};

use repair_core::models::{
    Customer, RecordFilter, RepairRecord, SyncReport, SyncVault, UpsertCustomerInput,
    UpsertRecordInput, WebDavConfig,
};
use repair_core::storage::LocalStore;
use repair_core::sync::export_records_csv;
use repair_core::webdav::{pull_from_webdav_into_store, sync_bidirectional, test_webdav_connection};

pub struct AppState {
    pub store: LocalStore,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct BootstrapPayload {
    pub vault: SyncVault,
    pub webdav: WebDavConfig,
}

#[tauri::command]
fn bootstrap_state(state: State<'_, AppState>) -> Result<BootstrapPayload, String> {
    Ok(BootstrapPayload {
        vault: state.store.get_vault_snapshot(),
        webdav: state.store.get_webdav_config(),
    })
}

#[tauri::command]
async fn upsert_record(
    state: State<'_, AppState>,
    input: UpsertRecordInput,
) -> Result<BootstrapPayload, String> {
    state.store.upsert_record(input)?;
    let cfg = state.store.get_webdav_config();
    if cfg.auto_sync && cfg.is_configured() {
        let store_clone = state.store.clone();
        let _ = sync_bidirectional(&store_clone, &cfg, "android-rust-app").await;
    }
    Ok(BootstrapPayload {
        vault: state.store.get_vault_snapshot(),
        webdav: state.store.get_webdav_config(),
    })
}

#[tauri::command]
async fn delete_record(
    state: State<'_, AppState>,
    id: String,
) -> Result<BootstrapPayload, String> {
    state.store.delete_record(&id)?;
    let cfg = state.store.get_webdav_config();
    if cfg.auto_sync && cfg.is_configured() {
        let store_clone = state.store.clone();
        let _ = sync_bidirectional(&store_clone, &cfg, "android-rust-app").await;
    }
    Ok(BootstrapPayload {
        vault: state.store.get_vault_snapshot(),
        webdav: state.store.get_webdav_config(),
    })
}

#[tauri::command]
async fn toggle_record_payment(
    state: State<'_, AppState>,
    id: String,
) -> Result<BootstrapPayload, String> {
    state.store.toggle_payment_status(&id)?;
    let cfg = state.store.get_webdav_config();
    if cfg.auto_sync && cfg.is_configured() {
        let store_clone = state.store.clone();
        let _ = sync_bidirectional(&store_clone, &cfg, "android-rust-app").await;
    }
    Ok(BootstrapPayload {
        vault: state.store.get_vault_snapshot(),
        webdav: state.store.get_webdav_config(),
    })
}

#[tauri::command]
async fn upsert_customer(
    state: State<'_, AppState>,
    input: UpsertCustomerInput,
) -> Result<Customer, String> {
    let customer = state.store.upsert_customer(input)?;
    let cfg = state.store.get_webdav_config();
    if cfg.auto_sync && cfg.is_configured() {
        let store_clone = state.store.clone();
        let _ = sync_bidirectional(&store_clone, &cfg, "android-rust-app").await;
    }
    Ok(customer)
}

#[tauri::command]
async fn delete_customer(state: State<'_, AppState>, id: String) -> Result<(), String> {
    state.store.delete_customer(&id)?;
    let cfg = state.store.get_webdav_config();
    if cfg.auto_sync && cfg.is_configured() {
        let store_clone = state.store.clone();
        let _ = sync_bidirectional(&store_clone, &cfg, "android-rust-app").await;
    }
    Ok(())
}

#[tauri::command]
fn query_filtered_records(
    state: State<'_, AppState>,
    filter: RecordFilter,
) -> Result<Vec<RepairRecord>, String> {
    Ok(state.store.query_records(&filter))
}

#[tauri::command]
fn save_webdav_settings(
    state: State<'_, AppState>,
    config: WebDavConfig,
) -> Result<WebDavConfig, String> {
    state.store.save_webdav_config(config)
}

#[tauri::command]
async fn test_webdav(config: WebDavConfig) -> Result<String, String> {
    test_webdav_connection(&config).await
}

#[tauri::command]
async fn sync_webdav_now(
    state: State<'_, AppState>,
    config: Option<WebDavConfig>,
) -> Result<SyncReport, String> {
    let cfg = if let Some(c) = config {
        state.store.save_webdav_config(c)?
    } else {
        state.store.get_webdav_config()
    };
    sync_bidirectional(&state.store, &cfg, "android-rust-app").await
}

#[tauri::command]
async fn pull_webdav_only(state: State<'_, AppState>) -> Result<SyncReport, String> {
    let cfg = state.store.get_webdav_config();
    pull_from_webdav_into_store(&state.store, &cfg).await
}

#[tauri::command]
fn seed_demo_data(state: State<'_, AppState>) -> Result<BootstrapPayload, String> {
    state.store.seed_sample_data()?;
    Ok(BootstrapPayload {
        vault: state.store.get_vault_snapshot(),
        webdav: state.store.get_webdav_config(),
    })
}

#[tauri::command]
fn export_csv_text(state: State<'_, AppState>, filter: RecordFilter) -> Result<String, String> {
    let records = state.store.query_records(&filter);
    Ok(export_records_csv(&records))
}

fn init_store(app: &AppHandle) -> Result<LocalStore, String> {
    let app_dir = app
        .path()
        .app_data_dir()
        .map_err(|e| format!("获取安卓应用数据目录失败: {}", e))?;
    LocalStore::open(app_dir)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            let store = init_store(app.handle())?;
            // 若开启了自动同步且已配置 WebDAV，启动时后台静默同步一次最新数据
            let cfg = store.get_webdav_config();
            if cfg.auto_sync && cfg.is_configured() {
                let bg_store = store.clone();
                tauri::async_runtime::spawn(async move {
                    let _ = sync_bidirectional(&bg_store, &cfg, "android-rust-app").await;
                });
            }
            app.manage(AppState { store });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            bootstrap_state,
            upsert_record,
            delete_record,
            toggle_record_payment,
            upsert_customer,
            delete_customer,
            query_filtered_records,
            save_webdav_settings,
            test_webdav,
            sync_webdav_now,
            pull_webdav_only,
            seed_demo_data,
            export_csv_text,
        ])
        .run(tauri::generate_context!())
        .expect("启动修记 Rust 安卓应用失败");
}
