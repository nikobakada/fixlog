use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, State};

use repair_core::models::{
    AppSettings, Customer, RecordFilter, RemoteBackupInfo, RepairRecord, SyncReport, SyncVault,
    UpsertCustomerInput, UpsertRecordInput, WebDavConfig,
};
use repair_core::storage::LocalStore;
use repair_core::sync::export_records_csv;
use repair_core::webdav::{
    create_remote_backup_now, list_remote_backups, pull_from_webdav_into_store,
    restore_remote_backup, sync_bidirectional, test_webdav_connection,
};

pub struct AppState {
    pub store: LocalStore,
    pub sync_lock: tauri::async_runtime::Mutex<()>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct BootstrapPayload {
    pub vault: SyncVault,
    pub webdav: WebDavConfig,
    #[serde(default)]
    pub settings: AppSettings,
}

impl AppState {
    fn snapshot_payload(&self) -> BootstrapPayload {
        BootstrapPayload {
            vault: self.store.get_vault_snapshot(),
            webdav: self.store.get_webdav_config(),
            settings: self.store.get_app_settings(),
        }
    }
}

#[tauri::command]
fn bootstrap_state(state: State<'_, AppState>) -> Result<BootstrapPayload, String> {
    Ok(state.snapshot_payload())
}

#[tauri::command]
fn upsert_record(
    state: State<'_, AppState>,
    input: UpsertRecordInput,
) -> Result<BootstrapPayload, String> {
    state.store.upsert_record(input)?;
    Ok(state.snapshot_payload())
}

#[tauri::command]
fn delete_record(state: State<'_, AppState>, id: String) -> Result<BootstrapPayload, String> {
    state.store.delete_record(&id)?;
    Ok(state.snapshot_payload())
}

#[tauri::command]
fn restore_record(state: State<'_, AppState>, id: String) -> Result<BootstrapPayload, String> {
    state.store.restore_record(&id)?;
    Ok(state.snapshot_payload())
}

#[tauri::command]
fn permanent_delete_record(
    state: State<'_, AppState>,
    id: String,
) -> Result<BootstrapPayload, String> {
    state.store.permanent_delete_record(&id)?;
    Ok(state.snapshot_payload())
}

#[tauri::command]
fn toggle_record_payment(
    state: State<'_, AppState>,
    id: String,
) -> Result<BootstrapPayload, String> {
    state.store.toggle_payment_status(&id)?;
    Ok(state.snapshot_payload())
}

#[tauri::command]
fn settle_customer_unpaid(
    state: State<'_, AppState>,
    id: String,
) -> Result<BootstrapPayload, String> {
    state.store.settle_customer_unpaid(&id)?;
    Ok(state.snapshot_payload())
}

#[tauri::command]
fn upsert_customer(
    state: State<'_, AppState>,
    input: UpsertCustomerInput,
) -> Result<Customer, String> {
    state.store.upsert_customer(input)
}

#[tauri::command]
fn delete_customer(state: State<'_, AppState>, id: String) -> Result<(), String> {
    state.store.delete_customer(&id)
}

#[tauri::command]
fn restore_customer(state: State<'_, AppState>, id: String) -> Result<BootstrapPayload, String> {
    state.store.restore_customer(&id)?;
    Ok(state.snapshot_payload())
}

#[tauri::command]
fn permanent_delete_customer(
    state: State<'_, AppState>,
    id: String,
) -> Result<BootstrapPayload, String> {
    state.store.permanent_delete_customer(&id)?;
    Ok(state.snapshot_payload())
}

#[tauri::command]
fn empty_trash(state: State<'_, AppState>) -> Result<BootstrapPayload, String> {
    state.store.empty_trash()?;
    Ok(state.snapshot_payload())
}

#[tauri::command]
fn query_filtered_records(
    state: State<'_, AppState>,
    filter: RecordFilter,
) -> Result<Vec<RepairRecord>, String> {
    Ok(state.store.query_records(&filter))
}

#[tauri::command]
fn save_app_settings(
    state: State<'_, AppState>,
    settings: AppSettings,
) -> Result<AppSettings, String> {
    state.store.save_app_settings(settings)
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
    let _guard = state.sync_lock.lock().await;
    let cfg = if let Some(c) = config {
        state.store.save_webdav_config(c)?
    } else {
        state.store.get_webdav_config()
    };
    sync_bidirectional(&state.store, &cfg, "android-rust-app").await
}

#[tauri::command]
async fn pull_webdav_only(state: State<'_, AppState>) -> Result<SyncReport, String> {
    let _guard = state.sync_lock.lock().await;
    let cfg = state.store.get_webdav_config();
    pull_from_webdav_into_store(&state.store, &cfg).await
}

#[tauri::command]
async fn list_webdav_backups(state: State<'_, AppState>) -> Result<Vec<RemoteBackupInfo>, String> {
    let cfg = state.store.get_webdav_config();
    list_remote_backups(&cfg).await
}

#[tauri::command]
async fn create_webdav_backup_now(
    state: State<'_, AppState>,
) -> Result<Vec<RemoteBackupInfo>, String> {
    let _guard = state.sync_lock.lock().await;
    let cfg = state.store.get_webdav_config();
    create_remote_backup_now(&state.store, &cfg, "android-rust-app").await
}

#[tauri::command]
async fn restore_webdav_backup(
    state: State<'_, AppState>,
    filename: String,
) -> Result<SyncReport, String> {
    let _guard = state.sync_lock.lock().await;
    let cfg = state.store.get_webdav_config();
    restore_remote_backup(&state.store, &cfg, &filename, "android-rust-app").await
}

#[tauri::command]
fn import_vault_json(
    state: State<'_, AppState>,
    vault: SyncVault,
) -> Result<BootstrapPayload, String> {
    state.store.import_and_merge_vault(vault, "android-import")?;
    Ok(state.snapshot_payload())
}

#[tauri::command]
fn purge_tombstones(state: State<'_, AppState>) -> Result<BootstrapPayload, String> {
    state.store.purge_deleted_tombstones()?;
    Ok(state.snapshot_payload())
}

#[tauri::command]
fn clear_all_data(state: State<'_, AppState>) -> Result<BootstrapPayload, String> {
    state.store.clear_all_local_data()?;
    Ok(state.snapshot_payload())
}

#[tauri::command]
fn seed_demo_data(state: State<'_, AppState>) -> Result<BootstrapPayload, String> {
    state.store.seed_sample_data()?;
    Ok(state.snapshot_payload())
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
            app.manage(AppState {
                store,
                sync_lock: tauri::async_runtime::Mutex::new(()),
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            bootstrap_state,
            upsert_record,
            delete_record,
            restore_record,
            permanent_delete_record,
            toggle_record_payment,
            settle_customer_unpaid,
            upsert_customer,
            delete_customer,
            restore_customer,
            permanent_delete_customer,
            empty_trash,
            query_filtered_records,
            save_app_settings,
            save_webdav_settings,
            test_webdav,
            sync_webdav_now,
            pull_webdav_only,
            list_webdav_backups,
            create_webdav_backup_now,
            restore_webdav_backup,
            import_vault_json,
            purge_tombstones,
            clear_all_data,
            seed_demo_data,
            export_csv_text,
        ])
        .run(tauri::generate_context!())
        .expect("启动修记 Rust 安卓应用失败");
}
