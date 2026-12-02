use serde::{Deserialize, Serialize};

/// 客户类型：公司客户 或 个人客户
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum CustomerType {
    /// 企业 / 公司客户
    Company,
    /// 个人 / 家庭客户
    #[default]
    Personal,
}

impl CustomerType {
    pub fn label(&self) -> &'static str {
        match self {
            CustomerType::Company => "公司客户",
            CustomerType::Personal => "个人客户",
        }
    }

    pub fn short_label(&self) -> &'static str {
        match self {
            CustomerType::Company => "公司",
            CustomerType::Personal => "个人",
        }
    }
}

/// 结算状态：区分当场结清与月结/挂账
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum PaymentStatus {
    #[default]
    Paid,
    Unpaid,
}

impl PaymentStatus {
    pub fn label(&self) -> &'static str {
        match self {
            PaymentStatus::Paid => "已结清",
            PaymentStatus::Unpaid => "待结账",
        }
    }
}

/// Material Design 3 外观深浅色模式
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ThemeMode {
    #[default]
    System,
    Light,
    Dark,
}

impl ThemeMode {
    pub fn label(&self) -> &'static str {
        match self {
            ThemeMode::System => "跟随系统",
            ThemeMode::Light => "浅色模式",
            ThemeMode::Dark => "深色模式",
        }
    }
}

/// Material Design 3 主题色板种子
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ColorSeed {
    #[default]
    Blue,
    Teal,
    Violet,
    Amber,
}

impl ColorSeed {
    pub fn label(&self) -> &'static str {
        match self {
            ColorSeed::Blue => "靛蓝",
            ColorSeed::Teal => "青碧",
            ColorSeed::Violet => "紫韵",
            ColorSeed::Amber => "琥珀",
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            ColorSeed::Blue => "blue",
            ColorSeed::Teal => "teal",
            ColorSeed::Violet => "violet",
            ColorSeed::Amber => "amber",
        }
    }
}

fn default_true() -> bool {
    true
}

pub fn default_content_presets() -> Vec<String> {
    vec![
        "空调检修".to_string(),
        "空调加氟清洗".to_string(),
        "洗衣机维修".to_string(),
        "冰箱维修".to_string(),
        "热水器维修".to_string(),
        "电脑网络维护".to_string(),
        "打印机维修".to_string(),
        "水电电路维修".to_string(),
        "门锁五金更换".to_string(),
    ]
}

pub fn default_note_presets() -> Vec<String> {
    vec![
        "已结清".to_string(),
        "月底对账".to_string(),
        "质保3个月".to_string(),
        "质保半年".to_string(),
        "含配件费".to_string(),
    ]
}

/// 应用全局偏好设置（保存在本地 app_settings.json）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppSettings {
    #[serde(default)]
    pub theme_mode: ThemeMode,
    #[serde(default)]
    pub color_seed: ColorSeed,
    #[serde(default = "default_company_type")]
    pub default_customer_type: CustomerType,
    #[serde(default)]
    pub default_payment_status: PaymentStatus,
    #[serde(default = "default_true")]
    pub show_record_timestamps: bool,
    #[serde(default = "default_true")]
    pub confirm_before_discard: bool,
    #[serde(default = "default_content_presets")]
    pub content_presets: Vec<String>,
    #[serde(default = "default_note_presets")]
    pub note_presets: Vec<String>,
    /// 对账单抬头名称（选填，例如维修部或师傅名称）
    #[serde(default)]
    pub shop_name: String,
}

fn default_company_type() -> CustomerType {
    CustomerType::Company
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            theme_mode: ThemeMode::System,
            color_seed: ColorSeed::Blue,
            default_customer_type: CustomerType::Company,
            default_payment_status: PaymentStatus::Paid,
            show_record_timestamps: true,
            confirm_before_discard: true,
            content_presets: default_content_presets(),
            note_presets: default_note_presets(),
            shop_name: String::new(),
        }
    }
}

/// 客户档案（支持按手机号、姓名、公司名称快速检索和复用）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Customer {
    pub id: String,
    #[serde(default)]
    pub customer_type: CustomerType,
    /// 客户姓名 / 联系人姓名
    #[serde(default)]
    pub name: String,
    /// 客户手机号
    #[serde(default)]
    pub phone: String,
    /// 公司名称
    #[serde(default)]
    pub company_name: String,
    /// 常用房间号 / 门牌号
    #[serde(default)]
    pub default_room: String,
    /// 地址或补充说明
    #[serde(default)]
    pub address: String,
    /// 客户备注
    #[serde(default)]
    pub notes: String,
    /// 创建时间（毫秒时间戳）
    pub created_at: i64,
    /// 最后修改时间（毫秒时间戳，用于 WebDAV 双向增量合并）
    pub updated_at: i64,
    /// 软删除时间戳（用于多端同步删除状态，防止已删数据复活）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deleted_at: Option<i64>,
}

impl Customer {
    pub fn is_deleted(&self) -> bool {
        self.deleted_at.is_some()
    }

    /// 用于界面展示的主标题（优先公司名称或客户姓名）
    pub fn display_title(&self) -> String {
        let company = self.company_name.trim();
        let name = self.name.trim();
        match (self.customer_type, company.is_empty(), name.is_empty()) {
            (CustomerType::Company, false, false) => format!("{} · {}", company, name),
            (_, false, true) => company.to_string(),
            (_, true, false) => name.to_string(),
            (_, false, false) => format!("{} ({})", name, company),
            _ => {
                if !self.phone.trim().is_empty() {
                    self.phone.trim().to_string()
                } else {
                    "未命名客户".to_string()
                }
            }
        }
    }

    /// 检查客户是否匹配关键字（姓名、手机号、公司名称、常用房间、备注）
    pub fn matches_keyword(&self, kw: &str) -> bool {
        let q = kw.trim().to_lowercase();
        if q.is_empty() {
            return true;
        }
        self.name.to_lowercase().contains(&q)
            || self.phone.to_lowercase().contains(&q)
            || self.company_name.to_lowercase().contains(&q)
            || self.default_room.to_lowercase().contains(&q)
            || self.address.to_lowercase().contains(&q)
            || self.notes.to_lowercase().contains(&q)
    }
}

/// 单条维修记录（核心业务实体）
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RepairRecord {
    pub id: String,
    /// 关联的客户 ID
    pub customer_id: String,
    #[serde(default)]
    pub customer_type: CustomerType,
    /// 客户姓名（冗余快照）
    #[serde(default)]
    pub customer_name: String,
    /// 客户手机号
    #[serde(default)]
    pub customer_phone: String,
    /// 公司名称
    #[serde(default)]
    pub company_name: String,

    /// 1. 房间号
    #[serde(default)]
    pub room_number: String,
    /// 2. 维修日期（格式 YYYY-MM-DD）
    pub repair_date: String,
    /// 3. 维修内容
    pub repair_content: String,
    /// 4. 单价（精确到分，避免浮点精度误差；例如 15000 表示 150.00 元）
    pub unit_price_cents: i64,
    /// 单价（元）
    #[serde(default)]
    pub unit_price: f64,
    /// 5. 备注
    #[serde(default)]
    pub notes: String,

    /// 结算状态（已结清 / 待结账）
    #[serde(default)]
    pub payment_status: PaymentStatus,

    /// 填写时间（毫秒时间戳）
    pub created_at: i64,
    /// 最后修改时间（毫秒时间戳）
    pub updated_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deleted_at: Option<i64>,
}

impl RepairRecord {
    pub fn is_deleted(&self) -> bool {
        self.deleted_at.is_some()
    }

    /// 判断记录创建后是否经历过修改（容差 1 秒）
    pub fn is_modified(&self) -> bool {
        self.updated_at > self.created_at.saturating_add(1000)
    }

    /// 将“元”浮点数安全转换为整数“分”
    pub fn yuan_to_cents(yuan: f64) -> i64 {
        if !yuan.is_finite() || yuan < 0.0 {
            return 0;
        }
        (yuan * 100.0).round() as i64
    }

    /// 解析手填单价字符串为分
    pub fn parse_price_to_cents(input: &str) -> Result<i64, String> {
        let cleaned = input
            .trim()
            .trim_start_matches('¥')
            .trim_start_matches('￥')
            .replace(',', "")
            .trim()
            .to_string();
        if cleaned.is_empty() {
            return Ok(0);
        }
        let val: f64 = cleaned
            .parse()
            .map_err(|_| format!("金额格式不正确: {}", input))?;
        if val < 0.0 {
            return Err("金额不能为负数".to_string());
        }
        Ok(Self::yuan_to_cents(val))
    }

    /// 精确格式化单价（元，保留两位小数）
    pub fn formatted_price(&self) -> String {
        let sign = if self.unit_price_cents < 0 { "-" } else { "" };
        let abs = self.unit_price_cents.abs();
        format!("{}{}.{:02}", sign, abs / 100, abs % 100)
    }

    /// 确保 `unit_price` 与 `unit_price_cents` 同步一致
    pub fn normalize_price(&mut self) {
        if self.unit_price_cents == 0 && self.unit_price > 0.0 {
            self.unit_price_cents = Self::yuan_to_cents(self.unit_price);
        } else {
            self.unit_price = (self.unit_price_cents as f64) / 100.0;
        }
    }

    /// 客户展示主名称
    pub fn customer_display_name(&self) -> String {
        let comp = self.company_name.trim();
        let name = self.customer_name.trim();
        match (self.customer_type, comp.is_empty(), name.is_empty()) {
            (CustomerType::Company, false, false) => format!("{} · {}", comp, name),
            (_, false, true) => comp.to_string(),
            (_, true, false) => name.to_string(),
            (_, false, false) => format!("{} ({})", name, comp),
            _ => {
                if !self.customer_phone.trim().is_empty() {
                    self.customer_phone.trim().to_string()
                } else {
                    self.customer_type.label().to_string()
                }
            }
        }
    }
}

/// 新建或编辑客户的请求载荷
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UpsertCustomerInput {
    pub id: Option<String>,
    #[serde(default)]
    pub customer_type: CustomerType,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub phone: String,
    #[serde(default)]
    pub company_name: String,
    #[serde(default)]
    pub default_room: String,
    #[serde(default)]
    pub address: String,
    #[serde(default)]
    pub notes: String,
}

/// 新建或编辑维修记录的请求载荷
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UpsertRecordInput {
    pub id: Option<String>,
    pub customer_id: Option<String>,
    #[serde(default)]
    pub customer_type: CustomerType,
    #[serde(default)]
    pub customer_name: String,
    #[serde(default)]
    pub customer_phone: String,
    #[serde(default)]
    pub company_name: String,

    #[serde(default)]
    pub room_number: String,
    pub repair_date: String,
    pub repair_content: String,
    #[serde(default)]
    pub unit_price_text: Option<String>,
    #[serde(default)]
    pub unit_price: Option<f64>,
    #[serde(default)]
    pub unit_price_cents: Option<i64>,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub payment_status: PaymentStatus,
}

/// 多条件精确/模糊查询参数
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RecordFilter {
    pub customer_id: Option<String>,
    pub phone: Option<String>,
    pub customer_name: Option<String>,
    pub company_name: Option<String>,
    pub repair_date: Option<String>,
    pub date_from: Option<String>,
    pub date_to: Option<String>,
    pub keyword: Option<String>,
    pub customer_type: Option<CustomerType>,
    pub payment_status: Option<PaymentStatus>,
}

/// 统计汇总信息
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct StatsSummary {
    pub total_records: usize,
    pub total_amount_cents: i64,
    pub total_amount_yuan: f64,
    pub paid_amount_cents: i64,
    pub unpaid_amount_cents: i64,
    pub unique_customers: usize,
    pub company_records: usize,
    pub personal_records: usize,
    pub this_month_records: usize,
    pub this_month_amount_cents: i64,
}

/// WebDAV 同步配置（支持自动同步与按时间保留最后 N 份云端备份，默认 3 份）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WebDavConfig {
    /// WebDAV 服务器根地址
    #[serde(default)]
    pub server_url: String,
    /// WebDAV 用户名 / 账号
    #[serde(default)]
    pub username: String,
    /// WebDAV 密码 / 应用专用密码
    #[serde(default)]
    pub password: String,
    /// 远端存放目录，默认 /RepairTracker/
    #[serde(default = "default_remote_dir")]
    pub remote_dir: String,
    /// 是否自动同步（默认开启）
    #[serde(default = "default_true")]
    pub auto_sync: bool,
    /// 云端按时间保留的历史备份份数（默认保留最后 3 份）
    #[serde(default = "default_max_backups")]
    pub max_backups: usize,
    /// 上次成功同步时间戳（毫秒）
    #[serde(default)]
    pub last_sync_at: Option<i64>,
    /// 上次同步结果摘要
    #[serde(default)]
    pub last_sync_message: Option<String>,
}

fn default_remote_dir() -> String {
    "/RepairTracker/".to_string()
}

fn default_max_backups() -> usize {
    3
}

impl Default for WebDavConfig {
    fn default() -> Self {
        Self {
            server_url: String::new(),
            username: String::new(),
            password: String::new(),
            remote_dir: default_remote_dir(),
            auto_sync: true,
            max_backups: 3,
            last_sync_at: None,
            last_sync_message: None,
        }
    }
}

impl WebDavConfig {
    pub fn is_configured(&self) -> bool {
        !self.server_url.trim().is_empty()
    }

    pub fn effective_max_backups(&self) -> usize {
        if self.max_backups == 0 {
            3
        } else {
            self.max_backups.clamp(1, 20)
        }
    }

    pub fn effective_remote_dir(&self) -> String {
        let trimmed = self.remote_dir.trim();
        if trimmed.is_empty() {
            "/RepairTracker/".to_string()
        } else {
            let mut s = trimmed.replace('\\', "/");
            if !s.starts_with('/') {
                s.insert(0, '/');
            }
            if !s.ends_with('/') {
                s.push('/');
            }
            s
        }
    }
}

/// WebDAV 云端历史备份文件信息
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RemoteBackupInfo {
    pub filename: String,
    pub display_time: String,
    #[serde(default)]
    pub size_bytes: Option<u64>,
}

/// 存储在 WebDAV 云端的完整同步数据包 (`repair_data.json`)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncVault {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    pub updated_at: i64,
    #[serde(default)]
    pub device_source: String,
    #[serde(default)]
    pub customers: Vec<Customer>,
    #[serde(default)]
    pub records: Vec<RepairRecord>,
}

fn default_schema_version() -> u32 {
    1
}

impl Default for SyncVault {
    fn default() -> Self {
        Self {
            schema_version: 1,
            updated_at: 0,
            device_source: "local".to_string(),
            customers: Vec::new(),
            records: Vec::new(),
        }
    }
}

/// 单次 WebDAV 同步执行报告
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SyncReport {
    pub synced_at: i64,
    pub remote_url: String,
    pub total_customers: usize,
    pub total_records: usize,
    pub pulled_updates: usize,
    pub pushed_updates: usize,
    #[serde(default)]
    pub retained_backups: usize,
    pub message: String,
}

// ======================= 纯 Rust 日历与北京时间 (UTC+8) 工具函数 =======================

/// 将 Unix 纪元天数转换为公历 (year, month, day) — Howard Hinnant 算法
pub fn civil_from_days(days: i64) -> (i32, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u32;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    (year as i32, m, d)
}

/// 将公历 (year, month, day) 转换为 Unix 纪元天数
pub fn days_from_civil(year: i32, month: u32, day: u32) -> i64 {
    let y = (year as i64) - if month <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u32;
    let m = month;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + (doe as i64) - 719_468
}

pub fn is_leap_year(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0)
}

pub fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap_year(year) {
                29
            } else {
                28
            }
        }
        _ => 30,
    }
}

/// 返回星期几（0 = 周一, ..., 6 = 周日）
pub fn weekday_monday_zero(year: i32, month: u32, day: u32) -> u32 {
    let days = days_from_civil(year, month, day);
    // 1970-01-01 为周四 (3)
    (days + 3).rem_euclid(7) as u32
}

pub fn weekday_cn_short(year: i32, month: u32, day: u32) -> &'static str {
    match weekday_monday_zero(year, month, day) {
        0 => "周一",
        1 => "周二",
        2 => "周三",
        3 => "周四",
        4 => "周五",
        5 => "周六",
        _ => "周日",
    }
}

pub fn parse_ymd(s: &str) -> Option<(i32, u32, u32)> {
    let mut parts = s.trim().split('-');
    let y: i32 = parts.next()?.parse().ok()?;
    let m: u32 = parts.next()?.parse().ok()?;
    let d: u32 = parts.next()?.parse().ok()?;
    if !(1..=12).contains(&m) || !(1..=days_in_month(y, m)).contains(&d) {
        return None;
    }
    Some((y, m, d))
}

pub fn format_ymd_cn_full(s: &str) -> String {
    if let Some((y, m, d)) = parse_ymd(s) {
        format!("{}年{}月{}日 {}", y, m, d, weekday_cn_short(y, m, d))
    } else if s.trim().is_empty() {
        "选择日期".to_string()
    } else {
        s.trim().to_string()
    }
}

/// 将毫秒级 Unix 时间戳转为北京时间 (UTC+8) 分解值
pub fn ms_to_utc8_parts(ms: i64) -> Option<(i32, u32, u32, u32, u32, u32)> {
    if ms <= 0 {
        return None;
    }
    let shifted_ms = ms.saturating_add(8 * 3_600_000);
    let total_secs = shifted_ms.div_euclid(1000);
    let days = total_secs.div_euclid(86_400);
    let sec_of_day = total_secs.rem_euclid(86_400) as u32;
    let (y, m, d) = civil_from_days(days);
    let hh = sec_of_day / 3600;
    let mm = (sec_of_day % 3600) / 60;
    let ss = sec_of_day % 60;
    Some((y, m, d, hh, mm, ss))
}

/// 格式化北京时间时间戳，例如 `2026-12-02 13:05` 或 `2026-12-02 13:05:29`
pub fn format_datetime_utc8(ms: i64, include_seconds: bool) -> String {
    let Some((y, m, d, hh, mm, ss)) = ms_to_utc8_parts(ms) else {
        return "—".to_string();
    };
    if include_seconds {
        format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}", y, m, d, hh, mm, ss)
    } else {
        format!("{:04}-{:02}-{:02} {:02}:{:02}", y, m, d, hh, mm)
    }
}

/// 生成用于云端备份文件名的紧凑时间戳，例如 `20261202_130529`
pub fn format_backup_stamp_utc8(ms: i64) -> String {
    let Some((y, m, d, hh, mm, ss)) = ms_to_utc8_parts(ms) else {
        return "00000000_000000".to_string();
    };
    format!("{:04}{:02}{:02}_{:02}{:02}{:02}", y, m, d, hh, mm, ss)
}

/// 从备份文件名（如 `repair_backup_20261202_130529.json`）解析可读时间
pub fn parse_backup_filename_display_time(filename: &str) -> String {
    let core = filename
        .strip_prefix("repair_backup_")
        .unwrap_or(filename)
        .strip_suffix(".json")
        .unwrap_or(filename);
    // 兼容 YYYYMMDD_HHMMSS 或带毫秒后缀 YYYYMMDD_HHMMSS_mmm
    if core.len() >= 15 && core.as_bytes().get(8) == Some(&b'_') {
        let d = &core[0..8];
        let t = &core[9..15];
        if d.bytes().all(|b| b.is_ascii_digit()) && t.bytes().all(|b| b.is_ascii_digit()) {
            return format!(
                "{}-{}-{} {}:{}:{}",
                &d[0..4],
                &d[4..6],
                &d[6..8],
                &t[0..2],
                &t[2..4],
                &t[4..6]
            );
        }
    }
    filename.to_string()
}
