use std::collections::HashSet;

use crate::models::{
    Customer, CustomerType, PaymentStatus, RecordFilter, RepairRecord, StatsSummary,
};

/// 判断一条维修记录是否匹配多维查询条件
/// 支持按：手机号、客户姓名、公司名称、维修日期（单日或起止区间）、综合关键词、客户类型、结算状态 组合过滤
pub fn record_matches_filter(record: &RepairRecord, filter: &RecordFilter) -> bool {
    if record.is_deleted() {
        return false;
    }

    if let Some(ref cid) = filter.customer_id {
        let cid = cid.trim();
        if !cid.is_empty() && record.customer_id != cid {
            return false;
        }
    }

    if let Some(ctype) = filter.customer_type {
        if record.customer_type != ctype {
            return false;
        }
    }

    if let Some(pstatus) = filter.payment_status {
        if record.payment_status != pstatus {
            return false;
        }
    }

    // 1. 按手机号查找（忽略空格和连字符，支持前缀、后四位、任意子串）
    if let Some(ref phone) = filter.phone {
        let q = normalize_phone(phone);
        if !q.is_empty() && !normalize_phone(&record.customer_phone).contains(&q) {
            return false;
        }
    }

    // 2. 按客户姓名查找
    if let Some(ref name) = filter.customer_name {
        let q = name.trim().to_lowercase();
        if !q.is_empty() && !record.customer_name.to_lowercase().contains(&q) {
            return false;
        }
    }

    // 3. 按公司名称查找
    if let Some(ref company) = filter.company_name {
        let q = company.trim().to_lowercase();
        if !q.is_empty() && !record.company_name.to_lowercase().contains(&q) {
            return false;
        }
    }

    // 4. 按具体维修日期精确查找 (YYYY-MM-DD)
    if let Some(ref exact_date) = filter.repair_date {
        let d = exact_date.trim();
        if !d.is_empty() && record.repair_date.trim() != d {
            return false;
        }
    }

    // 按日期区间查找 (date_from <= repair_date <= date_to)
    if let Some(ref from) = filter.date_from {
        let from = from.trim();
        if !from.is_empty() && record.repair_date.as_str() < from {
            return false;
        }
    }
    if let Some(ref to) = filter.date_to {
        let to = to.trim();
        if !to.is_empty() && record.repair_date.as_str() > to {
            return false;
        }
    }

    // 5. 综合关键词搜索（支持空格分词，每个词都需在任一字段命中）
    if let Some(ref keyword) = filter.keyword {
        let kw = keyword.trim().to_lowercase();
        if !kw.is_empty() {
            for token in kw.split_whitespace() {
                let hit = record.customer_name.to_lowercase().contains(token)
                    || normalize_phone(&record.customer_phone).contains(token)
                    || record.company_name.to_lowercase().contains(token)
                    || record.room_number.to_lowercase().contains(token)
                    || record.repair_content.to_lowercase().contains(token)
                    || record.notes.to_lowercase().contains(token)
                    || record.repair_date.to_lowercase().contains(token);
                if !hit {
                    return false;
                }
            }
        }
    }

    true
}

pub fn normalize_phone(phone: &str) -> String {
    phone
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .collect::<String>()
        .to_lowercase()
}

/// 过滤并按“维修日期倒序 -> 更新时间倒序”排列维修记录
pub fn query_records(records: &[RepairRecord], filter: &RecordFilter) -> Vec<RepairRecord> {
    let mut list: Vec<RepairRecord> = records
        .iter()
        .filter(|r| record_matches_filter(r, filter))
        .cloned()
        .collect();

    list.sort_by(|a, b| {
        b.repair_date
            .cmp(&a.repair_date)
            .then_with(|| b.created_at.cmp(&a.created_at))
            .then_with(|| b.updated_at.cmp(&a.updated_at))
    });
    list
}

/// 过滤并排序有效客户（按最近更新时间倒序）
pub fn query_customers(
    customers: &[Customer],
    keyword: Option<&str>,
    customer_type: Option<CustomerType>,
) -> Vec<Customer> {
    let kw = keyword.unwrap_or("").trim();
    let mut list: Vec<Customer> = customers
        .iter()
        .filter(|c| !c.is_deleted())
        .filter(|c| customer_type.map_or(true, |t| c.customer_type == t))
        .filter(|c| c.matches_keyword(kw))
        .cloned()
        .collect();

    list.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
    list
}

/// 查询回收站中的维修记录（按删除时间倒序）
pub fn query_trashed_records(records: &[RepairRecord]) -> Vec<RepairRecord> {
    let mut list: Vec<RepairRecord> = records
        .iter()
        .filter(|r| r.is_in_trash())
        .cloned()
        .collect();
    list.sort_by(|a, b| b.deleted_at.cmp(&a.deleted_at));
    list
}

/// 查询回收站中的客户档案（按删除时间倒序）
pub fn query_trashed_customers(customers: &[Customer]) -> Vec<Customer> {
    let mut list: Vec<Customer> = customers
        .iter()
        .filter(|c| c.is_in_trash())
        .cloned()
        .collect();
    list.sort_by(|a, b| b.deleted_at.cmp(&a.deleted_at));
    list
}

/// 提取某个客户历史使用过的房间号列表（去重，方便新建记录时一键点选）
pub fn customer_recent_rooms(
    customer: Option<&Customer>,
    records: &[RepairRecord],
    customer_id: &str,
) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut rooms = Vec::new();

    if let Some(c) = customer {
        let r = c.default_room.trim();
        if !r.is_empty() && seen.insert(r.to_string()) {
            rooms.push(r.to_string());
        }
    }

    let mut cust_records: Vec<&RepairRecord> = records
        .iter()
        .filter(|r| !r.is_deleted() && r.customer_id == customer_id && !r.room_number.trim().is_empty())
        .collect();
    cust_records.sort_by(|a, b| b.repair_date.cmp(&a.repair_date));

    for r in cust_records {
        let room = r.room_number.trim().to_string();
        if seen.insert(room.clone()) {
            rooms.push(room);
            if rooms.len() >= 8 {
                break;
            }
        }
    }
    rooms
}

/// 根据给定的维修记录集合计算汇总统计（当前年月前缀如 "2026-12"）
pub fn compute_stats(records: &[RepairRecord], current_year_month: &str) -> StatsSummary {
    let mut stats = StatsSummary::default();
    let mut customer_ids = HashSet::new();

    for r in records {
        if r.is_deleted() {
            continue;
        }
        stats.total_records += 1;
        stats.total_amount_cents += r.unit_price_cents;

        match r.payment_status {
            PaymentStatus::Paid => stats.paid_amount_cents += r.unit_price_cents,
            PaymentStatus::Unpaid => stats.unpaid_amount_cents += r.unit_price_cents,
        }

        match r.customer_type {
            CustomerType::Company => stats.company_records += 1,
            CustomerType::Personal => stats.personal_records += 1,
        }

        if !r.customer_id.is_empty() {
            customer_ids.insert(r.customer_id.clone());
        }

        if !current_year_month.is_empty() && r.repair_date.starts_with(current_year_month) {
            stats.this_month_records += 1;
            stats.this_month_amount_cents += r.unit_price_cents;
        }
    }

    stats.unique_customers = customer_ids.len();
    stats.total_amount_yuan = (stats.total_amount_cents as f64) / 100.0;
    stats
}

/// 智能匹配已有客户：当用户直接手填客户信息而未手动点选已有客户时，避免重复创建同一个客户
pub fn find_matching_customer<'a>(
    customers: &'a [Customer],
    customer_type: CustomerType,
    name: &str,
    phone: &str,
    company_name: &str,
) -> Option<&'a Customer> {
    let norm_phone = normalize_phone(phone);
    let norm_name = name.trim().to_lowercase();
    let norm_company = company_name.trim().to_lowercase();

    // 优先通过非空手机号精确匹配（若同时填了公司名也需兼容）
    if !norm_phone.is_empty() {
        if let Some(found) = customers.iter().find(|c| {
            !c.is_deleted()
                && normalize_phone(&c.phone) == norm_phone
                && (norm_company.is_empty()
                    || c.company_name.trim().is_empty()
                    || c.company_name.trim().to_lowercase() == norm_company)
        }) {
            return Some(found);
        }
    }

    // 公司客户：公司名称完全一致且联系人一致（或联系人为空）
    if customer_type == CustomerType::Company && !norm_company.is_empty() {
        if let Some(found) = customers.iter().find(|c| {
            !c.is_deleted()
                && c.company_name.trim().to_lowercase() == norm_company
                && (norm_name.is_empty()
                    || c.name.trim().is_empty()
                    || c.name.trim().to_lowercase() == norm_name)
        }) {
            return Some(found);
        }
    }

    // 个人客户：手机号为空但姓名完全一致且无重名歧义
    if customer_type == CustomerType::Personal && norm_phone.is_empty() && !norm_name.is_empty() {
        if let Some(found) = customers.iter().find(|c| {
            !c.is_deleted()
                && c.customer_type == CustomerType::Personal
                && c.name.trim().to_lowercase() == norm_name
                && c.phone.trim().is_empty()
        }) {
            return Some(found);
        }
    }

    None
}
