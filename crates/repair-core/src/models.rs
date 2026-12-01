use serde::{Deserialize, Serialize};

/// 客户类型：公司客户 或 个人客户
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum CustomerType {
    /// 企业 / 公司客户（例如：修某家公司的空调、电脑、办公设备等）
    Company,
    /// 个人 / 家庭客户（例如：修个人家里的家电、水电等）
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
}

/// 结算状态：方便区分当场结清与公司月结/挂账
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
    /// 公司名称（公司客户主填，个人客户可留空或选填）
    #[serde(default)]
    pub company_name: String,
    /// 常用房间号 / 门牌号（新建维修单时可自动带出，也可手填覆盖）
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
    /// 客户姓名（冗余快照，便于离线及 WebDAV 直接检索）
    #[serde(default)]
    pub customer_name: String,
    /// 客户手机号
    #[serde(default)]
    pub customer_phone: String,
    /// 公司名称
    #[serde(default)]
    pub company_name: String,

    // ===== 用户手填核心五项 =====
    /// 1. 房间号（如：302室、财务室、A栋1204）
    #[serde(default)]
    pub room_number: String,
    /// 2. 维修日期（格式 YYYY-MM-DD，如 2026-12-01）
    pub repair_date: String,
    /// 3. 维修内容（如：格力空调不制冷检修+加氟 / 美的洗衣机换排水泵）
    pub repair_content: String,
    /// 4. 单价（精确到分，避免浮点精度误差；例如 15000 表示 150.00 元）
    pub unit_price_cents: i64,
    /// 单价（元，方便人类直接阅读 JSON 及前端直接展示）
    #[serde(default)]
    pub unit_price: f64,
    /// 5. 备注（如：质保三个月、已换电容等）
    #[serde(default)]
    pub notes: String,

    /// 结算状态（已结清 / 待结账）
    #[serde(default)]
    pub payment_status: PaymentStatus,

    pub created_at: i64,
    pub updated_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deleted_at: Option<i64>,
}

impl RepairRecord {
    pub fn is_deleted(&self) -> bool {
        self.deleted_at.is_some()
    }

    /// 将“元”字符串或浮点数安全转换为整数“分”
    pub fn yuan_to_cents(yuan: f64) -> i64 {
        if !yuan.is_finite() || yuan < 0.0 {
            return 0;
        }
        (yuan * 100.0).round() as i64
    }

    /// 解析手填单价字符串（如 "150", "150.5", "¥88.80"）为分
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
            .map_err(|_| format!("单价格式不正确: {}", input))?;
        if val < 0.0 {
            return Err("单价不能为负数".to_string());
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
    /// 若选择了已有客户则传入 customer_id；若未传则根据下方客户信息自动匹配或创建新客户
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
    /// 支持传字符串金额或浮点数单价，也支持直接传 unit_price_cents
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

/// 多条件精确/模糊查询参数（覆盖手机号、姓名、公司名称、维修日期及综合关键词）
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RecordFilter {
    /// 指定客户 ID
    pub customer_id: Option<String>,
    /// 按客户手机号查找（支持前缀/后四位/模糊匹配）
    pub phone: Option<String>,
    /// 按客户姓名查找
    pub customer_name: Option<String>,
    /// 按公司名称查找
    pub company_name: Option<String>,
    /// 按单日维修日期精确查找 (YYYY-MM-DD)
    pub repair_date: Option<String>,
    /// 按维修日期起始范围查找 (YYYY-MM-DD)
    pub date_from: Option<String>,
    /// 按维修日期结束范围查找 (YYYY-MM-DD)
    pub date_to: Option<String>,
    /// 综合搜索词（匹配手机号、姓名、公司、房间号、维修内容、备注）
    pub keyword: Option<String>,
    /// 筛选客户类型（公司 / 个人）
    pub customer_type: Option<CustomerType>,
    /// 筛选结算状态（已结清 / 待结账）
    pub payment_status: Option<PaymentStatus>,
}

/// 统计汇总信息（既用于全局看板，也用于当前筛选结果汇总对账）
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

/// WebDAV 同步配置
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct WebDavConfig {
    /// WebDAV 服务器根地址，例如 https://dav.jianguoyun.com/dav/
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
    /// 是否在新增/修改后自动同步
    #[serde(default)]
    pub auto_sync: bool,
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

impl WebDavConfig {
    pub fn is_configured(&self) -> bool {
        !self.server_url.trim().is_empty()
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
    pub message: String,
}
