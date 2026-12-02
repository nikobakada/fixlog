use std::collections::HashMap;

use crate::models::{
    format_datetime_utc8, Customer, PaymentStatus, RepairRecord, SyncVault,
};

#[derive(Debug, Clone, Default)]
pub struct MergeResult {
    pub merged_vault: SyncVault,
    /// 从远端合并到本地的新增或更新条目数量
    pub pulled_updates: usize,
    /// 本地领先于远端的新增或更新条目数量（决定了是否需要回写 WebDAV）
    pub pushed_updates: usize,
}

/// 基于实体级 Last-Write-Wins (`updated_at`) 与软删除墓碑 (`deleted_at`) 的双向无损合并算法
pub fn merge_vaults(
    local: &SyncVault,
    remote: Option<&SyncVault>,
    now_ms: i64,
    device_source: &str,
) -> MergeResult {
    let Some(remote) = remote else {
        let mut vault = local.clone();
        vault.updated_at = now_ms.max(local.updated_at);
        vault.device_source = device_source.to_string();
        let pushed = local.customers.len() + local.records.len();
        return MergeResult {
            merged_vault: vault,
            pulled_updates: 0,
            pushed_updates: pushed,
        };
    };

    let mut pulled_updates = 0usize;
    let mut pushed_updates = 0usize;

    // 1. 合并客户表
    let mut cust_map: HashMap<String, Customer> = HashMap::new();
    for c in &local.customers {
        cust_map.insert(c.id.clone(), c.clone());
    }
    let mut remote_cust_ids: HashMap<&str, i64> = HashMap::new();
    for rc in &remote.customers {
        remote_cust_ids.insert(rc.id.as_str(), rc.updated_at);
        match cust_map.get(&rc.id) {
            None => {
                cust_map.insert(rc.id.clone(), rc.clone());
                pulled_updates += 1;
            }
            Some(lc) => {
                if rc.updated_at > lc.updated_at {
                    cust_map.insert(rc.id.clone(), rc.clone());
                    pulled_updates += 1;
                } else if lc.updated_at > rc.updated_at {
                    pushed_updates += 1;
                }
            }
        }
    }
    for lc in &local.customers {
        if !remote_cust_ids.contains_key(lc.id.as_str()) {
            pushed_updates += 1;
        }
    }

    // 2. 合并维修记录表
    let mut rec_map: HashMap<String, RepairRecord> = HashMap::new();
    for r in &local.records {
        let mut rec = r.clone();
        rec.normalize_price();
        rec_map.insert(rec.id.clone(), rec);
    }
    let mut remote_rec_ids: HashMap<&str, i64> = HashMap::new();
    for rr in &remote.records {
        remote_rec_ids.insert(rr.id.as_str(), rr.updated_at);
        let mut r_norm = rr.clone();
        r_norm.normalize_price();
        match rec_map.get(&r_norm.id) {
            None => {
                rec_map.insert(r_norm.id.clone(), r_norm);
                pulled_updates += 1;
            }
            Some(lr) => {
                if r_norm.updated_at > lr.updated_at {
                    rec_map.insert(r_norm.id.clone(), r_norm);
                    pulled_updates += 1;
                } else if lr.updated_at > r_norm.updated_at {
                    pushed_updates += 1;
                }
            }
        }
    }
    for lr in &local.records {
        if !remote_rec_ids.contains_key(lr.id.as_str()) {
            pushed_updates += 1;
        }
    }

    let mut customers: Vec<Customer> = cust_map.into_values().collect();
    customers.sort_by(|a, b| b.updated_at.cmp(&a.updated_at).then_with(|| a.id.cmp(&b.id)));

    let mut records: Vec<RepairRecord> = rec_map.into_values().collect();
    records.sort_by(|a, b| {
        b.repair_date
            .cmp(&a.repair_date)
            .then_with(|| b.updated_at.cmp(&a.updated_at))
            .then_with(|| a.id.cmp(&b.id))
    });

    let updated_at = if pulled_updates > 0 || pushed_updates > 0 {
        now_ms
    } else {
        local.updated_at.max(remote.updated_at)
    };

    MergeResult {
        merged_vault: SyncVault {
            schema_version: 1,
            updated_at,
            device_source: device_source.to_string(),
            customers,
            records,
        },
        pulled_updates,
        pushed_updates,
    }
}

/// 导出维修记录为带 UTF-8 BOM 的 CSV 文本（含填写时间与修改时间）
pub fn export_records_csv(records: &[RepairRecord]) -> String {
    let mut out = String::from(
        "\u{FEFF}维修日期,客户类型,公司名称,客户姓名,手机号,房间号,维修内容,单价(元),结算状态,备注,填写时间,修改时间\r\n",
    );
    for r in records {
        if r.is_deleted() {
            continue;
        }
        let cols = [
            csv_escape(&r.repair_date),
            csv_escape(r.customer_type.label()),
            csv_escape(&r.company_name),
            csv_escape(&r.customer_name),
            csv_escape(&r.customer_phone),
            csv_escape(&r.room_number),
            csv_escape(&r.repair_content),
            csv_escape(&r.formatted_price()),
            csv_escape(r.payment_status.label()),
            csv_escape(&r.notes),
            csv_escape(&format_datetime_utc8(r.created_at, true)),
            csv_escape(&format_datetime_utc8(r.updated_at, true)),
        ];
        out.push_str(&cols.join(","));
        out.push_str("\r\n");
    }
    out
}

/// 生成可直接复制发送给客户的文字对账单明细
pub fn format_statement_text(
    records: &[RepairRecord],
    header_title: &str,
    shop_name: &str,
) -> String {
    let active: Vec<&RepairRecord> = records.iter().filter(|r| !r.is_deleted()).collect();
    let mut out = String::new();
    let title = if header_title.trim().is_empty() {
        "维修对账明细".to_string()
    } else {
        format!("【{}】维修对账明细", header_title.trim())
    };
    out.push_str(&title);
    out.push('\n');
    if !shop_name.trim().is_empty() {
        out.push_str(&format!("服务方：{}\n", shop_name.trim()));
    }
    out.push_str("────────────────\n");

    let mut total_cents = 0i64;
    let mut unpaid_cents = 0i64;
    for (idx, r) in active.iter().enumerate() {
        total_cents += r.unit_price_cents;
        if r.payment_status == PaymentStatus::Unpaid {
            unpaid_cents += r.unit_price_cents;
        }
        let room_part = if r.room_number.trim().is_empty() {
            String::new()
        } else {
            format!("[{}] ", r.room_number.trim())
        };
        out.push_str(&format!(
            "{}. {} {}{}  ¥{} ({})\n",
            idx + 1,
            r.repair_date,
            room_part,
            r.repair_content.trim(),
            r.formatted_price(),
            r.payment_status.label()
        ));
    }

    out.push_str("────────────────\n");
    let format_yuan = |c: i64| format!("{}.{:02}", c / 100, (c % 100).abs());
    out.push_str(&format!(
        "共 {} 单 · 合计 ¥{}",
        active.len(),
        format_yuan(total_cents)
    ));
    if unpaid_cents > 0 {
        out.push_str(&format!("（待结账 ¥{}）", format_yuan(unpaid_cents)));
    }
    out
}

fn csv_escape(s: &str) -> String {
    let needs_quote = s.contains(',') || s.contains('"') || s.contains('\n') || s.contains('\r');
    if needs_quote {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}
