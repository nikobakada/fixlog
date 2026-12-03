use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};

use uuid::Uuid;

use crate::models::{
    AppSettings, ContentPreset, Customer, CustomerType, PaymentStatus, RecordFilter, RepairRecord,
    StatsSummary, SyncVault, UpsertCustomerInput, UpsertRecordInput, WebDavConfig,
};
use crate::query::{
    compute_stats, customer_recent_rooms, find_matching_customer, query_customers, query_records,
};
use crate::sync::merge_vaults;

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

#[derive(Debug)]
struct StoreInner {
    vault: SyncVault,
    webdav: WebDavConfig,
    settings: AppSettings,
}

/// 线程安全、支持原子写盘与断电保护备份的本地存储引擎
#[derive(Clone, Debug)]
pub struct LocalStore {
    data_dir: PathBuf,
    inner: Arc<RwLock<StoreInner>>,
}

impl LocalStore {
    pub fn open(data_dir: impl AsRef<Path>) -> Result<Self, String> {
        let dir = data_dir.as_ref().to_path_buf();
        fs::create_dir_all(&dir).map_err(|e| format!("无法创建数据目录 {:?}: {}", dir, e))?;

        let vault_path = dir.join("repair_data.json");
        let bak_path = dir.join("repair_data.bak.json");
        let cfg_path = dir.join("webdav_config.json");
        let settings_path = dir.join("app_settings.json");

        let mut vault: SyncVault = if vault_path.exists() {
            match fs::read_to_string(&vault_path)
                .ok()
                .and_then(|s| serde_json::from_str(&s).ok())
            {
                Some(v) => v,
                None if bak_path.exists() => {
                    let s = fs::read_to_string(&bak_path)
                        .map_err(|e| format!("读取备份数据失败: {}", e))?;
                    serde_json::from_str(&s).map_err(|e| format!("解析备份数据失败: {}", e))?
                }
                None => SyncVault::default(),
            }
        } else {
            SyncVault::default()
        };

        for r in &mut vault.records {
            r.normalize_price();
        }

        let mut webdav: WebDavConfig = if cfg_path.exists() {
            fs::read_to_string(&cfg_path)
                .ok()
                .and_then(|s| serde_json::from_str(&s).ok())
                .unwrap_or_default()
        } else {
            WebDavConfig::default()
        };
        if webdav.max_backups == 0 {
            webdav.max_backups = 3;
        }

        let settings: AppSettings = if settings_path.exists() {
            fs::read_to_string(&settings_path)
                .ok()
                .and_then(|s| serde_json::from_str(&s).ok())
                .unwrap_or_default()
        } else {
            AppSettings::default()
        };

        let store = Self {
            data_dir: dir,
            inner: Arc::new(RwLock::new(StoreInner {
                vault,
                webdav,
                settings,
            })),
        };
        let _ = store.auto_purge_expired_trash();
        Ok(store)
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    fn persist_vault(&self, vault: &SyncVault) -> Result<(), String> {
        let vault_path = self.data_dir.join("repair_data.json");
        let tmp_path = self.data_dir.join("repair_data.tmp.json");
        let bak_path = self.data_dir.join("repair_data.bak.json");

        let json = serde_json::to_string_pretty(vault)
            .map_err(|e| format!("序列化维修数据失败: {}", e))?;

        fs::write(&tmp_path, json.as_bytes())
            .map_err(|e| format!("写入临时数据文件失败: {}", e))?;

        if vault_path.exists() {
            let _ = fs::copy(&vault_path, &bak_path);
        }
        fs::rename(&tmp_path, &vault_path)
            .or_else(|_| {
                fs::copy(&tmp_path, &vault_path)?;
                let _ = fs::remove_file(&tmp_path);
                Ok::<(), std::io::Error>(())
            })
            .map_err(|e| format!("原子替换数据文件失败: {}", e))?;
        Ok(())
    }

    fn persist_config(&self, cfg: &WebDavConfig) -> Result<(), String> {
        let cfg_path = self.data_dir.join("webdav_config.json");
        let tmp_path = self.data_dir.join("webdav_config.tmp.json");
        let json = serde_json::to_string_pretty(cfg)
            .map_err(|e| format!("序列化 WebDAV 配置失败: {}", e))?;
        fs::write(&tmp_path, json.as_bytes())
            .map_err(|e| format!("写入 WebDAV 临时配置失败: {}", e))?;
        fs::rename(&tmp_path, &cfg_path)
            .or_else(|_| {
                fs::copy(&tmp_path, &cfg_path)?;
                let _ = fs::remove_file(&tmp_path);
                Ok::<(), std::io::Error>(())
            })
            .map_err(|e| format!("保存 WebDAV 配置失败: {}", e))?;
        Ok(())
    }

    fn persist_settings(&self, settings: &AppSettings) -> Result<(), String> {
        let path = self.data_dir.join("app_settings.json");
        let tmp = self.data_dir.join("app_settings.tmp.json");
        let json = serde_json::to_string_pretty(settings)
            .map_err(|e| format!("序列化应用设置失败: {}", e))?;
        fs::write(&tmp, json.as_bytes())
            .map_err(|e| format!("写入应用临时设置失败: {}", e))?;
        fs::rename(&tmp, &path)
            .or_else(|_| {
                fs::copy(&tmp, &path)?;
                let _ = fs::remove_file(&tmp);
                Ok::<(), std::io::Error>(())
            })
            .map_err(|e| format!("保存应用设置失败: {}", e))?;
        Ok(())
    }

    /// 自动清理回收站中超过保留天数（默认 60 天）的已删除记录与客户
    pub fn auto_purge_expired_trash(&self) -> Result<usize, String> {
        let ts = now_ms();
        let mut guard = self.inner.write().unwrap();
        let retention_days = guard.settings.effective_trash_days() as i64;
        let max_age_ms = retention_days * 86_400_000;
        let mut purged_count = 0usize;

        for rec in guard.vault.records.iter_mut() {
            if rec.is_in_trash() {
                if let Some(del_ts) = rec.deleted_at {
                    if ts.saturating_sub(del_ts) >= max_age_ms {
                        rec.purged = true;
                        rec.updated_at = ts;
                        purged_count += 1;
                    }
                }
            }
        }
        for cust in guard.vault.customers.iter_mut() {
            if cust.is_in_trash() {
                if let Some(del_ts) = cust.deleted_at {
                    if ts.saturating_sub(del_ts) >= max_age_ms {
                        cust.purged = true;
                        cust.updated_at = ts;
                        purged_count += 1;
                    }
                }
            }
        }

        if purged_count > 0 {
            guard.vault.updated_at = ts;
            let snapshot = guard.vault.clone();
            drop(guard);
            self.persist_vault(&snapshot)?;
        }
        Ok(purged_count)
    }

    pub fn get_vault_snapshot(&self) -> SyncVault {
        let guard = self.inner.read().unwrap();
        guard.vault.clone()
    }

    pub fn replace_vault(&self, mut vault: SyncVault) -> Result<(), String> {
        for r in &mut vault.records {
            r.normalize_price();
        }
        self.persist_vault(&vault)?;
        let mut guard = self.inner.write().unwrap();
        guard.vault = vault;
        Ok(())
    }

    pub fn import_and_merge_vault(&self, incoming: SyncVault, source: &str) -> Result<usize, String> {
        let local = self.get_vault_snapshot();
        let merged = merge_vaults(&local, Some(&incoming), now_ms(), source);
        let pulled = merged.pulled_updates;
        self.replace_vault(merged.merged_vault)?;
        Ok(pulled)
    }

    pub fn get_webdav_config(&self) -> WebDavConfig {
        let guard = self.inner.read().unwrap();
        guard.webdav.clone()
    }

    pub fn save_webdav_config(&self, mut cfg: WebDavConfig) -> Result<WebDavConfig, String> {
        cfg.server_url = cfg.server_url.trim().to_string();
        cfg.username = cfg.username.trim().to_string();
        cfg.remote_dir = cfg.effective_remote_dir();
        cfg.max_backups = cfg.effective_max_backups();
        self.persist_config(&cfg)?;
        let mut guard = self.inner.write().unwrap();
        guard.webdav = cfg.clone();
        Ok(cfg)
    }

    pub fn get_app_settings(&self) -> AppSettings {
        let guard = self.inner.read().unwrap();
        guard.settings.clone()
    }

    pub fn save_app_settings(&self, mut settings: AppSettings) -> Result<AppSettings, String> {
        settings.shop_name = settings.shop_name.trim().to_string();
        settings.trash_retention_days = settings.effective_trash_days();
        settings.content_presets = settings
            .content_presets
            .into_iter()
            .filter_map(|p| {
                let t = p.text.trim().to_string();
                if t.is_empty() {
                    None
                } else {
                    Some(ContentPreset::new(t, p.price_cents))
                }
            })
            .collect();
        settings.note_presets = settings
            .note_presets
            .into_iter()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        self.persist_settings(&settings)?;
        {
            let mut guard = self.inner.write().unwrap();
            guard.settings = settings.clone();
        }
        let _ = self.auto_purge_expired_trash();
        Ok(settings)
    }

    pub fn update_sync_status(&self, synced_at: Option<i64>, message: String) -> Result<(), String> {
        let mut guard = self.inner.write().unwrap();
        if let Some(ts) = synced_at {
            guard.webdav.last_sync_at = Some(ts);
        }
        guard.webdav.last_sync_message = Some(message);
        let cfg = guard.webdav.clone();
        drop(guard);
        self.persist_config(&cfg)
    }

    pub fn list_customers(
        &self,
        keyword: Option<&str>,
        customer_type: Option<CustomerType>,
    ) -> Vec<Customer> {
        let guard = self.inner.read().unwrap();
        query_customers(&guard.vault.customers, keyword, customer_type)
    }

    pub fn get_customer_rooms(&self, customer_id: &str) -> Vec<String> {
        let guard = self.inner.read().unwrap();
        let cust = guard
            .vault
            .customers
            .iter()
            .find(|c| !c.is_deleted() && c.id == customer_id);
        customer_recent_rooms(cust, &guard.vault.records, customer_id)
    }

    pub fn upsert_customer(&self, input: UpsertCustomerInput) -> Result<Customer, String> {
        let name = input.name.trim().to_string();
        let phone = input.phone.trim().to_string();
        let company_name = input.company_name.trim().to_string();

        if name.is_empty() && phone.is_empty() && company_name.is_empty() {
            return Err("请至少填写客户姓名、手机号或公司名称中的一项".to_string());
        }

        let effective_type = if !company_name.is_empty()
            && input.customer_type == CustomerType::Personal
            && name.is_empty()
        {
            CustomerType::Company
        } else {
            input.customer_type
        };

        let ts = now_ms();
        let mut guard = self.inner.write().unwrap();

        let saved_customer = if let Some(id) = input.id.as_deref().filter(|s| !s.trim().is_empty()) {
            if let Some(existing) = guard.vault.customers.iter_mut().find(|c| c.id == id) {
                existing.customer_type = effective_type;
                existing.name = name.clone();
                existing.phone = phone.clone();
                existing.company_name = company_name.clone();
                existing.default_room = input.default_room.trim().to_string();
                existing.address = input.address.trim().to_string();
                existing.notes = input.notes.trim().to_string();
                existing.updated_at = ts;
                existing.deleted_at = None;
                existing.purged = false;
                let updated = existing.clone();

                for rec in guard.vault.records.iter_mut() {
                    if rec.customer_id == updated.id && !rec.is_deleted() {
                        let changed = rec.customer_type != updated.customer_type
                            || rec.customer_name != updated.name
                            || rec.customer_phone != updated.phone
                            || rec.company_name != updated.company_name;
                        if changed {
                            rec.customer_type = updated.customer_type;
                            rec.customer_name = updated.name.clone();
                            rec.customer_phone = updated.phone.clone();
                            rec.company_name = updated.company_name.clone();
                            rec.updated_at = ts;
                        }
                    }
                }
                updated
            } else {
                let c = Customer {
                    id: id.to_string(),
                    customer_type: effective_type,
                    name,
                    phone,
                    company_name,
                    default_room: input.default_room.trim().to_string(),
                    address: input.address.trim().to_string(),
                    notes: input.notes.trim().to_string(),
                    created_at: ts,
                    updated_at: ts,
                    deleted_at: None,
                    purged: false,
                };
                guard.vault.customers.push(c.clone());
                c
            }
        } else {
            let c = Customer {
                id: Uuid::new_v4().to_string(),
                customer_type: effective_type,
                name,
                phone,
                company_name,
                default_room: input.default_room.trim().to_string(),
                address: input.address.trim().to_string(),
                notes: input.notes.trim().to_string(),
                created_at: ts,
                updated_at: ts,
                deleted_at: None,
                purged: false,
            };
            guard.vault.customers.push(c.clone());
            c
        };

        guard.vault.updated_at = ts;
        let snapshot = guard.vault.clone();
        drop(guard);
        self.persist_vault(&snapshot)?;
        Ok(saved_customer)
    }

    pub fn delete_customer(&self, customer_id: &str) -> Result<(), String> {
        let ts = now_ms();
        let mut guard = self.inner.write().unwrap();
        let trash_on = guard.settings.trash_enabled;
        let found = guard
            .vault
            .customers
            .iter_mut()
            .find(|c| c.id == customer_id && !c.is_deleted())
            .ok_or_else(|| "未找到该客户".to_string())?;
        found.deleted_at = Some(ts);
        found.purged = !trash_on;
        found.updated_at = ts;
        // 级联删除该客户名下的所有未删除维修记录，避免「客户删了但维修内容还在」的残留
        for rec in guard.vault.records.iter_mut() {
            if rec.customer_id == customer_id && !rec.is_deleted() {
                rec.deleted_at = Some(ts);
                rec.purged = !trash_on;
                rec.updated_at = ts;
            }
        }
        guard.vault.updated_at = ts;
        let snapshot = guard.vault.clone();
        drop(guard);
        self.persist_vault(&snapshot)
    }

    pub fn restore_customer(&self, customer_id: &str) -> Result<Customer, String> {
        let ts = now_ms();
        let mut guard = self.inner.write().unwrap();
        let found = guard
            .vault
            .customers
            .iter_mut()
            .find(|c| c.id == customer_id && c.is_in_trash())
            .ok_or_else(|| "回收站中未找到该客户".to_string())?;
        found.deleted_at = None;
        found.purged = false;
        found.updated_at = ts;
        let restored = found.clone();
        // 级联恢复该客户名下仍在回收站中的维修记录
        for rec in guard.vault.records.iter_mut() {
            if rec.customer_id == customer_id && rec.is_in_trash() {
                rec.deleted_at = None;
                rec.purged = false;
                rec.updated_at = ts;
            }
        }
        guard.vault.updated_at = ts;
        let snapshot = guard.vault.clone();
        drop(guard);
        self.persist_vault(&snapshot)?;
        Ok(restored)
    }

    pub fn permanent_delete_customer(&self, customer_id: &str) -> Result<(), String> {
        let ts = now_ms();
        let mut guard = self.inner.write().unwrap();
        let found = guard
            .vault
            .customers
            .iter_mut()
            .find(|c| c.id == customer_id && c.is_in_trash())
            .ok_or_else(|| "回收站中未找到该客户".to_string())?;
        found.purged = true;
        found.updated_at = ts;
        // 级联彻底删除该客户名下的所有维修记录
        for rec in guard.vault.records.iter_mut() {
            if rec.customer_id == customer_id && !rec.purged {
                rec.purged = true;
                rec.updated_at = ts;
            }
        }
        guard.vault.updated_at = ts;
        let snapshot = guard.vault.clone();
        drop(guard);
        self.persist_vault(&snapshot)
    }

    pub fn query_records(&self, filter: &RecordFilter) -> Vec<RepairRecord> {
        let guard = self.inner.read().unwrap();
        query_records(&guard.vault.records, filter)
    }

    pub fn upsert_record(&self, input: UpsertRecordInput) -> Result<RepairRecord, String> {
        let repair_date = input.repair_date.trim().to_string();
        if repair_date.is_empty() {
            return Err("请选择维修日期".to_string());
        }
        let repair_content = input.repair_content.trim().to_string();
        if repair_content.is_empty() {
            return Err("请填写维修内容".to_string());
        }

        let unit_price_cents = if let Some(cents) = input.unit_price_cents {
            cents.max(0)
        } else if let Some(ref txt) = input.unit_price_text {
            RepairRecord::parse_price_to_cents(txt)?
        } else if let Some(yuan) = input.unit_price {
            RepairRecord::yuan_to_cents(yuan)
        } else {
            0
        };

        let room_number = input.room_number.trim().to_string();
        let notes = input.notes.trim().to_string();
        let mut cust_name = input.customer_name.trim().to_string();
        let mut cust_phone = input.customer_phone.trim().to_string();
        let mut comp_name = input.company_name.trim().to_string();
        let mut cust_type = input.customer_type;
        if !comp_name.is_empty() && cust_name.is_empty() {
            cust_type = CustomerType::Company;
        }

        let ts = now_ms();
        let mut guard = self.inner.write().unwrap();

        let resolved_customer_id = if let Some(cid) = input
            .customer_id
            .as_ref()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
        {
            if let Some(c) = guard
                .vault
                .customers
                .iter_mut()
                .find(|c| c.id == cid && !c.is_deleted())
            {
                if cust_name.is_empty() {
                    cust_name = c.name.clone();
                } else if c.name.is_empty() {
                    c.name = cust_name.clone();
                    c.updated_at = ts;
                }
                if cust_phone.is_empty() {
                    cust_phone = c.phone.clone();
                } else if c.phone.is_empty() {
                    c.phone = cust_phone.clone();
                    c.updated_at = ts;
                }
                if comp_name.is_empty() {
                    comp_name = c.company_name.clone();
                } else if c.company_name.is_empty() {
                    c.company_name = comp_name.clone();
                    c.updated_at = ts;
                }
                if c.default_room.is_empty() && !room_number.is_empty() {
                    c.default_room = room_number.clone();
                    c.updated_at = ts;
                }
                cust_type = c.customer_type;
                c.id.clone()
            } else {
                cid
            }
        } else if let Some(matched) = find_matching_customer(
            &guard.vault.customers,
            cust_type,
            &cust_name,
            &cust_phone,
            &comp_name,
        )
        .cloned()
        {
            if cust_name.is_empty() {
                cust_name = matched.name.clone();
            }
            if cust_phone.is_empty() {
                cust_phone = matched.phone.clone();
            }
            if comp_name.is_empty() {
                comp_name = matched.company_name.clone();
            }
            cust_type = matched.customer_type;
            matched.id
        } else if !cust_name.is_empty() || !cust_phone.is_empty() || !comp_name.is_empty() {
            let new_c = Customer {
                id: Uuid::new_v4().to_string(),
                customer_type: cust_type,
                name: cust_name.clone(),
                phone: cust_phone.clone(),
                company_name: comp_name.clone(),
                default_room: room_number.clone(),
                address: String::new(),
                notes: String::new(),
                created_at: ts,
                updated_at: ts,
                deleted_at: None,
                purged: false,
            };
            let new_id = new_c.id.clone();
            guard.vault.customers.push(new_c);
            new_id
        } else {
            String::new()
        };

        let unit_price = (unit_price_cents as f64) / 100.0;

        let saved_record = if let Some(rid) = input.id.as_deref().filter(|s| !s.trim().is_empty())
        {
            if let Some(existing) = guard.vault.records.iter_mut().find(|r| r.id == rid) {
                existing.customer_id = resolved_customer_id;
                existing.customer_type = cust_type;
                existing.customer_name = cust_name;
                existing.customer_phone = cust_phone;
                existing.company_name = comp_name;
                existing.room_number = room_number;
                existing.repair_date = repair_date;
                existing.repair_content = repair_content;
                existing.unit_price_cents = unit_price_cents;
                existing.unit_price = unit_price;
                existing.notes = notes;
                existing.payment_status = input.payment_status;
                if existing.created_at <= 0 {
                    existing.created_at = ts;
                }
                existing.updated_at = ts;
                existing.deleted_at = None;
                existing.purged = false;
                existing.clone()
            } else {
                let rec = RepairRecord {
                    id: rid.to_string(),
                    customer_id: resolved_customer_id,
                    customer_type: cust_type,
                    customer_name: cust_name,
                    customer_phone: cust_phone,
                    company_name: comp_name,
                    room_number,
                    repair_date,
                    repair_content,
                    unit_price_cents,
                    unit_price,
                    notes,
                    payment_status: input.payment_status,
                    created_at: ts,
                    updated_at: ts,
                    deleted_at: None,
                    purged: false,
                };
                guard.vault.records.push(rec.clone());
                rec
            }
        } else {
            let rec = RepairRecord {
                id: Uuid::new_v4().to_string(),
                customer_id: resolved_customer_id,
                customer_type: cust_type,
                customer_name: cust_name,
                customer_phone: cust_phone,
                company_name: comp_name,
                room_number,
                repair_date,
                repair_content,
                unit_price_cents,
                unit_price,
                notes,
                payment_status: input.payment_status,
                created_at: ts,
                updated_at: ts,
                deleted_at: None,
                purged: false,
            };
            guard.vault.records.push(rec.clone());
            rec
        };

        guard.vault.updated_at = ts;
        let snapshot = guard.vault.clone();
        drop(guard);
        self.persist_vault(&snapshot)?;
        Ok(saved_record)
    }

    pub fn toggle_payment_status(&self, record_id: &str) -> Result<RepairRecord, String> {
        let ts = now_ms();
        let mut guard = self.inner.write().unwrap();
        let rec = guard
            .vault
            .records
            .iter_mut()
            .find(|r| r.id == record_id && !r.is_deleted())
            .ok_or_else(|| "未找到该维修记录".to_string())?;
        rec.payment_status = match rec.payment_status {
            PaymentStatus::Paid => PaymentStatus::Unpaid,
            PaymentStatus::Unpaid => PaymentStatus::Paid,
        };
        rec.updated_at = ts;
        let updated = rec.clone();
        guard.vault.updated_at = ts;
        let snapshot = guard.vault.clone();
        drop(guard);
        self.persist_vault(&snapshot)?;
        Ok(updated)
    }

    pub fn settle_customer_unpaid(&self, customer_id: &str) -> Result<usize, String> {
        let ts = now_ms();
        let mut count = 0usize;
        let mut guard = self.inner.write().unwrap();
        for rec in guard.vault.records.iter_mut() {
            if !rec.is_deleted()
                && rec.customer_id == customer_id
                && rec.payment_status == PaymentStatus::Unpaid
            {
                rec.payment_status = PaymentStatus::Paid;
                rec.updated_at = ts;
                count += 1;
            }
        }
        if count > 0 {
            guard.vault.updated_at = ts;
            let snapshot = guard.vault.clone();
            drop(guard);
            self.persist_vault(&snapshot)?;
        }
        Ok(count)
    }

    pub fn delete_record(&self, record_id: &str) -> Result<(), String> {
        let ts = now_ms();
        let mut guard = self.inner.write().unwrap();
        let trash_on = guard.settings.trash_enabled;
        let rec = guard
            .vault
            .records
            .iter_mut()
            .find(|r| r.id == record_id && !r.is_deleted())
            .ok_or_else(|| "未找到该维修记录".to_string())?;
        rec.deleted_at = Some(ts);
        rec.purged = !trash_on;
        rec.updated_at = ts;
        guard.vault.updated_at = ts;
        let snapshot = guard.vault.clone();
        drop(guard);
        self.persist_vault(&snapshot)
    }

    pub fn restore_record(&self, record_id: &str) -> Result<RepairRecord, String> {
        let ts = now_ms();
        let mut guard = self.inner.write().unwrap();
        let rec = guard
            .vault
            .records
            .iter_mut()
            .find(|r| r.id == record_id && r.is_in_trash())
            .ok_or_else(|| "回收站中未找到该维修记录".to_string())?;
        rec.deleted_at = None;
        rec.purged = false;
        rec.updated_at = ts;
        let restored = rec.clone();
        guard.vault.updated_at = ts;
        let snapshot = guard.vault.clone();
        drop(guard);
        self.persist_vault(&snapshot)?;
        Ok(restored)
    }

    pub fn permanent_delete_record(&self, record_id: &str) -> Result<(), String> {
        let ts = now_ms();
        let mut guard = self.inner.write().unwrap();
        let rec = guard
            .vault
            .records
            .iter_mut()
            .find(|r| r.id == record_id && r.is_in_trash())
            .ok_or_else(|| "回收站中未找到该维修记录".to_string())?;
        rec.purged = true;
        rec.updated_at = ts;
        guard.vault.updated_at = ts;
        let snapshot = guard.vault.clone();
        drop(guard);
        self.persist_vault(&snapshot)
    }

    /// 清空回收站（将回收站内所有项目标为彻底清除）
    pub fn empty_trash(&self) -> Result<usize, String> {
        let ts = now_ms();
        let mut count = 0usize;
        let mut guard = self.inner.write().unwrap();
        for rec in guard.vault.records.iter_mut() {
            if rec.is_in_trash() {
                rec.purged = true;
                rec.updated_at = ts;
                count += 1;
            }
        }
        for cust in guard.vault.customers.iter_mut() {
            if cust.is_in_trash() {
                cust.purged = true;
                cust.updated_at = ts;
                count += 1;
            }
        }
        if count > 0 {
            guard.vault.updated_at = ts;
            let snapshot = guard.vault.clone();
            drop(guard);
            self.persist_vault(&snapshot)?;
        }
        Ok(count)
    }

    /// 清理已彻底清除的历史墓碑数据（不影响回收站内待恢复项目）
    pub fn purge_deleted_tombstones(&self) -> Result<usize, String> {
        let mut guard = self.inner.write().unwrap();
        let before = guard.vault.customers.len() + guard.vault.records.len();
        guard.vault.customers.retain(|c| !(c.is_deleted() && c.purged));
        guard.vault.records.retain(|r| !(r.is_deleted() && r.purged));
        let after = guard.vault.customers.len() + guard.vault.records.len();
        let removed = before.saturating_sub(after);
        if removed > 0 {
            guard.vault.updated_at = now_ms();
            let snapshot = guard.vault.clone();
            drop(guard);
            self.persist_vault(&snapshot)?;
        }
        Ok(removed)
    }

    pub fn clear_all_local_data(&self) -> Result<(), String> {
        let empty = SyncVault {
            schema_version: 1,
            updated_at: now_ms(),
            device_source: "local-reset".to_string(),
            customers: Vec::new(),
            records: Vec::new(),
        };
        self.replace_vault(empty)
    }

    pub fn compute_stats(
        &self,
        filter: Option<&RecordFilter>,
        current_year_month: &str,
    ) -> StatsSummary {
        let guard = self.inner.read().unwrap();
        if let Some(f) = filter {
            let filtered = query_records(&guard.vault.records, f);
            compute_stats(&filtered, current_year_month)
        } else {
            compute_stats(&guard.vault.records, current_year_month)
        }
    }

    pub fn seed_sample_data(&self) -> Result<usize, String> {
        let c1 = self.upsert_customer(UpsertCustomerInput {
            id: None,
            customer_type: CustomerType::Company,
            name: "陈行政".to_string(),
            phone: "13800138660".to_string(),
            company_name: "星辰数智科技有限公司".to_string(),
            default_room: "302会议室".to_string(),
            address: "高新科技园A座3楼".to_string(),
            notes: "月底统一对账结款".to_string(),
        })?;

        let c2 = self.upsert_customer(UpsertCustomerInput {
            id: None,
            customer_type: CustomerType::Company,
            name: "周店长".to_string(),
            phone: "13912349988".to_string(),
            company_name: "悦居连锁酒店(中心店)".to_string(),
            default_room: "806房".to_string(),
            address: "人民中路88号".to_string(),
            notes: "客房空调与热水器维保合作".to_string(),
        })?;

        let c3 = self.upsert_customer(UpsertCustomerInput {
            id: None,
            customer_type: CustomerType::Personal,
            name: "张先生".to_string(),
            phone: "13666885522".to_string(),
            company_name: String::new(),
            default_room: "锦绣花园5栋1202".to_string(),
            address: "锦绣花园5栋1202室".to_string(),
            notes: "老客户".to_string(),
        })?;

        let c4 = self.upsert_customer(UpsertCustomerInput {
            id: None,
            customer_type: CustomerType::Personal,
            name: "李阿姨".to_string(),
            phone: "15088997711".to_string(),
            company_name: String::new(),
            default_room: "阳光小区2单元401".to_string(),
            address: "阳光小区2单元401".to_string(),
            notes: String::new(),
        })?;

        let sample_records = vec![
            UpsertRecordInput {
                id: None,
                customer_id: Some(c1.id.clone()),
                customer_type: CustomerType::Company,
                customer_name: c1.name.clone(),
                customer_phone: c1.phone.clone(),
                company_name: c1.company_name.clone(),
                room_number: "302会议室".to_string(),
                repair_date: "2026-12-01".to_string(),
                repair_content: "格力3匹风管机不制冷检修、补充冷媒及清洗过滤网".to_string(),
                unit_price_cents: Some(26000),
                notes: "运行正常，质保3个月，月结".to_string(),
                payment_status: PaymentStatus::Unpaid,
                ..Default::default()
            },
            UpsertRecordInput {
                id: None,
                customer_id: Some(c1.id.clone()),
                customer_type: CustomerType::Company,
                customer_name: c1.name.clone(),
                customer_phone: c1.phone.clone(),
                company_name: c1.company_name.clone(),
                room_number: "305财务室".to_string(),
                repair_date: "2026-11-28".to_string(),
                repair_content: "惠普激光打印机卡纸维修 + 更换搓纸轮组件".to_string(),
                unit_price_cents: Some(15000),
                notes: "含原装搓纸轮配件".to_string(),
                payment_status: PaymentStatus::Unpaid,
                ..Default::default()
            },
            UpsertRecordInput {
                id: None,
                customer_id: Some(c2.id.clone()),
                customer_type: CustomerType::Company,
                customer_name: c2.name.clone(),
                customer_phone: c2.phone.clone(),
                company_name: c2.company_name.clone(),
                room_number: "806房".to_string(),
                repair_date: "2026-12-01".to_string(),
                repair_content: "美的壁挂空调内机漏水疏通 + 更换排水管".to_string(),
                unit_price_cents: Some(12000),
                notes: "前台已签字确认".to_string(),
                payment_status: PaymentStatus::Paid,
                ..Default::default()
            },
            UpsertRecordInput {
                id: None,
                customer_id: Some(c3.id.clone()),
                customer_type: CustomerType::Personal,
                customer_name: c3.name.clone(),
                customer_phone: c3.phone.clone(),
                company_name: String::new(),
                room_number: "5栋1202".to_string(),
                repair_date: "2026-11-30".to_string(),
                repair_content: "海尔滚筒洗衣机不排水检修，更换排水泵电机".to_string(),
                unit_price_cents: Some(18000),
                notes: "微信已收款，配件质保半年".to_string(),
                payment_status: PaymentStatus::Paid,
                ..Default::default()
            },
            UpsertRecordInput {
                id: None,
                customer_id: Some(c4.id.clone()),
                customer_type: CustomerType::Personal,
                customer_name: c4.name.clone(),
                customer_phone: c4.phone.clone(),
                company_name: String::new(),
                room_number: "2单元401".to_string(),
                repair_date: "2026-11-26".to_string(),
                repair_content: "史密斯电热水器不加热，更换温控器与镁棒清洗".to_string(),
                unit_price_cents: Some(22000),
                notes: "现金结清".to_string(),
                payment_status: PaymentStatus::Paid,
                ..Default::default()
            },
        ];

        let count = sample_records.len();
        for rec in sample_records {
            self.upsert_record(rec)?;
        }
        Ok(count)
    }
}
