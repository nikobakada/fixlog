//! Material Design 3 全页面与组件渲染模块

use repair_core::models::{
    compute_trash_remaining_days, format_datetime_utc8, format_short_md_hm_utc8, ColorSeed,
    CustomerType, MonthlyRow, PaymentStatus, RecordFilter, RemoteBackupInfo, RepairRecord,
    SyncVault, ThemeMode, WebDavConfig,
};
use repair_core::query::{
    compute_stats, customer_recent_rooms, query_customers, query_records, query_trashed_customers,
    query_trashed_records,
};

use crate::datepicker::{render_date_picker_modal, DatePickerState};
use crate::icons::icon;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RootTab {
    Records,
    Stats,
    Customers,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SubPage {
    RecordDetail(String),
    RecordEditor,
    CustomerDetail(String),
    CustomerEditor,
    SettingsRoot,
    SettingsWebDav,
    SettingsPresets,
    SettingsData,
    RecycleBin,
    ExportCenter,
    ExportMonthly,
    QuoteTable,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfirmDialog {
    DiscardEditor,
    DeleteRecord(String),
    DeleteCustomer(String),
    PermanentDeleteRecord(String),
    PermanentDeleteCustomer(String),
    EmptyTrash,
    SettleCustomer(String),
    RestoreCloudBackup(String),
    SeedDemo,
    ClearAllData,
}

#[derive(Debug, Clone)]
pub struct RecordFormState {
    pub editing_id: Option<String>,
    pub orig_created_at: i64,
    pub orig_updated_at: i64,
    pub customer_id: Option<String>,
    pub customer_type: CustomerType,
    pub company_name: String,
    pub customer_name: String,
    pub customer_phone: String,
    pub room_number: String,
    pub repair_date: String,
    pub repair_content: String,
    pub unit_price_text: String,
    pub payment_status: PaymentStatus,
    pub notes: String,
    pub picker_query: String,
    pub picker_open: bool,
    pub dirty: bool,
}

impl RecordFormState {
    pub fn new_with_defaults(
        ctype: CustomerType,
        pstatus: PaymentStatus,
        today: String,
    ) -> Self {
        Self {
            editing_id: None,
            orig_created_at: 0,
            orig_updated_at: 0,
            customer_id: None,
            customer_type: ctype,
            company_name: String::new(),
            customer_name: String::new(),
            customer_phone: String::new(),
            room_number: String::new(),
            repair_date: today,
            repair_content: String::new(),
            unit_price_text: String::new(),
            payment_status: pstatus,
            notes: String::new(),
            picker_query: String::new(),
            picker_open: false,
            dirty: false,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct CustomerFormState {
    pub editing_id: Option<String>,
    pub customer_type: CustomerType,
    pub company_name: String,
    pub name: String,
    pub phone: String,
    pub default_room: String,
    pub address: String,
    pub notes: String,
    pub dirty: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatsRangePreset {
    ThisMonth,
    PrevMonth,
    ThisYear,
    All,
    Custom,
}

pub struct UiApp {
    pub root_tab: RootTab,
    pub nav_stack: Vec<SubPage>,
    pub vault: SyncVault,
    pub webdav: WebDavConfig,
    pub settings: repair_core::models::AppSettings,

    // 记录页筛选
    pub filter: RecordFilter,
    pub show_adv_filter: bool,

    // 对账统计页范围
    pub stats_preset: StatsRangePreset,
    pub stats_from: Option<String>,
    pub stats_to: Option<String>,

    // 客户列表搜索
    pub cust_search: String,
    pub cust_type_filter: Option<CustomerType>,

    // 客户详情页维修记录搜索
    pub cust_detail_search: String,

    // 月度结算表编辑副本（数据源筛选后可编辑的行）
    pub monthly_edit_rows: Vec<MonthlyRow>,

    // 二级编辑表单状态
    pub form: RecordFormState,
    pub cust_form: CustomerFormState,

    // WebDAV 状态与云端版本列表
    pub busy_sync: bool,
    pub show_password: bool,
    pub cloud_backups: Vec<RemoteBackupInfo>,
    pub loading_backups: bool,

    // 自研日期选择器与弹窗
    pub date_picker: DatePickerState,
    pub confirm_dialog: Option<ConfirmDialog>,
}

pub fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}

pub fn format_cents_yuan(cents: i64) -> String {
    let sign = if cents < 0 { "-" } else { "" };
    let abs = cents.abs();
    format!("{}{}.{:02}", sign, abs / 100, abs % 100)
}

pub fn has_active_filter(f: &RecordFilter) -> bool {
    f.customer_id.as_deref().is_some_and(|s| !s.is_empty())
        || f.phone.as_deref().is_some_and(|s| !s.trim().is_empty())
        || f.customer_name
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty())
        || f.company_name
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty())
        || f.repair_date
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty())
        || f.date_from.as_deref().is_some_and(|s| !s.trim().is_empty())
        || f.date_to.as_deref().is_some_and(|s| !s.trim().is_empty())
        || f.keyword.as_deref().is_some_and(|s| !s.trim().is_empty())
        || f.customer_type.is_some()
        || f.payment_status.is_some()
}

pub fn render_app_shell(
    app: &UiApp,
    today_ymd: &str,
    yesterday_ymd: &str,
    before_yesterday_ymd: &str,
    month_start_ymd: &str,
    current_ym: &str,
) -> String {
    let dp_html = render_date_picker_modal(
        &app.date_picker,
        today_ymd,
        yesterday_ymd,
        before_yesterday_ymd,
        month_start_ymd,
    );
    let dialog_html = render_confirm_dialog(app);

    if let Some(sub) = app.nav_stack.last() {
        let (title, right_act, body) = match sub {
            SubPage::RecordDetail(rid) => (
                "记录详情",
                format!(
                    r#"<button type="button" class="m3-icon-btn" data-action="edit-record" data-id="{}" title="编辑">{}</button>"#,
                    esc(rid),
                    icon("edit")
                ),
                render_record_detail_page(app, rid),
            ),
            SubPage::RecordEditor => {
                let t = if app.form.editing_id.is_some() {
                    "编辑维修记录"
                } else {
                    "记一笔维修"
                };
                (
                    t,
                    r#"<button type="button" class="m3-btn-filled sm" data-action="save-record">保存</button>"#.to_string(),
                    render_record_editor_page(app),
                )
            }
            SubPage::CustomerDetail(cid) => (
                "客户详情",
                format!(
                    r#"<button type="button" class="m3-icon-btn" data-action="open-edit-customer" data-cid="{}" title="编辑客户">{}</button>"#,
                    esc(cid),
                    icon("edit")
                ),
                render_customer_detail_page(app, cid),
            ),
            SubPage::CustomerEditor => {
                let t = if app.cust_form.editing_id.is_some() {
                    "编辑客户"
                } else {
                    "新建客户"
                };
                (
                    t,
                    r#"<button type="button" class="m3-btn-filled sm" data-action="save-customer">保存</button>"#.to_string(),
                    render_customer_editor_page(app),
                )
            }
            SubPage::SettingsWebDav => (
                "WebDAV 云同步",
                String::new(),
                render_settings_webdav_page(app),
            ),
            SubPage::SettingsPresets => (
                "常用快捷词条",
                String::new(),
                render_settings_presets_page(app),
            ),
            SubPage::SettingsData => (
                "本地备份与数据",
                String::new(),
                render_settings_data_page(app),
            ),
            SubPage::RecycleBin => {
                let trash_cnt = query_trashed_records(&app.vault.records).len()
                    + query_trashed_customers(&app.vault.customers).len();
                let right = if trash_cnt > 0 {
                    r#"<button type="button" class="m3-btn-text danger" data-action="ask-empty-trash">清空</button>"#.to_string()
                } else {
                    String::new()
                };
                ("回收站", right, render_recycle_bin_page(app))
            }
            SubPage::SettingsRoot => ("设置", String::new(), render_settings_root(app)),
            SubPage::ExportCenter => ("导出", String::new(), render_export_center_page(app)),
            SubPage::ExportMonthly => (
                "月度结算表",
                String::new(),
                render_monthly_export_page(app),
            ),
            SubPage::QuoteTable => ("报价表", String::new(), render_quote_page(app)),
        };

        return format!(
            r#"
            <header class="m3-top-bar subpage">
                <button type="button" class="m3-icon-btn" data-action="nav-back" aria-label="返回">{ico_back}</button>
                <h1 class="m3-top-title">{title}</h1>
                <div class="m3-top-actions">{right_act}</div>
            </header>
            <main class="m3-main subpage-body">
                {body}
            </main>
            {dp_html}
            {dialog_html}
            "#,
            ico_back = icon("arrow_back"),
            title = title,
            right_act = right_act,
            body = body,
            dp_html = dp_html,
            dialog_html = dialog_html,
        );
    }

    // 根页面（含 M3 Top Bar + 主体 + FAB + M3 80dp Navigation Bar）
    let sync_icon_btn = if app.busy_sync {
        format!(
            r#"<button type="button" class="m3-icon-btn m3-spin-ico" title="正在同步">{}</button>"#,
            icon("sync")
        )
    } else if app.webdav.is_configured() {
        format!(
            r#"<button type="button" class="m3-icon-btn" data-action="quick-sync" title="立即同步">{}</button>"#,
            icon("cloud_done")
        )
    } else {
        String::new()
    };

    let (top_title, extra_top_btn, main_body, fab_html) = match app.root_tab {
        RootTab::Records => (
            "维修记录",
            format!(
                r#"{sync}<button type="button" class="m3-icon-btn" data-action="open-export-center" title="导出表格">{dl}</button><button type="button" class="m3-icon-btn" data-action="open-presets" title="常用快捷词条">{bm}</button><button type="button" class="m3-icon-btn" data-action="open-settings" title="设置">{settings_ico}</button>"#,
                sync = sync_icon_btn,
                dl = icon("download"),
                bm = icon("bookmark"),
                settings_ico = icon("nav_settings")
            ),
            render_records_root(app, today_ymd, month_start_ymd, current_ym),
            format!(
                r#"<button type="button" class="m3-fab" data-action="open-new-record">{add}<span>记一笔</span></button>"#,
                add = icon("add")
            ),
        ),
        RootTab::Stats => (
            "对账统计",
            sync_icon_btn,
            render_stats_root(app, current_ym),
            String::new(),
        ),
        RootTab::Customers => (
            "客户档案",
            sync_icon_btn,
            render_customers_root(app),
            format!(
                r#"<button type="button" class="m3-fab" data-action="open-new-customer">{add}<span>新建客户</span></button>"#,
                add = icon("add")
            ),
        ),
    };

    let nav_item = |tab: RootTab, label: &str, ico_key: &str, fill_key: &str, tab_val: &str| {
        let active = app.root_tab == tab;
        format!(
            r#"
            <button type="button" class="m3-nav-item {cls}" data-action="switch-tab" data-tab="{tab_val}">
                <span class="m3-nav-pill">{ico}</span>
                <span class="m3-nav-label">{label}</span>
            </button>
            "#,
            cls = if active { "active" } else { "" },
            tab_val = tab_val,
            ico = if active { icon(fill_key) } else { icon(ico_key) },
            label = label,
        )
    };

    format!(
        r#"
        <header class="m3-top-bar">
            <h1 class="m3-top-title">{top_title}</h1>
            <div class="m3-top-actions">{extra_top_btn}</div>
        </header>

        <main class="m3-main">
            {main_body}
        </main>

        {fab_html}

        <nav class="m3-nav-bar">
            {n1}{n2}{n3}
        </nav>

        {dp_html}
        {dialog_html}
        "#,
        top_title = top_title,
        extra_top_btn = extra_top_btn,
        main_body = main_body,
        fab_html = fab_html,
        n1 = nav_item(RootTab::Records, "记录", "nav_records", "nav_records_fill", "records"),
        n2 = nav_item(RootTab::Stats, "对账", "nav_stats", "nav_stats_fill", "stats"),
        n3 = nav_item(
            RootTab::Customers,
            "客户",
            "nav_customers",
            "nav_customers_fill",
            "customers"
        ),
        dp_html = dp_html,
        dialog_html = dialog_html,
    )
}

// ======================= Tab 1: 维修记录首页 =======================

pub fn render_records_summary_html(filtered: &[RepairRecord], current_ym: &str) -> String {
    let stats = compute_stats(filtered, current_ym);
    format!(
        r#"
        <div class="m3-summary-strip">
            <div class="m3-sum-item">
                <span class="m3-sum-lbl">单数</span>
                <span class="m3-sum-val">{cnt}</span>
            </div>
            <div class="m3-sum-item">
                <span class="m3-sum-lbl">合计金额</span>
                <span class="m3-sum-val primary">¥{tot}</span>
            </div>
            <div class="m3-sum-item">
                <span class="m3-sum-lbl">待结账</span>
                <span class="m3-sum-val unpaid">¥{unp}</span>
            </div>
        </div>
        "#,
        cnt = stats.total_records,
        tot = format_cents_yuan(stats.total_amount_cents),
        unp = format_cents_yuan(stats.unpaid_amount_cents),
    )
}

pub fn render_record_card_item(rec: &RepairRecord, show_timestamps: bool) -> String {
    let type_badge = match rec.customer_type {
        CustomerType::Company => r#"<span class="m3-badge company">公司</span>"#,
        CustomerType::Personal => r#"<span class="m3-badge personal">个人</span>"#,
    };

    let room_badge = if !rec.room_number.trim().is_empty() {
        format!(
            r#"<span class="m3-badge room">{}</span>"#,
            esc(rec.room_number.trim())
        )
    } else {
        String::new()
    };

    let pay_cls = match rec.payment_status {
        PaymentStatus::Paid => "m3-pay-pill paid",
        PaymentStatus::Unpaid => "m3-pay-pill unpaid",
    };

    let phone_btn = if !rec.customer_phone.trim().is_empty() {
        let p = esc(rec.customer_phone.trim());
        format!(
            r#"<button type="button" class="m3-phone-btn" data-action="dial-phone" data-phone="{p}">{ico} {p}</button>"#,
            ico = icon("call"),
            p = p
        )
    } else {
        String::new()
    };

    let note_html = if !rec.notes.trim().is_empty() {
        format!(r#"<div class="m3-rec-note">{}</div>"#, esc(rec.notes.trim()))
    } else {
        String::new()
    };

    let ts_footer = if show_timestamps {
        let created_str = format_datetime_utc8(rec.created_at, false);
        let updated_str = format_datetime_utc8(rec.updated_at, false);
        format!(
            r#"
            <div class="m3-rec-timestamps">
                <span>填写 {created_str} · 修改 {updated_str}</span>
                <div class="m3-card-inline-acts">
                    <button type="button" class="m3-mini-act tonal" data-action="repeat-record" data-id="{id}">+再记</button>
                    <button type="button" class="m3-mini-act" data-action="edit-record" data-id="{id}">编辑</button>
                </div>
            </div>
            "#,
            created_str = esc(&created_str),
            updated_str = esc(&updated_str),
            id = esc(&rec.id),
        )
    } else {
        format!(
            r#"
            <div class="m3-rec-timestamps">
                <span></span>
                <div class="m3-card-inline-acts">
                    <button type="button" class="m3-mini-act tonal" data-action="repeat-record" data-id="{id}">+再记</button>
                    <button type="button" class="m3-mini-act" data-action="edit-record" data-id="{id}">编辑</button>
                </div>
            </div>
            "#,
            id = esc(&rec.id),
        )
    };

    format!(
        r#"
        <article class="m3-card clickable" data-action="open-record-detail" data-id="{id}">
            <div class="m3-rec-head">
                <div class="m3-rec-title-wrap">
                    {type_badge}
                    <span class="m3-rec-cust">{cust_title}</span>
                    {room_badge}
                </div>
                <div class="m3-rec-amount-col">
                    <span class="m3-rec-price">¥{price}</span>
                    <button type="button" class="{pay_cls}" data-action="toggle-payment" data-id="{id}">
                        {pay_lbl}
                    </button>
                </div>
            </div>

            <div class="m3-rec-body">{content}</div>
            {note_html}

            <div class="m3-rec-meta-row">
                <span class="m3-rec-date">维修日期 {rdate}</span>
                {phone_btn}
            </div>

            {ts_footer}
        </article>
        "#,
        id = esc(&rec.id),
        type_badge = type_badge,
        cust_title = esc(&rec.customer_display_name()),
        room_badge = room_badge,
        price = rec.formatted_price(),
        pay_cls = pay_cls,
        pay_lbl = rec.payment_status.label(),
        content = esc(&rec.repair_content),
        note_html = note_html,
        rdate = esc(&rec.repair_date),
        phone_btn = phone_btn,
        ts_footer = ts_footer,
    )
}

pub fn render_records_list_html(app: &UiApp, filtered: &[RepairRecord]) -> String {
    if filtered.is_empty() {
        let has_any = app.vault.records.iter().any(|r| !r.is_deleted());
        if !has_any {
            return format!(
                r#"
                <div class="m3-empty">
                    <div class="m3-empty-ico">{ico}</div>
                    <h3>暂无维修记录</h3>
                    <p>点击右下角「记一笔」添加首条维修单，或在设置中配置 WebDAV 同步已有数据。</p>
                </div>
                "#,
                ico = icon("nav_records")
            );
        } else {
            return format!(
                r#"
                <div class="m3-empty">
                    <div class="m3-empty-ico">{ico}</div>
                    <h3>无匹配记录</h3>
                    <p>当前筛选条件下没有找到对应的维修单。</p>
                    <button type="button" class="m3-btn-tonal" data-action="reset-filter">清除筛选</button>
                </div>
                "#,
                ico = icon("search")
            );
        }
    }

    let mut out = String::new();
    for r in filtered {
        out.push_str(&render_record_card_item(r, app.settings.show_record_timestamps));
    }
    out
}

fn render_date_trigger(target: &str, val: Option<&str>, empty_text: &str) -> String {
    let v = val.unwrap_or("").trim();
    let (cls, txt) = if v.is_empty() {
        ("m3-date-trigger empty", empty_text.to_string())
    } else {
        ("m3-date-trigger", esc(v))
    };
    format!(
        r#"<button type="button" class="{cls}" data-action="open-dp" data-target="{target}"><span>{txt}</span>{ico}</button>"#,
        cls = cls,
        target = target,
        txt = txt,
        ico = icon("calendar")
    )
}

fn render_records_root(
    app: &UiApp,
    today_ymd: &str,
    month_start_ymd: &str,
    current_ym: &str,
) -> String {
    let filtered = query_records(&app.vault.records, &app.filter);
    let summary_html = render_records_summary_html(&filtered, current_ym);
    let list_html = render_records_list_html(app, &filtered);

    let tune_cls = if app.show_adv_filter || has_active_filter(&app.filter) {
        "m3-icon-btn sm active"
    } else {
        "m3-icon-btn sm"
    };

    let cust_banner = if let Some(cid) = app
        .filter
        .customer_id
        .as_deref()
        .filter(|s| !s.is_empty())
    {
        let cname = app
            .vault
            .customers
            .iter()
            .find(|c| c.id == cid)
            .map(|c| c.display_title())
            .unwrap_or_else(|| "指定客户".to_string());
        format!(
            r#"<div class="m3-active-banner">
                <span>客户筛选：{}</span>
                <button type="button" data-action="clear-customer-filter">清除</button>
            </div>"#,
            esc(&cname)
        )
    } else {
        String::new()
    };

    let adv_panel = if app.show_adv_filter {
        let mut cust_opts = String::from(r#"<option value="">全部客户</option>"#);
        for c in query_customers(&app.vault.customers, None, None) {
            let sel = if app.filter.customer_id.as_deref() == Some(c.id.as_str()) {
                "selected"
            } else {
                ""
            };
            cust_opts.push_str(&format!(
                r#"<option value="{}" {}>{}</option>"#,
                esc(&c.id),
                sel,
                esc(&c.display_title())
            ));
        }

        format!(
            r#"
            <div class="m3-filter-card">
                <div class="m3-field">
                    <label class="m3-label">客户档案</label>
                    <select id="flt-customer-select" class="m3-select">{cust_opts}</select>
                </div>
                <div class="m3-grid-2">
                    <div class="m3-field">
                        <label class="m3-label">手机号</label>
                        <input id="flt-phone" type="tel" inputmode="tel" class="m3-input" placeholder="号码或后四位" value="{phone}" />
                    </div>
                    <div class="m3-field">
                        <label class="m3-label">姓名</label>
                        <input id="flt-name" type="text" class="m3-input" placeholder="客户姓名" value="{cname}" />
                    </div>
                    <div class="m3-field">
                        <label class="m3-label">公司名称</label>
                        <input id="flt-company" type="text" class="m3-input" placeholder="公司名称" value="{comp}" />
                    </div>
                    <div class="m3-field">
                        <label class="m3-label">指定维修日期</label>
                        {dp_exact}
                    </div>
                </div>
                <div class="m3-grid-2">
                    <div class="m3-field">
                        <label class="m3-label">起始日期</label>
                        {dp_from}
                    </div>
                    <div class="m3-field">
                        <label class="m3-label">结束日期</label>
                        {dp_to}
                    </div>
                </div>
                <div style="display:flex;justify-content:flex-end;">
                    <button type="button" class="m3-btn-text" data-action="reset-filter">重置筛选</button>
                </div>
            </div>
            "#,
            cust_opts = cust_opts,
            phone = esc(app.filter.phone.as_deref().unwrap_or("")),
            cname = esc(app.filter.customer_name.as_deref().unwrap_or("")),
            comp = esc(app.filter.company_name.as_deref().unwrap_or("")),
            dp_exact = render_date_trigger("filter_exact", app.filter.repair_date.as_deref(), "选择日期"),
            dp_from = render_date_trigger("filter_from", app.filter.date_from.as_deref(), "起始日期"),
            dp_to = render_date_trigger("filter_to", app.filter.date_to.as_deref(), "结束日期"),
        )
    } else {
        String::new()
    };

    let chip = |selected: bool, action: &str, attr_k: &str, attr_v: &str, txt: &str| {
        let cls = if selected { "m3-chip selected" } else { "m3-chip" };
        let chk = if selected { icon("check") } else { "" };
        let extra = if attr_k.is_empty() {
            String::new()
        } else {
            format!(r#"data-{}="{}""#, attr_k, attr_v)
        };
        format!(
            r#"<button type="button" class="{cls}" data-action="{action}" {extra}>{chk}<span>{txt}</span></button>"#
        )
    };

    let reset_chip = if has_active_filter(&app.filter) {
        r#"<button type="button" class="m3-chip reset-chip" data-action="reset-filter">清空</button>"#
    } else {
        ""
    };

    format!(
        r#"
        <div class="m3-search-bar">
            <span class="search-lead">{ico_search}</span>
            <input id="flt-keyword" type="search" class="m3-search-input"
                placeholder="搜索姓名、电话、公司、房间或内容"
                value="{kw}" />
            <button type="button" class="{tune_cls}" data-action="toggle-adv-filter" title="精准筛选">
                {ico_tune}
            </button>
        </div>

        <div class="m3-chip-scroll">
            {c_all}
            {c_comp}
            {c_pers}
            {c_today}
            {c_month}
            {c_unpaid}
            {reset_chip}
        </div>

        {cust_banner}
        {adv_panel}

        <div id="records-summary-host">{summary_html}</div>
        <div id="records-list-host" class="m3-list">{list_html}</div>
        "#,
        ico_search = icon("search"),
        kw = esc(app.filter.keyword.as_deref().unwrap_or("")),
        tune_cls = tune_cls,
        ico_tune = icon("tune"),
        c_all = chip(app.filter.customer_type.is_none(), "set-type-filter", "val", "", "全部"),
        c_comp = chip(
            app.filter.customer_type == Some(CustomerType::Company),
            "set-type-filter",
            "val",
            "company",
            "公司"
        ),
        c_pers = chip(
            app.filter.customer_type == Some(CustomerType::Personal),
            "set-type-filter",
            "val",
            "personal",
            "个人"
        ),
        c_today = chip(
            app.filter.repair_date.as_deref() == Some(today_ymd),
            "quick-date-filter",
            "range",
            "today",
            "今天"
        ),
        c_month = chip(
            app.filter.date_from.as_deref() == Some(month_start_ymd),
            "quick-date-filter",
            "range",
            "month",
            "本月"
        ),
        c_unpaid = chip(
            app.filter.payment_status == Some(PaymentStatus::Unpaid),
            "toggle-unpaid-filter",
            "",
            "",
            "待结账"
        ),
        reset_chip = reset_chip,
        cust_banner = cust_banner,
        adv_panel = adv_panel,
        summary_html = summary_html,
        list_html = list_html,
    )
}

// ======================= 二级页：维修记录详情 =======================

fn render_record_detail_page(app: &UiApp, rid: &str) -> String {
    let Some(rec) = app
        .vault
        .records
        .iter()
        .find(|r| r.id == rid && !r.is_deleted())
    else {
        return r#"<div class="m3-empty"><h3>未找到该维修记录</h3></div>"#.to_string();
    };

    let pay_cls = match rec.payment_status {
        PaymentStatus::Paid => "m3-pay-pill paid",
        PaymentStatus::Unpaid => "m3-pay-pill unpaid",
    };

    let phone_row = if !rec.customer_phone.trim().is_empty() {
        let p = esc(rec.customer_phone.trim());
        format!(
            r#"<div class="m3-kv-row">
                <span class="m3-kv-k">联系电话</span>
                <span class="m3-kv-v">
                    <button type="button" class="m3-phone-btn" data-action="dial-phone" data-phone="{p}">{ico} {p}</button>
                </span>
            </div>"#,
            ico = icon("call"),
            p = p
        )
    } else {
        String::new()
    };

    let cust_jump_btn = if !rec.customer_id.is_empty() {
        format!(
            r#"<button type="button" class="m3-btn-tonal" data-action="open-customer-detail" data-cid="{}">查看该客户档案</button>"#,
            esc(&rec.customer_id)
        )
    } else {
        String::new()
    };

    format!(
        r#"
        <section class="m3-detail-hero">
            <div style="display:flex;justify-content:space-between;align-items:center;">
                <span class="m3-badge {bcls}">{blbl}</span>
                <button type="button" class="{pay_cls}" data-action="toggle-payment" data-id="{id}">
                    {pay_lbl}（点击切换）
                </button>
            </div>
            <div class="m3-detail-price">¥{price}</div>
            <div style="font-size:16px;font-weight:600;color:var(--md-on-surface);">{content}</div>
        </section>

        <section class="m3-section-card">
            <h2 class="m3-section-title">单据信息</h2>
            <div>
                <div class="m3-kv-row">
                    <span class="m3-kv-k">客户名称</span>
                    <span class="m3-kv-v">{cust_title}</span>
                </div>
                {phone_row}
                <div class="m3-kv-row">
                    <span class="m3-kv-k">房间 / 门牌</span>
                    <span class="m3-kv-v">{room}</span>
                </div>
                <div class="m3-kv-row">
                    <span class="m3-kv-k">维修日期</span>
                    <span class="m3-kv-v">{rdate}</span>
                </div>
                <div class="m3-kv-row">
                    <span class="m3-kv-k">备注说明</span>
                    <span class="m3-kv-v">{notes}</span>
                </div>
                <div class="m3-kv-row">
                    <span class="m3-kv-k">填写时间</span>
                    <span class="m3-kv-v">{created_at}</span>
                </div>
                <div class="m3-kv-row">
                    <span class="m3-kv-k">修改时间</span>
                    <span class="m3-kv-v">{updated_at}</span>
                </div>
            </div>
        </section>

        <div class="m3-grid-2">
            <button type="button" class="m3-btn-tonal" data-action="repeat-record" data-id="{id}">+ 给该客户再记一单</button>
            <button type="button" class="m3-btn-tonal" data-action="share-single-record" data-id="{id}">{ico_share} 分享/复制单据</button>
        </div>

        <div style="display:flex;gap:10px;flex-wrap:wrap;">
            {cust_jump_btn}
            <button type="button" class="m3-btn-outlined" style="flex:1;" data-action="edit-record" data-id="{id}">编辑记录</button>
            <button type="button" class="m3-btn-outlined danger" data-action="ask-delete-record" data-id="{id}">删除</button>
        </div>
        "#,
        bcls = if rec.customer_type == CustomerType::Company {
            "company"
        } else {
            "personal"
        },
        blbl = rec.customer_type.label(),
        pay_cls = pay_cls,
        id = esc(&rec.id),
        pay_lbl = rec.payment_status.label(),
        price = rec.formatted_price(),
        content = esc(&rec.repair_content),
        cust_title = esc(&rec.customer_display_name()),
        phone_row = phone_row,
        room = if rec.room_number.trim().is_empty() {
            "—".to_string()
        } else {
            esc(rec.room_number.trim())
        },
        rdate = esc(&rec.repair_date),
        notes = if rec.notes.trim().is_empty() {
            "—".to_string()
        } else {
            esc(rec.notes.trim())
        },
        created_at = esc(&format_datetime_utc8(rec.created_at, true)),
        updated_at = esc(&format_datetime_utc8(rec.updated_at, true)),
        ico_share = icon("share"),
        cust_jump_btn = cust_jump_btn,
    )
}

// ======================= 二级页：新增 / 编辑维修记录 =======================

pub fn render_customer_picker_dropdown_html(app: &UiApp) -> String {
    let list = query_customers(&app.vault.customers, Some(&app.form.picker_query), None);
    if list.is_empty() {
        return r#"<div style="padding:12px;text-align:center;font-size:13px;color:var(--md-on-surface-variant);">无匹配老客户，直接填写将自动建档</div>"#.to_string();
    }
    let mut out = String::new();
    for c in list.into_iter().take(12) {
        let mut sub = Vec::new();
        if !c.phone.trim().is_empty() {
            sub.push(esc(c.phone.trim()));
        }
        if !c.default_room.trim().is_empty() {
            sub.push(esc(c.default_room.trim()));
        }
        out.push_str(&format!(
            r#"
            <button type="button" class="m3-picker-item" data-action="pick-customer" data-cid="{id}">
                <span style="font-size:14px;font-weight:600;">{title}</span>
                <span style="font-size:12px;color:var(--md-on-surface-variant);">{sub}</span>
            </button>
            "#,
            id = esc(&c.id),
            title = esc(&c.display_title()),
            sub = sub.join(" · ")
        ));
    }
    out
}

fn render_record_editor_page(app: &UiApp) -> String {
    let f = &app.form;

    let picker_html = if app.vault.customers.iter().any(|c| !c.is_deleted()) {
        let drop_html = if f.picker_open {
            format!(
                r#"<div id="picker-results-host" class="m3-picker-dropdown">{}</div>"#,
                render_customer_picker_dropdown_html(app)
            )
        } else {
            String::new()
        };
        format!(
            r#"
            <div class="m3-picker-wrap">
                <div class="m3-picker-bar">
                    {ico_s}
                    <input id="form-cust-picker-input" type="search" placeholder="选择已有客户自动带入" value="{pq}" />
                    <button type="button" class="m3-btn-text" data-action="toggle-picker">{lbl}</button>
                </div>
                {drop_html}
            </div>
            "#,
            ico_s = icon("search"),
            pq = esc(&f.picker_query),
            lbl = if f.picker_open { "收起" } else { "选客户" },
            drop_html = drop_html
        )
    } else {
        String::new()
    };

    let linked_banner = if let Some(ref cid) = f.customer_id {
        let cname = app
            .vault
            .customers
            .iter()
            .find(|c| &c.id == cid)
            .map(|c| c.display_title())
            .unwrap_or_else(|| "已选客户".to_string());
        format!(
            r#"<div class="m3-active-banner">
                <span>已关联：{}</span>
                <button type="button" data-action="unlink-form-customer">解除关联</button>
            </div>"#,
            esc(&cname)
        )
    } else {
        String::new()
    };

    let recent_rooms = if let Some(ref cid) = f.customer_id {
        let cust = app.vault.customers.iter().find(|c| &c.id == cid);
        customer_recent_rooms(cust, &app.vault.records, cid)
    } else {
        Vec::new()
    };

    let room_chips = if !recent_rooms.is_empty() {
        let mut s = String::from(r#"<div class="m3-chip-scroll">"#);
        for rm in recent_rooms {
            s.push_str(&format!(
                r#"<button type="button" class="m3-chip tonal" data-action="fill-room" data-val="{v}">{v}</button>"#,
                v = esc(&rm)
            ));
        }
        s.push_str("</div>");
        s
    } else {
        String::new()
    };

    let mut content_chips = String::new();
    for item in &app.settings.content_presets {
        let price_cents = item.price_cents.unwrap_or(0);
        let price_badge = item
            .formatted_price_compact()
            .map(|p| format!(r#" <span class="m3-chip-price">¥{}</span>"#, p))
            .unwrap_or_default();
        content_chips.push_str(&format!(
            r#"<button type="button" class="m3-chip tonal" data-action="append-content" data-val="{v}" data-price="{pc}"><span>+{v}</span>{pb}</button>"#,
            v = esc(&item.text),
            pc = price_cents,
            pb = price_badge,
        ));
    }

    let mut note_chips = String::new();
    for item in &app.settings.note_presets {
        note_chips.push_str(&format!(
            r#"<button type="button" class="m3-chip tonal" data-action="append-note" data-val="{v}">+{v}</button>"#,
            v = esc(item)
        ));
    }

    let edit_ts_info = if f.editing_id.is_some() && f.orig_created_at > 0 {
        format!(
            r#"<div style="font-size:12px;color:var(--md-on-surface-variant);text-align:center;font-variant-numeric:tabular-nums;">
                填写时间：{} &nbsp;·&nbsp; 上次修改：{}
            </div>"#,
            esc(&format_datetime_utc8(f.orig_created_at, true)),
            esc(&format_datetime_utc8(f.orig_updated_at, true)),
        )
    } else {
        String::new()
    };

    format!(
        r#"
        {picker_html}
        {linked_banner}

        <section class="m3-section-card">
            <div class="m3-segmented">
                <button type="button" class="m3-seg-item {c_comp}" data-action="set-form-ctype" data-val="company">
                    {chk_comp}<span>公司客户</span>
                </button>
                <button type="button" class="m3-seg-item {c_pers}" data-action="set-form-ctype" data-val="personal">
                    {chk_pers}<span>个人客户</span>
                </button>
            </div>

            <div class="m3-field">
                <label class="m3-label">公司名称</label>
                <input id="form-company" type="text" class="m3-input" placeholder="{comp_ph}" value="{comp}" />
            </div>

            <div class="m3-grid-2">
                <div class="m3-field">
                    <label class="m3-label">联系人</label>
                    <input id="form-cust-name" type="text" class="m3-input" value="{cname}" />
                </div>
                <div class="m3-field">
                    <label class="m3-label">联系电话</label>
                    <input id="form-cust-phone" type="tel" inputmode="tel" class="m3-input" value="{cphone}" />
                </div>
            </div>
        </section>

        <section class="m3-section-card">
            <h2 class="m3-section-title">维修明细</h2>

            <div class="m3-grid-2">
                <div class="m3-field">
                    <label class="m3-label">房间 / 门牌</label>
                    <input id="form-room" type="text" class="m3-input" value="{room}" />
                </div>
                <div class="m3-field">
                    <label class="m3-label">维修日期 <span class="m3-req">*</span></label>
                    {dp_record}
                </div>
            </div>

            <div style="display:flex;justify-content:space-between;align-items:center;gap:8px;">
                <div style="flex:1;min-width:0;">{room_chips}</div>
                <div style="display:flex;gap:4px;flex-shrink:0;">
                    <button type="button" class="m3-mini-act" data-action="set-form-date" data-offset="0">今天</button>
                    <button type="button" class="m3-mini-act" data-action="set-form-date" data-offset="-1">昨天</button>
                    <button type="button" class="m3-mini-act" data-action="set-form-date" data-offset="-2">前天</button>
                </div>
            </div>

            <div class="m3-field">
                <label class="m3-label">维修内容 <span class="m3-req">*</span></label>
                <textarea id="form-content" rows="3" class="m3-textarea">{content}</textarea>
                <div class="m3-chip-scroll">{content_chips}</div>
            </div>

            <div class="m3-grid-2" style="align-items:end;">
                <div class="m3-field">
                    <label class="m3-label">金额 (元)</label>
                    <div class="m3-price-box">
                        <span class="m3-price-prefix">¥</span>
                        <input id="form-price" type="text" inputmode="decimal" class="m3-input price" placeholder="0.00" value="{price}" />
                    </div>
                </div>
                <div class="m3-field">
                    <label class="m3-label">结算状态</label>
                    <div class="m3-segmented" style="height:46px;">
                        <button type="button" class="m3-seg-item {p_paid}" data-action="set-form-pay" data-val="paid">已结清</button>
                        <button type="button" class="m3-seg-item {p_unpaid}" data-action="set-form-pay" data-val="unpaid">待结账</button>
                    </div>
                </div>
            </div>

            <div class="m3-field">
                <label class="m3-label">备注</label>
                <textarea id="form-notes" rows="2" class="m3-textarea" placeholder="选填">{notes}</textarea>
                <div class="m3-chip-scroll">{note_chips}</div>
            </div>
        </section>

        {edit_ts_info}

        <button type="button" class="m3-btn-filled lg" data-action="save-record">保存记录</button>
        "#,
        picker_html = picker_html,
        linked_banner = linked_banner,
        c_comp = if f.customer_type == CustomerType::Company { "active" } else { "" },
        c_pers = if f.customer_type == CustomerType::Personal { "active" } else { "" },
        chk_comp = if f.customer_type == CustomerType::Company { icon("check") } else { "" },
        chk_pers = if f.customer_type == CustomerType::Personal { icon("check") } else { "" },
        comp_ph = if f.customer_type == CustomerType::Personal { "选填" } else { "" },
        comp = esc(&f.company_name),
        cname = esc(&f.customer_name),
        cphone = esc(&f.customer_phone),
        room = esc(&f.room_number),
        dp_record = render_date_trigger("record_form", Some(&f.repair_date), "选择日期"),
        room_chips = room_chips,
        content = esc(&f.repair_content),
        content_chips = content_chips,
        price = esc(&f.unit_price_text),
        p_paid = if f.payment_status == PaymentStatus::Paid { "active" } else { "" },
        p_unpaid = if f.payment_status == PaymentStatus::Unpaid { "active" } else { "" },
        notes = esc(&f.notes),
        note_chips = note_chips,
        edit_ts_info = edit_ts_info,
    )
}

// ======================= Tab 2: 对账统计 =======================

fn render_stats_root(app: &UiApp, current_ym: &str) -> String {
    let flt = RecordFilter {
        date_from: app.stats_from.clone(),
        date_to: app.stats_to.clone(),
        ..Default::default()
    };
    let recs = query_records(&app.vault.records, &flt);
    let stats = compute_stats(&recs, current_ym);

    // 汇总每位有待结账款的客户
    let mut unpaid_map: std::collections::HashMap<String, (String, String, usize, i64)> =
        std::collections::HashMap::new();
    for r in &recs {
        if r.payment_status == PaymentStatus::Unpaid {
            let key = if !r.customer_id.is_empty() {
                r.customer_id.clone()
            } else {
                format!("raw:{}", r.customer_display_name())
            };
            let entry = unpaid_map.entry(key).or_insert_with(|| {
                (
                    r.customer_id.clone(),
                    r.customer_display_name(),
                    0,
                    0,
                )
            });
            entry.2 += 1;
            entry.3 += r.unit_price_cents;
        }
    }
    let mut unpaid_list: Vec<(String, String, usize, i64)> = unpaid_map.into_values().collect();
    unpaid_list.sort_by(|a, b| b.3.cmp(&a.3));

    let unpaid_section = if unpaid_list.is_empty() {
        r#"<div style="padding:18px;text-align:center;color:var(--md-on-surface-variant);font-size:13.5px;">所选时段内所有账单均已结清</div>"#.to_string()
    } else {
        let mut items = String::new();
        for (cid, title, cnt, cents) in unpaid_list {
            let settle_btn = if !cid.is_empty() {
                format!(
                    r#"<button type="button" class="m3-mini-act tonal" data-action="ask-settle-customer" data-cid="{}">一键结清</button>"#,
                    esc(&cid)
                )
            } else {
                String::new()
            };
            let open_act = if !cid.is_empty() {
                format!(r#"data-action="open-customer-detail" data-cid="{}""#, esc(&cid))
            } else {
                String::new()
            };
            items.push_str(&format!(
                r#"
                <div class="m3-list-item interactive" {open_act}>
                    <div class="m3-item-main">
                        <div class="m3-item-title">{title}</div>
                        <div class="m3-item-sub">待结 {cnt} 单</div>
                    </div>
                    <div style="text-align:right;display:flex;align-items:center;gap:10px;">
                        <span style="font-weight:700;color:var(--md-unpaid-fg);font-variant-numeric:tabular-nums;">¥{amt}</span>
                        {settle_btn}
                    </div>
                </div>
                "#,
                open_act = open_act,
                title = esc(&title),
                cnt = cnt,
                amt = format_cents_yuan(cents),
                settle_btn = settle_btn,
            ));
        }
        items
    };

    let pchip = |preset: StatsRangePreset, code: &str, lbl: &str| {
        let sel = app.stats_preset == preset;
        format!(
            r#"<button type="button" class="m3-chip {cls}" data-action="set-stats-preset" data-preset="{code}">{chk}<span>{lbl}</span></button>"#,
            cls = if sel { "selected" } else { "" },
            code = code,
            chk = if sel { icon("check") } else { "" },
            lbl = lbl
        )
    };

    let style_seg = {
        let s0 = if app.settings.stats_style == 0 { "active" } else { "" };
        let s1 = if app.settings.stats_style == 1 { "active" } else { "" };
        let s2 = if app.settings.stats_style == 2 { "active" } else { "" };
        format!(
            r#"<div class="m3-segmented cols-3" style="margin-bottom:2px;">
                <button type="button" class="m3-seg-item {s0}" data-action="set-stats-style" data-style="0">经典</button>
                <button type="button" class="m3-seg-item {s1}" data-action="set-stats-style" data-style="1">渐变</button>
                <button type="button" class="m3-seg-item {s2}" data-action="set-stats-style" data-style="2">极简</button>
            </div>"#,
            s0 = s0,
            s1 = s1,
            s2 = s2,
        )
    };

    let share_btn = format!(
        r#"<button type="button" class="m3-btn-tonal" data-action="share-stats-statement">{ico_share} 复制/分享对账单</button>"#,
        ico_share = icon("share")
    );
    let export_btn = format!(
        r#"<button type="button" class="m3-btn-outlined" data-action="export-stats-csv">{ico_dl} 导出 CSV 表格</button>"#,
        ico_dl = icon("download")
    );

    let kpi_classic = format!(
        r#"
        <section class="m3-section-card">
            <h2 class="m3-section-title">时段收支总览</h2>
            <div class="m3-grid-2">
                <div class="m3-sum-item"><span class="m3-sum-lbl">总金额 ({cnt} 单)</span><span class="m3-sum-val primary" style="font-size:22px;">¥{tot}</span></div>
                <div class="m3-sum-item"><span class="m3-sum-lbl">待收账款</span><span class="m3-sum-val unpaid" style="font-size:22px;">¥{unpaid}</span></div>
                <div class="m3-sum-item"><span class="m3-sum-lbl">已结清金额</span><span class="m3-sum-val" style="color:var(--md-paid-fg);">¥{paid}</span></div>
                <div class="m3-sum-item"><span class="m3-sum-lbl">客户结构</span><span class="m3-sum-val" style="font-size:14.5px;">公司 {comp} · 个人 {pers}</span></div>
            </div>
            <div class="m3-grid-2" style="margin-top:4px;">{share}{export}</div>
        </section>"#,
        cnt = stats.total_records,
        tot = format_cents_yuan(stats.total_amount_cents),
        unpaid = format_cents_yuan(stats.unpaid_amount_cents),
        paid = format_cents_yuan(stats.paid_amount_cents),
        comp = stats.company_records,
        pers = stats.personal_records,
        share = share_btn,
        export = export_btn,
    );

    let kpi_modern = format!(
        r#"
        <section class="m3-stats-hero">
            <div class="m3-stats-hero-top">
                <div>
                    <span class="m3-stats-hero-lbl">时段总收入</span>
                    <span class="m3-stats-hero-big">¥{tot}</span>
                    <span class="m3-stats-hero-sub">共 {cnt} 单 · 公司 {comp} 单 · 个人 {pers} 单</span>
                </div>
                <div class="m3-stats-ring" style="--p:{pct}%;"><span>{pct}%</span></div>
            </div>
            <div class="m3-stats-hero-grid">
                <div class="m3-stats-hero-cell paid"><span>已结清</span><b>¥{paid}</b></div>
                <div class="m3-stats-hero-cell unpaid"><span>待收账款</span><b>¥{unpaid}</b></div>
            </div>
            <div class="m3-grid-2" style="margin-top:10px;">{share}{export}</div>
        </section>"#,
        cnt = stats.total_records,
        tot = format_cents_yuan(stats.total_amount_cents),
        unpaid = format_cents_yuan(stats.unpaid_amount_cents),
        paid = format_cents_yuan(stats.paid_amount_cents),
        comp = stats.company_records,
        pers = stats.personal_records,
        pct = {
            if stats.total_amount_cents > 0 {
                (stats.paid_amount_cents * 100 / stats.total_amount_cents).clamp(0, 100)
            } else {
                0
            }
        },
        share = share_btn,
        export = export_btn,
    );

    let kpi_minimal = format!(
        r#"
        <section class="m3-section-card" style="padding:16px;">
            <div style="display:flex;align-items:baseline;gap:16px;flex-wrap:wrap;">
                <div><div style="font-size:13px;color:var(--md-on-surface-variant);">总收入</div><div style="font-size:26px;font-weight:800;">¥{tot}</div></div>
                <div><div style="font-size:13px;color:var(--md-on-surface-variant);">待收</div><div style="font-size:20px;font-weight:700;color:var(--md-unpaid-fg);">¥{unpaid}</div></div>
                <div><div style="font-size:13px;color:var(--md-on-surface-variant);">已结</div><div style="font-size:20px;font-weight:700;color:var(--md-paid-fg);">¥{paid}</div></div>
                <div style="margin-left:auto;font-size:13px;color:var(--md-on-surface-variant);">{cnt} 单 · 公司 {comp} · 个人 {pers}</div>
            </div>
            <div class="m3-grid-2" style="margin-top:12px;">{share}{export}</div>
        </section>"#,
        cnt = stats.total_records,
        tot = format_cents_yuan(stats.total_amount_cents),
        unpaid = format_cents_yuan(stats.unpaid_amount_cents),
        paid = format_cents_yuan(stats.paid_amount_cents),
        comp = stats.company_records,
        pers = stats.personal_records,
        share = share_btn,
        export = export_btn,
    );

    let kpi = match app.settings.stats_style {
        1 => kpi_modern,
        2 => kpi_minimal,
        _ => kpi_classic,
    };

    format!(
        r#"
        {style_seg}
        <div class="m3-chip-scroll">
            {p1}{p2}{p3}{p4}
        </div>

        <div class="m3-grid-2">
            {dp_sfrom}
            {dp_sto}
        </div>

        {kpi}

        <div class="m3-group-header">待结账客户汇总</div>
        <div class="m3-settings-group">
            {unpaid_section}
        </div>
        "#,
        style_seg = style_seg,
        p1 = pchip(StatsRangePreset::ThisMonth, "this_month", "本月"),
        p2 = pchip(StatsRangePreset::PrevMonth, "prev_month", "上月"),
        p3 = pchip(StatsRangePreset::ThisYear, "this_year", "本年"),
        p4 = pchip(StatsRangePreset::All, "all", "全部时间"),
        dp_sfrom = render_date_trigger("stats_from", app.stats_from.as_deref(), "起始日期"),
        dp_sto = render_date_trigger("stats_to", app.stats_to.as_deref(), "结束日期"),
        kpi = kpi,
        unpaid_section = unpaid_section,
    )
}

// ======================= Tab 3: 客户档案列表 & 客户详情/编辑 =======================

pub fn render_customers_list_html(app: &UiApp) -> String {
    let customers = query_customers(
        &app.vault.customers,
        Some(&app.cust_search),
        app.cust_type_filter,
    );

    if customers.is_empty() {
        return format!(
            r#"
            <div class="m3-empty">
                <div class="m3-empty-ico">{ico}</div>
                <h3>暂无匹配客户</h3>
                <p>点击右下角「新建客户」添加常客，或在记一笔维修时自动归档。</p>
            </div>
            "#,
            ico = icon("nav_customers")
        );
    }

    let mut out = String::new();
    for c in customers {
        let mut count = 0usize;
        let mut total_cents = 0i64;
        let mut unpaid_cents = 0i64;
        for r in &app.vault.records {
            if !r.is_deleted() && r.customer_id == c.id {
                count += 1;
                total_cents += r.unit_price_cents;
                if r.payment_status == PaymentStatus::Unpaid {
                    unpaid_cents += r.unit_price_cents;
                }
            }
        }

        let badge = match c.customer_type {
            CustomerType::Company => r#"<span class="m3-badge company">公司</span>"#,
            CustomerType::Personal => r#"<span class="m3-badge personal">个人</span>"#,
        };

        let phone_btn = if !c.phone.trim().is_empty() {
            let p = esc(c.phone.trim());
            format!(
                r#"<button type="button" class="m3-phone-btn" data-action="dial-phone" data-phone="{p}">{ico} {p}</button>"#,
                ico = icon("call"),
                p = p
            )
        } else {
            String::new()
        };

        let unpaid_tag = if unpaid_cents > 0 {
            format!(
                r#" · <span style="color:var(--md-unpaid-fg);font-weight:600;">待结 ¥{}</span>"#,
                format_cents_yuan(unpaid_cents)
            )
        } else {
            String::new()
        };

        let mut meta_parts = Vec::new();
        if !c.default_room.trim().is_empty() {
            meta_parts.push(format!("房间 {}", esc(c.default_room.trim())));
        }
        if !c.address.trim().is_empty() {
            meta_parts.push(esc(c.address.trim()));
        }

        out.push_str(&format!(
            r#"
            <article class="m3-card clickable" data-action="open-customer-detail" data-cid="{id}">
                <div class="m3-rec-head">
                    <div class="m3-rec-title-wrap">
                        {badge}
                        <span class="m3-rec-cust">{title}</span>
                    </div>
                    {phone_btn}
                </div>
                {meta_row}
                <div class="m3-rec-timestamps">
                    <span>累计 {count} 单 · 总额 ¥{tot}{unpaid_tag}</span>
                    <div class="m3-card-inline-acts">
                        <button type="button" class="m3-mini-act tonal" data-action="new-record-for-customer" data-cid="{id}">+记维修</button>
                    </div>
                </div>
            </article>
            "#,
            id = esc(&c.id),
            badge = badge,
            title = esc(&c.display_title()),
            phone_btn = phone_btn,
            meta_row = if meta_parts.is_empty() {
                String::new()
            } else {
                format!(
                    r#"<div style="margin-top:6px;font-size:13px;color:var(--md-on-surface-variant);">{}</div>"#,
                    meta_parts.join(" · ")
                )
            },
            count = count,
            tot = format_cents_yuan(total_cents),
            unpaid_tag = unpaid_tag,
        ));
    }
    out
}

fn render_customers_root(app: &UiApp) -> String {
    let list_html = render_customers_list_html(app);
    let cchip = |tp: Option<CustomerType>, val: &str, lbl: &str| {
        let sel = app.cust_type_filter == tp;
        format!(
            r#"<button type="button" class="m3-chip {cls}" data-action="set-cust-list-type" data-val="{val}">{chk}<span>{lbl}</span></button>"#,
            cls = if sel { "selected" } else { "" },
            val = val,
            chk = if sel { icon("check") } else { "" },
            lbl = lbl
        )
    };

    format!(
        r#"
        <div class="m3-search-bar">
            <span class="search-lead">{ico_s}</span>
            <input id="cust-search-input" type="search" class="m3-search-input"
                placeholder="搜索客户姓名、电话或公司"
                value="{q}" />
        </div>
        <div class="m3-chip-scroll">
            {c1}{c2}{c3}
        </div>
        <div id="customers-list-host" class="m3-list">
            {list_html}
        </div>
        "#,
        ico_s = icon("search"),
        q = esc(&app.cust_search),
        c1 = cchip(None, "", "全部客户"),
        c2 = cchip(Some(CustomerType::Company), "company", "公司客户"),
        c3 = cchip(Some(CustomerType::Personal), "personal", "个人客户"),
        list_html = list_html,
    )
}

fn render_customer_detail_page(app: &UiApp, cid: &str) -> String {
    let Some(c) = app
        .vault
        .customers
        .iter()
        .find(|x| x.id == cid && !x.is_deleted())
    else {
        return r#"<div class="m3-empty"><h3>未找到该客户</h3></div>"#.to_string();
    };

    let flt = RecordFilter {
        customer_id: Some(c.id.clone()),
        ..Default::default()
    };
    let recs = query_records(&app.vault.records, &flt);
    let stats = compute_stats(&recs, "");

    let phone_act = if !c.phone.trim().is_empty() {
        let p = esc(c.phone.trim());
        format!(
            r#"<button type="button" class="m3-phone-btn" data-action="dial-phone" data-phone="{p}">{ico} 拨打 {p}</button>"#,
            ico = icon("call"),
            p = p
        )
    } else {
        String::new()
    };

    let settle_btn = if stats.unpaid_amount_cents > 0 {
        format!(
            r#"<button type="button" class="m3-btn-tonal" data-action="ask-settle-customer" data-cid="{id}">{ico} 一键结清待结账</button>"#,
            id = esc(&c.id),
            ico = icon("done_all")
        )
    } else {
        String::new()
    };

    let recs_html = render_customer_records_html(app, cid);

    format!(
        r#"
        <section class="m3-detail-hero">
            <div style="display:flex;justify-content:space-between;align-items:center;gap:8px;">
                <span class="m3-badge {bcls}">{blbl}</span>
                {phone_act}
            </div>
            <div style="font-size:20px;font-weight:700;">{title}</div>
            {sub_info}
            <div class="m3-summary-strip" style="background:var(--md-surface-container-lowest);margin-top:4px;">
                <div class="m3-sum-item">
                    <span class="m3-sum-lbl">维修次数</span>
                    <span class="m3-sum-val">{cnt}</span>
                </div>
                <div class="m3-sum-item">
                    <span class="m3-sum-lbl">累计总额</span>
                    <span class="m3-sum-val primary">¥{tot}</span>
                </div>
                <div class="m3-sum-item">
                    <span class="m3-sum-lbl">待结账</span>
                    <span class="m3-sum-val unpaid">¥{unp}</span>
                </div>
            </div>
        </section>

        <div style="display:flex;flex-wrap:wrap;gap:8px;">
            <button type="button" class="m3-btn-filled" style="flex:1;" data-action="new-record-for-customer" data-cid="{id}">+ 给该客户记维修</button>
            <button type="button" class="m3-btn-tonal" data-action="share-customer-statement" data-cid="{id}">{ico_share} 复制对账单</button>
            {settle_btn}
        </div>

        <div style="display:flex;justify-content:space-between;align-items:center;">
            <span class="m3-group-header">历史维修记录 ({cnt})</span>
            <button type="button" class="m3-btn-text danger" data-action="ask-delete-customer" data-cid="{id}">删除客户</button>
        </div>

        <div class="m3-search-bar" style="margin-bottom:8px;">
            <span class="search-lead">{search_ico}</span>
            <input id="cust-detail-search" type="text" class="m3-search-input" placeholder="搜索维修内容、日期、房间号" value="{cust_search}" />
        </div>

        <div class="m3-list" id="cust-detail-records-host">
            {recs_html}
        </div>
        "#,
        bcls = if c.customer_type == CustomerType::Company {
            "company"
        } else {
            "personal"
        },
        blbl = c.customer_type.label(),
        phone_act = phone_act,
        title = esc(&c.display_title()),
        sub_info = {
            let mut v = Vec::new();
            if !c.default_room.trim().is_empty() {
                v.push(format!("常用房间：{}", esc(c.default_room.trim())));
            }
            if !c.address.trim().is_empty() {
                v.push(format!("地址：{}", esc(c.address.trim())));
            }
            if !c.notes.trim().is_empty() {
                v.push(format!("备注：{}", esc(c.notes.trim())));
            }
            if v.is_empty() {
                String::new()
            } else {
                format!(
                    r#"<div style="font-size:13px;color:var(--md-on-surface-variant);">{}</div>"#,
                    v.join(" · ")
                )
            }
        },
        cnt = stats.total_records,
        tot = format_cents_yuan(stats.total_amount_cents),
        unp = format_cents_yuan(stats.unpaid_amount_cents),
        id = esc(&c.id),
        ico_share = icon("share"),
        settle_btn = settle_btn,
        recs_html = recs_html,
        search_ico = icon("search"),
        cust_search = esc(&app.cust_detail_search),
    )
}

/// 渲染某个客户的历史维修记录（支持搜索过滤与按月分组，便于记录多时快速定位）
pub fn render_customer_records_html(app: &UiApp, cid: &str) -> String {
    let flt = RecordFilter {
        customer_id: Some(cid.to_string()),
        ..Default::default()
    };
    let mut recs = query_records(&app.vault.records, &flt);

    let kw = app.cust_detail_search.trim().to_lowercase();
    if !kw.is_empty() {
        recs.retain(|r| {
            r.repair_date.to_lowercase().contains(&kw)
                || r.repair_content.to_lowercase().contains(&kw)
                || r.room_number.to_lowercase().contains(&kw)
                || r.notes.to_lowercase().contains(&kw)
                || r.customer_name.to_lowercase().contains(&kw)
        });
    }

    if recs.is_empty() {
        return r#"<div class="m3-empty"><p>没有匹配的维修记录</p></div>"#.to_string();
    }

    let mut out = String::new();
    let mut cur_month = String::new();
    for r in &recs {
        let m = if r.repair_date.len() >= 7 {
            &r.repair_date[..7]
        } else {
            "未分组"
        };
        if m != cur_month {
            cur_month = m.to_string();
            out.push_str(&format!(
                r#"<div class="m3-group-header" style="margin-top:4px;">{}</div>"#,
                format_month_label_cn(m)
            ));
        }
        out.push_str(&render_record_card_item(r, app.settings.show_record_timestamps));
    }
    out
}

fn render_customer_editor_page(app: &UiApp) -> String {
    let m = &app.cust_form;
    format!(
        r#"
        <section class="m3-section-card">
            <div class="m3-segmented">
                <button type="button" class="m3-seg-item {c_comp}" data-action="set-cust-form-type" data-val="company">
                    {chk_comp}<span>公司客户</span>
                </button>
                <button type="button" class="m3-seg-item {c_pers}" data-action="set-cust-form-type" data-val="personal">
                    {chk_pers}<span>个人客户</span>
                </button>
            </div>

            <div class="m3-field">
                <label class="m3-label">公司名称</label>
                <input id="cust-form-company" type="text" class="m3-input" placeholder="{comp_ph}" value="{comp}" />
            </div>

            <div class="m3-grid-2">
                <div class="m3-field">
                    <label class="m3-label">姓名 / 联系人</label>
                    <input id="cust-form-name" type="text" class="m3-input" value="{name}" />
                </div>
                <div class="m3-field">
                    <label class="m3-label">联系电话</label>
                    <input id="cust-form-phone" type="tel" inputmode="tel" class="m3-input" value="{phone}" />
                </div>
            </div>

            <div class="m3-grid-2">
                <div class="m3-field">
                    <label class="m3-label">常用房间</label>
                    <input id="cust-form-room" type="text" class="m3-input" placeholder="选填" value="{room}" />
                </div>
                <div class="m3-field">
                    <label class="m3-label">地址</label>
                    <input id="cust-form-addr" type="text" class="m3-input" placeholder="选填" value="{addr}" />
                </div>
            </div>

            <div class="m3-field">
                <label class="m3-label">备注</label>
                <input id="cust-form-notes" type="text" class="m3-input" placeholder="选填" value="{notes}" />
            </div>
        </section>

        <button type="button" class="m3-btn-filled lg" data-action="save-customer">保存客户</button>
        "#,
        c_comp = if m.customer_type == CustomerType::Company { "active" } else { "" },
        c_pers = if m.customer_type == CustomerType::Personal { "active" } else { "" },
        chk_comp = if m.customer_type == CustomerType::Company { icon("check") } else { "" },
        chk_pers = if m.customer_type == CustomerType::Personal { icon("check") } else { "" },
        comp_ph = if m.customer_type == CustomerType::Personal { "选填" } else { "" },
        comp = esc(&m.company_name),
        name = esc(&m.name),
        phone = esc(&m.phone),
        room = esc(&m.default_room),
        addr = esc(&m.address),
        notes = esc(&m.notes),
    )
}

// ======================= Tab 4: 设置中心 & 各二级设置页 =======================

fn render_settings_root(app: &UiApp) -> String {
    let w = &app.webdav;
    let s = &app.settings;

    let wd_sub = if w.is_configured() {
        let sync_mode = if w.auto_sync { "自动同步" } else { "手动同步" };
        let t = w
            .last_sync_at
            .map(format_short_md_hm_utc8)
            .unwrap_or_else(|| "未同步".to_string());
        format!(
            "{} · 留{}份 · {}",
            sync_mode,
            w.effective_max_backups(),
            t
        )
    } else {
        "未配置 · 点击设置云端自动同步".to_string()
    };

    let trash_cnt = query_trashed_records(&app.vault.records).len()
        + query_trashed_customers(&app.vault.customers).len();
    let trash_days = s.effective_trash_days();
    let trash_sub = if s.trash_enabled {
        format!("共 {} 项可恢复 · {}天自动清除", trash_cnt, trash_days)
    } else {
        format!("已关闭 · 现有 {} 项", trash_cnt)
    };

    let rec_cnt = app.vault.records.iter().filter(|r| !r.is_deleted()).count();
    let cust_cnt = app
        .vault
        .customers
        .iter()
        .filter(|c| !c.is_deleted())
        .count();

    let seed_btn = |seed: ColorSeed, hex: &str| {
        let cls = if s.color_seed == seed {
            "m3-seed-dot active"
        } else {
            "m3-seed-dot"
        };
        format!(
            r#"<button type="button" class="{cls}" data-action="set-color-seed" data-seed="{code}">
                <span class="seed-swatch" style="background:{hex};"></span>
                <span>{lbl}</span>
            </button>"#,
            cls = cls,
            code = seed.as_str(),
            hex = hex,
            lbl = seed.label()
        )
    };

    let td_btn = |days: u32| {
        let cls = if trash_days == days {
            "m3-seg-item active"
        } else {
            "m3-seg-item"
        };
        format!(
            r#"<button type="button" class="{cls}" data-action="set-trash-days" data-days="{days}">{days}天</button>"#,
        )
    };

    format!(
        r#"
        <div class="m3-group-header">同步与备份</div>
        <div class="m3-settings-group">
            <button type="button" class="m3-list-item interactive" data-action="open-subpage" data-page="webdav">
                <div class="m3-item-ico">{ico_cloud}</div>
                <div class="m3-item-main">
                    <div class="m3-item-title">WebDAV 云同步与备份</div>
                    <div class="m3-item-sub">{wd_sub}</div>
                </div>
                {ico_next}
            </button>
            <button type="button" class="m3-list-item interactive" data-action="open-subpage" data-page="trash">
                <div class="m3-item-ico">{ico_del}</div>
                <div class="m3-item-main">
                    <div class="m3-item-title">回收站</div>
                    <div class="m3-item-sub">{trash_sub}</div>
                </div>
                {ico_next}
            </button>
            <button type="button" class="m3-list-item interactive" data-action="open-subpage" data-page="data">
                <div class="m3-item-ico">{ico_storage}</div>
                <div class="m3-item-main">
                    <div class="m3-item-title">本地备份与数据管理</div>
                    <div class="m3-item-sub">导出 CSV / JSON、导入恢复与清理</div>
                </div>
                {ico_next}
            </button>
        </div>

        <div class="m3-group-header">回收站设置</div>
        <div class="m3-settings-group">
            <div class="m3-list-item">
                <div class="m3-item-main">
                    <div class="m3-item-title">开启回收站</div>
                    <div class="m3-item-sub">删除记录先移入回收站，误删可恢复</div>
                </div>
                <label class="m3-switch">
                    <input type="checkbox" data-action="toggle-trash-enabled" {chk_trash} />
                    <span class="m3-switch-track"></span>
                </label>
            </div>
            <div class="m3-list-item">
                <div class="m3-item-main">
                    <div class="m3-item-title">删除二次确认</div>
                    <div class="m3-item-sub">删除时需输入「确认删除」</div>
                </div>
                <label class="m3-switch">
                    <input type="checkbox" data-action="toggle-confirm-delete" {chk_del_confirm} />
                    <span class="m3-switch-track"></span>
                </label>
            </div>
            <div class="m3-list-item" style="flex-direction:column;align-items:stretch;gap:8px;">
                <div class="m3-item-title">回收站自动清理周期</div>
                <div class="m3-segmented cols-4">
                    {td15}{td30}{td60}{td90}
                </div>
            </div>
        </div>

        <div class="m3-group-header">记账与显示偏好</div>
        <div class="m3-settings-group">
            <div class="m3-list-item" style="flex-direction:column;align-items:stretch;gap:8px;">
                <div class="m3-item-title">新建记录默认客户类型</div>
                <div class="m3-segmented">
                    <button type="button" class="m3-seg-item {dc_comp}" data-action="set-def-ctype" data-val="company">公司客户</button>
                    <button type="button" class="m3-seg-item {dc_pers}" data-action="set-def-ctype" data-val="personal">个人客户</button>
                </div>
            </div>

            <div class="m3-list-item" style="flex-direction:column;align-items:stretch;gap:8px;">
                <div class="m3-item-title">新建记录默认结算状态</div>
                <div class="m3-segmented">
                    <button type="button" class="m3-seg-item {dp_paid}" data-action="set-def-pay" data-val="paid">已结清</button>
                    <button type="button" class="m3-seg-item {dp_unpaid}" data-action="set-def-pay" data-val="unpaid">待结账</button>
                </div>
            </div>

            <button type="button" class="m3-list-item interactive" data-action="open-subpage" data-page="presets">
                <div class="m3-item-ico">{ico_bm}</div>
                <div class="m3-item-main">
                    <div class="m3-item-title">常用快捷词条与预设单价</div>
                    <div class="m3-item-sub">维修词条 {cp_len} 个 · 备注词条 {np_len} 个</div>
                </div>
                {ico_next}
            </button>

            <div class="m3-list-item" style="flex-direction:column;align-items:stretch;gap:6px;">
                <div class="m3-item-title">对账单署名</div>
                <div style="display:flex;gap:8px;">
                    <input id="set-shop-name" type="text" class="m3-input" style="height:40px;" placeholder="选填（分享对账单抬头）" value="{shop}" />
                    <button type="button" class="m3-btn-tonal" style="height:40px;flex-shrink:0;" data-action="save-shop-name">保存</button>
                </div>
            </div>

            <div class="m3-list-item">
                <div class="m3-item-main">
                    <div class="m3-item-title">卡片显示填写与修改时间</div>
                    <div class="m3-item-sub">列表卡片底部展示读写时间戳</div>
                </div>
                <label class="m3-switch">
                    <input type="checkbox" data-action="toggle-show-ts" {chk_ts} />
                    <span class="m3-switch-track"></span>
                </label>
            </div>

            <div class="m3-list-item">
                <div class="m3-item-main">
                    <div class="m3-item-title">未保存退出确认</div>
                    <div class="m3-item-sub">编辑中途返回时提示确认</div>
                </div>
                <label class="m3-switch">
                    <input type="checkbox" data-action="toggle-confirm-discard" {chk_discard} />
                    <span class="m3-switch-track"></span>
                </label>
            </div>
        </div>

        <div class="m3-group-header">外观与主题</div>
        <div class="m3-settings-group">
            <div class="m3-list-item" style="flex-direction:column;align-items:stretch;gap:8px;">
                <div class="m3-item-title">深浅色外观</div>
                <div class="m3-segmented cols-3">
                    <button type="button" class="m3-seg-item {tm_sys}" data-action="set-theme-mode" data-mode="system">跟随系统</button>
                    <button type="button" class="m3-seg-item {tm_lt}" data-action="set-theme-mode" data-mode="light">浅色</button>
                    <button type="button" class="m3-seg-item {tm_dk}" data-action="set-theme-mode" data-mode="dark">深色</button>
                </div>
            </div>
            <div class="m3-list-item" style="flex-direction:column;align-items:stretch;gap:8px;">
                <div class="m3-item-title">主题色板</div>
                <div class="m3-seed-row">
                    {s_blue}{s_teal}{s_violet}{s_amber}
                </div>
            </div>
        </div>

        <div class="m3-group-header">关于</div>
        <div class="m3-settings-group">
            <div class="m3-list-item">
                <div class="m3-item-ico">{ico_info}</div>
                <div class="m3-item-main">
                    <div class="m3-item-title">FixLog v1.0.1</div>
                    <div class="m3-item-sub">{rec_cnt} 条维修记录 · {cust_cnt} 位客户档案</div>
                </div>
            </div>
        </div>
        "#,
        ico_cloud = icon("cloud"),
        wd_sub = esc(&wd_sub),
        ico_del = icon("delete"),
        trash_sub = esc(&trash_sub),
        ico_next = icon("chevron_right"),
        ico_storage = icon("storage"),
        chk_trash = if s.trash_enabled { "checked" } else { "" },
        chk_del_confirm = if s.confirm_delete_required { "checked" } else { "" },
        td15 = td_btn(15),
        td30 = td_btn(30),
        td60 = td_btn(60),
        td90 = td_btn(90),
        dc_comp = if s.default_customer_type == CustomerType::Company { "active" } else { "" },
        dc_pers = if s.default_customer_type == CustomerType::Personal { "active" } else { "" },
        dp_paid = if s.default_payment_status == PaymentStatus::Paid { "active" } else { "" },
        dp_unpaid = if s.default_payment_status == PaymentStatus::Unpaid { "active" } else { "" },
        ico_bm = icon("bookmark"),
        cp_len = s.content_presets.len(),
        np_len = s.note_presets.len(),
        shop = esc(&s.shop_name),
        chk_ts = if s.show_record_timestamps { "checked" } else { "" },
        chk_discard = if s.confirm_before_discard { "checked" } else { "" },
        tm_sys = if s.theme_mode == ThemeMode::System { "active" } else { "" },
        tm_lt = if s.theme_mode == ThemeMode::Light { "active" } else { "" },
        tm_dk = if s.theme_mode == ThemeMode::Dark { "active" } else { "" },
        s_blue = seed_btn(ColorSeed::Blue, "#295EA7"),
        s_teal = seed_btn(ColorSeed::Teal, "#006A60"),
        s_violet = seed_btn(ColorSeed::Violet, "#65558F"),
        s_amber = seed_btn(ColorSeed::Amber, "#855300"),
        ico_info = icon("info"),
        rec_cnt = rec_cnt,
        cust_cnt = cust_cnt,
    )
}

fn render_monthly_export_page(app: &UiApp) -> String {
    let s = &app.settings;
    let header = &s.monthly_settlement_header;
    let filename = &s.monthly_settlement_filename;
    let col_room = &s.monthly_col_room;
    let col_date = &s.monthly_col_date;
    let col_content = &s.monthly_col_content;
    let col_amount = &s.monthly_col_amount;
    let col_note = &s.monthly_col_note;

    let mut cust_opts = String::from(r#"<option value="">全部客户</option>"#);
    for c in query_customers(&app.vault.customers, None, None) {
        let sel = if app.settings.monthly_customer_id == c.id {
            "selected"
        } else {
            ""
        };
        cust_opts.push_str(&format!(
            r#"<option value="{}" {}>{}</option>"#,
            esc(&c.id),
            sel,
            esc(&c.display_title())
        ));
    }

    let from_label = if s.monthly_date_from.trim().is_empty() {
        "起始日期".to_string()
    } else {
        s.monthly_date_from.clone()
    };
    let to_label = if s.monthly_date_to.trim().is_empty() {
        "结束日期".to_string()
    } else {
        s.monthly_date_to.clone()
    };

    // 预览表格构建（按月分组，支持单元格编辑）
    let editable = s.monthly_editable;
    let blank_notes = s.monthly_blank_notes;

    let mut months: Vec<String> = Vec::new();
    for r in &app.monthly_edit_rows {
        let m = if r.date.len() >= 7 {
            r.date[..7].to_string()
        } else {
            "未分组".to_string()
        };
        if !months.contains(&m) {
            months.push(m);
        }
    }

    let mut body_rows = String::new();
    let mut total = 0.0f64;
    for m in &months {
        let mut m_total = 0.0f64;
        for (idx, r) in app
            .monthly_edit_rows
            .iter()
            .enumerate()
            .filter(|(_, r)| r.date.starts_with(m))
        {
            let price = parse_price_plain(&r.price).unwrap_or(0.0);
            m_total += price;
            let note = if blank_notes {
                String::new()
            } else {
                r.note.clone()
            };
            if editable {
                body_rows.push_str(&format!(
                    r#"<tr>
                        <td><input id="monthly-cell-{idx}-room" class="m3-input m3-table-input" value="{room}" /></td>
                        <td><input id="monthly-cell-{idx}-date" class="m3-input m3-table-input" value="{date}" /></td>
                        <td><input id="monthly-cell-{idx}-content" class="m3-input m3-table-input" value="{content}" /></td>
                        <td><input id="monthly-cell-{idx}-price" class="m3-input m3-table-input num" value="{price}" /></td>
                        <td><input id="monthly-cell-{idx}-note" class="m3-input m3-table-input" value="{note}" /></td>
                    </tr>"#,
                    idx = idx,
                    room = esc(&r.room),
                    date = esc(&r.date),
                    content = esc(&r.content),
                    price = esc(&r.price),
                    note = esc(&note),
                ));
            } else {
                body_rows.push_str(&format!(
                    r#"<tr><td>{}</td><td>{}</td><td>{}</td><td class="num">{}</td><td>{}</td></tr>"#,
                    esc(&r.room),
                    esc(&r.date),
                    esc(&r.content),
                    esc(&r.price),
                    esc(&note),
                ));
            }
        }
        if s.monthly_show_subtotal {
            body_rows.push_str(&format!(
                r#"<tr class="subtotal"><td colspan="3">{} 合计</td><td class="num">{}</td><td></td></tr>"#,
                format_month_label_cn(m),
                format_plain_num(m_total)
            ));
        }
        total += m_total;
    }
    let total_row = if s.monthly_show_total && !app.monthly_edit_rows.is_empty() {
        format!(
            r#"<tr class="total"><td colspan="3">总计</td><td class="num">{}</td><td></td></tr>"#,
            format_plain_num(total)
        )
    } else {
        String::new()
    };

    format!(
        r#"
        <div class="m3-settings-group">
            <div class="m3-item-title" style="padding:12px 14px 4px;">数据源 · 给谁开结算表</div>
            <div style="padding:0 14px 12px;">
                <label class="m3-label">客户 / 公司</label>
                <select id="monthly-customer-select" class="m3-select">{cust_opts}</select>
                <div class="m3-grid-2" style="margin-top:8px;">
                    <button type="button" class="m3-date-trigger" data-action="open-dp" data-target="monthly_from">{from_label}</button>
                    <button type="button" class="m3-date-trigger" data-action="open-dp" data-target="monthly_to">{to_label}</button>
                </div>
            </div>
        </div>

        <div class="m3-settings-group">
            <div class="m3-list-item" style="flex-direction:column;align-items:stretch;gap:8px;">
                <div class="m3-item-title">表格标题（表头）</div>
                <input id="monthly-header-input" type="text" class="m3-input" value="{header}" placeholder="维修月度结算表" />
            </div>
            <div class="m3-list-item" style="flex-direction:column;align-items:stretch;gap:8px;">
                <div class="m3-item-title">导出文件名</div>
                <input id="monthly-filename-input" type="text" class="m3-input" value="{filename}" placeholder="维修月度结算表" />
            </div>
        </div>

        <div class="m3-settings-group">
            <div class="m3-item-title" style="padding:12px 14px 4px;">列名设置（顶栏）</div>
            <div class="m3-grid-2" style="padding:0 12px 12px;">
                <div class="m3-field"><label class="m3-label">房间列</label><input id="monthly-col-room" type="text" class="m3-input" value="{col_room}" /></div>
                <div class="m3-field"><label class="m3-label">时间列</label><input id="monthly-col-date" type="text" class="m3-input" value="{col_date}" /></div>
                <div class="m3-field"><label class="m3-label">内容列</label><input id="monthly-col-content" type="text" class="m3-input" value="{col_content}" /></div>
                <div class="m3-field"><label class="m3-label">单价列</label><input id="monthly-col-amount" type="text" class="m3-input" value="{col_amount}" /></div>
                <div class="m3-field"><label class="m3-label">备注列</label><input id="monthly-col-note" type="text" class="m3-input" value="{col_note}" /></div>
            </div>
        </div>

        <div class="m3-settings-group">
            <div class="m3-list-item">
                <div class="m3-item-main">
                    <div class="m3-item-title">月度汇总</div>
                    <div class="m3-item-sub">每月明细后追加当月金额合计</div>
                </div>
                <label class="m3-switch">
                    <input type="checkbox" data-action="toggle-monthly-subtotal" {chk_subtotal} />
                    <span class="m3-switch-track"></span>
                </label>
            </div>
            <div class="m3-list-item">
                <div class="m3-item-main">
                    <div class="m3-item-title">总计</div>
                    <div class="m3-item-sub">表格末尾追加总金额合计</div>
                </div>
                <label class="m3-switch">
                    <input type="checkbox" data-action="toggle-monthly-total" {chk_total} />
                    <span class="m3-switch-track"></span>
                </label>
            </div>
            <div class="m3-list-item">
                <div class="m3-item-main">
                    <div class="m3-item-title">备注栏留空</div>
                    <div class="m3-item-sub">导出的备注列清空</div>
                </div>
                <label class="m3-switch">
                    <input type="checkbox" data-action="toggle-monthly-blank-notes" {chk_blank} />
                    <span class="m3-switch-track"></span>
                </label>
            </div>
            <div class="m3-list-item">
                <div class="m3-item-main">
                    <div class="m3-item-title">内容可编辑</div>
                    <div class="m3-item-sub">预览表格单元格可直接修改</div>
                </div>
                <label class="m3-switch">
                    <input type="checkbox" data-action="toggle-monthly-editable" {chk_edit} />
                    <span class="m3-switch-track"></span>
                </label>
            </div>
        </div>

        <div class="m3-preview-card">
            <h3 class="m3-preview-title" id="monthly-preview-title">{header}</h3>
            <div class="m3-table-wrap">
                <table class="m3-preview-table m3-editable">
                    <thead><tr><th id="m-col-room">{col_room}</th><th id="m-col-date">{col_date}</th><th id="m-col-content">{col_content}</th><th id="m-col-amount">{col_amount}</th><th id="m-col-note">{col_note}</th></tr></thead>
                    <tbody>{body_rows}{total_row}</tbody>
                </table>
            </div>
            <div class="m3-preview-hint">共 {cnt} 条记录 · 按月份分组</div>
        </div>

        <div class="m3-grid-2" style="margin-top:12px;">
            <button type="button" class="m3-btn-tonal" data-action="export-monthly-xlsx">{dl} 导出</button>
            <button type="button" class="m3-btn-filled" data-action="share-monthly-xlsx">{share_ico} 导出并分享</button>
        </div>
        "#,
        cust_opts = cust_opts,
        from_label = esc(&from_label),
        to_label = esc(&to_label),
        header = esc(header),
        filename = esc(filename),
        col_room = esc(col_room),
        col_date = esc(col_date),
        col_content = esc(col_content),
        col_amount = esc(col_amount),
        col_note = esc(col_note),
        chk_subtotal = if s.monthly_show_subtotal { "checked" } else { "" },
        chk_total = if s.monthly_show_total { "checked" } else { "" },
        chk_blank = if s.monthly_blank_notes { "checked" } else { "" },
        chk_edit = if s.monthly_editable { "checked" } else { "" },
        body_rows = body_rows,
        total_row = total_row,
        cnt = app.monthly_edit_rows.len(),
        dl = icon("download"),
        share_ico = icon("share"),
    )
}

fn format_month_label_cn(ym: &str) -> String {
    if ym.len() >= 7 && ym.as_bytes()[4] == b'-' {
        let y = &ym[0..4];
        let m = &ym[5..7];
        format!("{}年{}月", y, m.trim_start_matches('0'))
    } else {
        ym.to_string()
    }
}

fn render_quote_page(app: &UiApp) -> String {
    let s = &app.settings;
    let header = &s.quote_header;
    let filename = &s.quote_filename;
    let columns = &s.quote_columns;
    let rows = &s.quote_rows;

    let mut thead = String::new();
    for (c, col) in columns.iter().enumerate() {
        let del_btn = if columns.len() > 1 {
            format!(
                r#"<button type="button" class="m3-icon-btn" data-action="del-quote-col" data-col="{c}" title="删除此列">{x}</button>"#,
                c = c,
                x = icon("close")
            )
        } else {
            String::new()
        };
        thead.push_str(&format!(
            r#"<th><div style="display:flex;align-items:center;gap:4px;"><input id="quote-colname-{c}" class="m3-input m3-table-input" value="{col}" placeholder="列名" />{del_btn}</div></th>"#,
            c = c,
            col = esc(col),
            del_btn = del_btn,
        ));
    }
    thead.push_str(&format!(
        r#"<th class="cell-act"><button type="button" class="m3-icon-btn" data-action="add-quote-col" title="添加列">{add}</button></th>"#,
        add = icon("add")
    ));

    let mut tbody = String::new();
    for (r, row) in rows.iter().enumerate() {
        tbody.push_str("<tr>");
        for c in 0..columns.len() {
            let val = row.get(c).cloned().unwrap_or_default();
            tbody.push_str(&format!(
                r#"<td><input id="quote-cell-{r}-{c}" class="m3-input m3-table-input" value="{val}" /></td>"#,
                r = r,
                c = c,
                val = esc(&val),
            ));
        }
        tbody.push_str(&format!(
            r#"<td class="cell-act"><button type="button" class="m3-icon-btn" data-action="del-quote-row" data-idx="{r}" title="删除此行">{del}</button></td>"#,
            r = r,
            del = icon("close")
        ));
        tbody.push_str("</tr>");
    }

    format!(
        r#"
        <div class="m3-settings-group">
            <div class="m3-list-item" style="flex-direction:column;align-items:stretch;gap:8px;">
                <div class="m3-item-title">表格标题（表头）</div>
                <input id="quote-header-input" type="text" class="m3-input" value="{header}" placeholder="维修报价表" />
            </div>
            <div class="m3-list-item" style="flex-direction:column;align-items:stretch;gap:8px;">
                <div class="m3-item-title">导出文件名</div>
                <input id="quote-filename-input" type="text" class="m3-input" value="{filename}" placeholder="维修报价表" />
            </div>
        </div>

        <div class="m3-preview-card">
            <h3 class="m3-preview-title" id="quote-preview-title">{header}</h3>
            <div class="m3-preview-hint">顶栏列名与每格内容均可直接编辑，右上角 + / × 增删行列</div>
            <div class="m3-table-wrap">
                <table class="m3-preview-table m3-editable">
                    <thead><tr>{thead}</tr></thead>
                    <tbody>{tbody}</tbody>
                </table>
            </div>
            <button type="button" class="m3-btn-tonal" style="margin-top:10px;" data-action="add-quote-row">{add} 添加一行</button>
        </div>

        <div class="m3-grid-2" style="margin-top:12px;">
            <button type="button" class="m3-btn-tonal" data-action="export-quote-xlsx">{dl} 导出</button>
            <button type="button" class="m3-btn-filled" data-action="share-quote-xlsx">{share_ico} 导出并分享</button>
        </div>
        "#,
        header = esc(header),
        filename = esc(filename),
        thead = thead,
        tbody = tbody,
        add = icon("add"),
        dl = icon("download"),
        share_ico = icon("share"),
    )
}

fn render_export_center_page(app: &UiApp) -> String {
    let rec_cnt = app.vault.records.iter().filter(|r| !r.is_deleted()).count();
    format!(
        r#"
        <div class="m3-group-header">Excel 表格</div>
        <div class="m3-settings-group">
            <button type="button" class="m3-list-item interactive" data-action="open-subpage" data-page="monthly">
                <div class="m3-item-ico">{ico_monthly}</div>
                <div class="m3-item-main">
                    <div class="m3-item-title">月度结算表</div>
                    <div class="m3-item-sub">按月汇总 · 可自定义表头与列名</div>
                </div>
                {ico_next}
            </button>
            <button type="button" class="m3-list-item interactive" data-action="open-subpage" data-page="quote">
                <div class="m3-item-ico">{ico_quote}</div>
                <div class="m3-item-main">
                    <div class="m3-item-title">报价表</div>
                    <div class="m3-item-sub">产品/维修项目 · 价格 · 备注</div>
                </div>
                {ico_next}
            </button>
        </div>

        <div class="m3-group-header">数据备份</div>
        <div class="m3-settings-group">
            <button type="button" class="m3-list-item interactive" data-action="export-all-csv">
                <div class="m3-item-ico">{ico_csv}</div>
                <div class="m3-item-main">
                    <div class="m3-item-title">导出全部记录为 CSV</div>
                    <div class="m3-item-sub">{rec_cnt} 条记录 · 存至 Download/FixLog</div>
                </div>
                {ico_next}
            </button>
            <button type="button" class="m3-list-item interactive" data-action="export-vault-json">
                <div class="m3-item-ico">{ico_json}</div>
                <div class="m3-item-main">
                    <div class="m3-item-title">导出完整 JSON 备份</div>
                    <div class="m3-item-sub">保存全部客户与记录到本地</div>
                </div>
                {ico_next}
            </button>
        </div>
        "#,
        ico_monthly = icon("download"),
        ico_quote = icon("storage"),
        ico_next = icon("chevron_right"),
        ico_csv = icon("download"),
        ico_json = icon("storage"),
        rec_cnt = rec_cnt,
    )
}

pub fn parse_price_plain(s: &str) -> Option<f64> {
    let t = s.trim().trim_start_matches('¥').trim_start_matches('￥');
    if t.is_empty() {
        return None;
    }
    t.replace(',', "").parse::<f64>().ok()
}

pub fn format_plain_num(v: f64) -> String {
    if v == v.trunc() && v.abs() < 1e15 {
        format!("{}", v as i64)
    } else {
        format!("{}", v)
    }
}

fn render_settings_webdav_page(app: &UiApp) -> String {
    let w = &app.webdav;
    let pwd_type = if app.show_password { "text" } else { "password" };
    let pwd_ico = if app.show_password {
        icon("eye_off")
    } else {
        icon("eye")
    };
    let keep = w.effective_max_backups();

    let last_time = w
        .last_sync_at
        .map(|ms| format_datetime_utc8(ms, true))
        .unwrap_or_else(|| "尚未同步".to_string());
    let dynamic_default_msg = format!(
        "开启自动同步后，自动合并并按时间保留最后 {} 份版本备份。",
        keep
    );
    let last_msg = w
        .last_sync_message
        .as_deref()
        .unwrap_or(&dynamic_default_msg);

    let backups_html = if !w.is_configured() {
        r#"<div style="padding:16px;text-align:center;font-size:13px;color:var(--md-on-surface-variant);">保存 WebDAV 配置并同步后，此处将显示云端保留的历史版本</div>"#.to_string()
    } else if app.loading_backups {
        r#"<div style="padding:16px;text-align:center;font-size:13px;color:var(--md-on-surface-variant);">正在读取云端备份列表...</div>"#.to_string()
    } else if app.cloud_backups.is_empty() {
        r#"<div style="padding:16px;text-align:center;font-size:13px;color:var(--md-on-surface-variant);">暂无云端历史版本快照</div>"#.to_string()
    } else {
        let mut s = String::new();
        for (i, b) in app.cloud_backups.iter().enumerate() {
            let sz_txt = b
                .size_bytes
                .map(|bytes| {
                    if bytes >= 1024 {
                        format!(" · {:.1} KB", (bytes as f64) / 1024.0)
                    } else {
                        format!(" · {} B", bytes)
                    }
                })
                .unwrap_or_default();
            let tag = if i == 0 { "最新" } else { "历史" };
            s.push_str(&format!(
                r#"
                <div class="m3-list-item">
                    <div class="m3-item-ico">{ico_h}</div>
                    <div class="m3-item-main">
                        <div class="m3-item-title">{time}</div>
                        <div class="m3-item-sub">{tag}副本{sz}</div>
                    </div>
                    <button type="button" class="m3-btn-tonal" style="height:34px;font-size:12.5px;" data-action="ask-restore-backup" data-file="{fname}">恢复</button>
                </div>
                "#,
                ico_h = icon("history"),
                time = esc(&b.display_time),
                tag = tag,
                sz = sz_txt,
                fname = esc(&b.filename),
            ));
        }
        s
    };

    format!(
        r#"
        <section class="m3-section-card">
            <h2 class="m3-section-title">服务器账号配置</h2>
            <div class="m3-chip-scroll">
                <button type="button" class="m3-chip tonal" data-action="preset-webdav" data-url="https://dav.jianguoyun.com/dav/">坚果云</button>
                <button type="button" class="m3-chip tonal" data-action="preset-webdav" data-url="http://127.0.0.1:3080/dav/">局域网内置服务</button>
            </div>

            <div class="m3-field">
                <label class="m3-label">WebDAV 地址</label>
                <input id="wd-url" type="url" class="m3-input" placeholder="https://" value="{url}" />
            </div>

            <div class="m3-grid-2">
                <div class="m3-field">
                    <label class="m3-label">用户名</label>
                    <input id="wd-user" type="text" class="m3-input" value="{user}" />
                </div>
                <div class="m3-field">
                    <label class="m3-label">密码 / 应用密码</label>
                    <div class="m3-pwd-box">
                        <input id="wd-pass" type="{pwd_type}" class="m3-input" value="{pass}" />
                        <button type="button" class="m3-pwd-eye" data-action="toggle-pwd-vis">{pwd_ico}</button>
                    </div>
                </div>
            </div>

            <div class="m3-field">
                <label class="m3-label">远端存放目录</label>
                <input id="wd-dir" type="text" class="m3-input" placeholder="/FixLog/" value="{dir}" />
            </div>
        </section>

        <section class="m3-section-card">
            <h2 class="m3-section-title">自动同步与版本保留</h2>

            <div style="display:flex;justify-content:space-between;align-items:center;gap:12px;">
                <div class="m3-item-main">
                    <div class="m3-item-title">自动同步</div>
                    <div class="m3-item-sub">启动及修改后自动后台同步</div>
                </div>
                <label class="m3-switch">
                    <input id="wd-autosync" type="checkbox" {auto_chk} />
                    <span class="m3-switch-track"></span>
                </label>
            </div>

            <div class="m3-field" style="margin-top:4px;">
                <label class="m3-label">按时间保留最新备份份数</label>
                <div class="m3-segmented cols-3">
                    <button type="button" class="m3-seg-item {k3}" data-action="set-wd-keep" data-keep="3">{c3}<span>最后 3 份</span></button>
                    <button type="button" class="m3-seg-item {k5}" data-action="set-wd-keep" data-keep="5">{c5}<span>最后 5 份</span></button>
                    <button type="button" class="m3-seg-item {k10}" data-action="set-wd-keep" data-keep="10">{c10}<span>最后 10 份</span></button>
                </div>
            </div>

            <div style="padding:10px 12px;border-radius:12px;background:var(--md-surface-container-low);font-size:12.5px;color:var(--md-on-surface-variant);">
                <div style="font-weight:600;color:var(--md-on-surface);margin-bottom:2px;">当前策略：按时间保留最后 {keep} 份 · 最近同步 {last_time}</div>
                <div>{last_msg}</div>
            </div>

            <div class="m3-grid-2">
                <button type="button" class="m3-btn-outlined" data-action="save-webdav-cfg">保存配置</button>
                <button type="button" class="m3-btn-outlined" data-action="test-webdav-cfg">测试连接</button>
            </div>
            <button type="button" class="m3-btn-filled lg" data-action="sync-webdav-full">
                {ico_sync}<span>{sync_lbl}</span>
            </button>
        </section>

        <div style="display:flex;justify-content:space-between;align-items:center;">
            <span class="m3-group-header">云端历史版本（保留最后 {keep} 份）</span>
            <div style="display:flex;gap:4px;">
                <button type="button" class="m3-btn-text" data-action="refresh-cloud-backups">刷新</button>
                <button type="button" class="m3-btn-text" data-action="create-cloud-backup">+生成快照</button>
            </div>
        </div>
        <div class="m3-settings-group">
            {backups_html}
        </div>
        "#,
        url = esc(&w.server_url),
        user = esc(&w.username),
        pwd_type = pwd_type,
        pass = esc(&w.password),
        pwd_ico = pwd_ico,
        dir = esc(&w.remote_dir),
        auto_chk = if w.auto_sync { "checked" } else { "" },
        k3 = if keep == 3 { "active" } else { "" },
        k5 = if keep == 5 { "active" } else { "" },
        k10 = if keep == 10 { "active" } else { "" },
        c3 = if keep == 3 { icon("check") } else { "" },
        c5 = if keep == 5 { icon("check") } else { "" },
        c10 = if keep == 10 { icon("check") } else { "" },
        last_time = esc(&last_time),
        last_msg = esc(last_msg),
        ico_sync = icon("sync"),
        sync_lbl = if app.busy_sync {
            "正在同步..."
        } else {
            "保存配置并立即双向同步"
        },
        keep = keep,
        backups_html = backups_html,
    )
}

fn render_settings_presets_page(app: &UiApp) -> String {
    let mut c_tags = String::new();
    for (idx, p) in app.settings.content_presets.iter().enumerate() {
        let p_badge = p
            .formatted_price_compact()
            .map(|pr| format!(r#" <span class="m3-chip-price">¥{}</span>"#, pr))
            .unwrap_or_default();
        c_tags.push_str(&format!(
            r#"<button type="button" class="m3-chip tonal" data-action="del-content-preset" data-idx="{idx}"><span>{p}</span>{pb}{ico_x}</button>"#,
            idx = idx,
            p = esc(&p.text),
            pb = p_badge,
            ico_x = icon("close")
        ));
    }

    let mut n_tags = String::new();
    for (idx, p) in app.settings.note_presets.iter().enumerate() {
        n_tags.push_str(&format!(
            r#"<button type="button" class="m3-chip tonal" data-action="del-note-preset" data-idx="{idx}"><span>{p}</span>{ico_x}</button>"#,
            idx = idx,
            p = esc(p),
            ico_x = icon("close")
        ));
    }

    format!(
        r#"
        <section class="m3-section-card">
            <h2 class="m3-section-title">常用维修内容与预设单价（点击可移除）</h2>
            <div style="display:flex;flex-wrap:wrap;gap:8px;">{c_tags}</div>
            <div style="display:flex;gap:8px;margin-top:4px;">
                <input id="new-content-preset" type="text" class="m3-input" style="height:42px;flex:1.5;" placeholder="维修内容" />
                <input id="new-content-price" type="text" inputmode="decimal" class="m3-input" style="height:42px;flex:0.8;" placeholder="单价(选填)" />
                <button type="button" class="m3-btn-filled" style="height:42px;flex-shrink:0;" data-action="add-content-preset">添加</button>
            </div>
        </section>

        <section class="m3-section-card">
            <h2 class="m3-section-title">常用备注词条（点击可移除）</h2>
            <div style="display:flex;flex-wrap:wrap;gap:8px;">{n_tags}</div>
            <div style="display:flex;gap:8px;margin-top:4px;">
                <input id="new-note-preset" type="text" class="m3-input" style="height:42px;" placeholder="备注词条" />
                <button type="button" class="m3-btn-filled" style="height:42px;flex-shrink:0;" data-action="add-note-preset">添加</button>
            </div>
        </section>

        <button type="button" class="m3-btn-outlined" data-action="reset-default-presets">恢复默认词条</button>
        "#,
        c_tags = c_tags,
        n_tags = n_tags,
    )
}

fn render_recycle_bin_page(app: &UiApp) -> String {
    let now_ms = js_sys::Date::now() as i64;
    let keep_days = app.settings.effective_trash_days();
    let trashed_recs = query_trashed_records(&app.vault.records);
    let trashed_custs = query_trashed_customers(&app.vault.customers);

    if trashed_recs.is_empty() && trashed_custs.is_empty() {
        return format!(
            r#"
            <div class="m3-empty">
                <div class="m3-empty-ico">{ico}</div>
                <h3>回收站为空</h3>
                <p>删除的记录与客户会在此暂存 {keep_days} 天，期间可随时恢复。</p>
            </div>
            "#,
            ico = icon("delete"),
            keep_days = keep_days
        );
    }

    let mut out = format!(
        r#"<div style="font-size:12.5px;color:var(--md-on-surface-variant);padding:0 4px;">
            回收站内条目保留 {keep_days} 天后自动永久清除
        </div>"#
    );

    if !trashed_recs.is_empty() {
        out.push_str(&format!(
            r#"<div class="m3-group-header">已删除的维修记录 ({})</div><div class="m3-list">"#,
            trashed_recs.len()
        ));
        for r in &trashed_recs {
            let rem = compute_trash_remaining_days(r.deleted_at, now_ms, keep_days);
            let del_time = r
                .deleted_at
                .map(format_short_md_hm_utc8)
                .unwrap_or_else(|| "—".to_string());
            out.push_str(&format!(
                r#"
                <article class="m3-card">
                    <div class="m3-rec-head">
                        <div class="m3-rec-title-wrap">
                            <span class="m3-rec-cust">{cust}</span>
                            <span class="m3-badge room">{rdate}</span>
                        </div>
                        <span class="m3-rec-price">¥{price}</span>
                    </div>
                    <div class="m3-rec-body">{content}</div>
                    <div class="m3-rec-timestamps">
                        <span>删除于 {del_time} · 剩余 {rem} 天</span>
                        <div class="m3-card-inline-acts">
                            <button type="button" class="m3-mini-act tonal" data-action="restore-record" data-id="{id}">恢复</button>
                            <button type="button" class="m3-mini-act" style="color:var(--md-error);" data-action="ask-perm-del-record" data-id="{id}">彻底删除</button>
                        </div>
                    </div>
                </article>
                "#,
                cust = esc(&r.customer_display_name()),
                rdate = esc(&r.repair_date),
                price = r.formatted_price(),
                content = esc(&r.repair_content),
                del_time = esc(&del_time),
                rem = rem,
                id = esc(&r.id),
            ));
        }
        out.push_str("</div>");
    }

    if !trashed_custs.is_empty() {
        out.push_str(&format!(
            r#"<div class="m3-group-header">已删除的客户档案 ({})</div><div class="m3-list">"#,
            trashed_custs.len()
        ));
        for c in &trashed_custs {
            let rem = compute_trash_remaining_days(c.deleted_at, now_ms, keep_days);
            let del_time = c
                .deleted_at
                .map(format_short_md_hm_utc8)
                .unwrap_or_else(|| "—".to_string());
            out.push_str(&format!(
                r#"
                <article class="m3-card">
                    <div class="m3-rec-head">
                        <span class="m3-rec-cust">{title}</span>
                        <span class="m3-badge room">{phone}</span>
                    </div>
                    <div class="m3-rec-timestamps">
                        <span>删除于 {del_time} · 剩余 {rem} 天</span>
                        <div class="m3-card-inline-acts">
                            <button type="button" class="m3-mini-act tonal" data-action="restore-customer" data-cid="{cid}">恢复</button>
                            <button type="button" class="m3-mini-act" style="color:var(--md-error);" data-action="ask-perm-del-customer" data-cid="{cid}">彻底删除</button>
                        </div>
                    </div>
                </article>
                "#,
                title = esc(&c.display_title()),
                phone = esc(if c.phone.trim().is_empty() { "无电话" } else { c.phone.trim() }),
                del_time = esc(&del_time),
                rem = rem,
                cid = esc(&c.id),
            ));
        }
        out.push_str("</div>");
    }

    out
}

fn render_settings_data_page(app: &UiApp) -> String {
    let purged_cnt = app
        .vault
        .records
        .iter()
        .filter(|r| r.is_deleted() && r.purged)
        .count()
        + app
            .vault
            .customers
            .iter()
            .filter(|c| c.is_deleted() && c.purged)
            .count();

    format!(
        r#"
        <div class="m3-group-header">导出与本地备份</div>
        <div class="m3-settings-group">
            <button type="button" class="m3-list-item interactive" data-action="export-all-csv">
                <div class="m3-item-ico">{ico_dl}</div>
                <div class="m3-item-main">
                    <div class="m3-item-title">导出全部记录为 CSV</div>
                    <div class="m3-item-sub">含时间戳 · 存至 Download/FixLog</div>
                </div>
                {ico_next}
            </button>
            <button type="button" class="m3-list-item interactive" data-action="export-vault-json">
                <div class="m3-item-ico">{ico_storage}</div>
                <div class="m3-item-main">
                    <div class="m3-item-title">导出完整 JSON 备份</div>
                    <div class="m3-item-sub">保存全部客户与记录到本地</div>
                </div>
                {ico_next}
            </button>
            <button type="button" class="m3-list-item interactive" data-action="trigger-import-json">
                <div class="m3-item-ico">{ico_up}</div>
                <div class="m3-item-main">
                    <div class="m3-item-title">从本地 JSON 导入合并</div>
                    <div class="m3-item-sub">选择备份文件无损合并恢复</div>
                </div>
                {ico_next}
            </button>
        </div>

        <div class="m3-group-header">数据维护</div>
        <div class="m3-settings-group">
            <button type="button" class="m3-list-item interactive" data-action="ask-seed-demo">
                <div class="m3-item-main">
                    <div class="m3-item-title">导入示例数据</div>
                    <div class="m3-item-sub">添加 4 位示例客户与 5 条记录</div>
                </div>
                {ico_next}
            </button>
            <button type="button" class="m3-list-item interactive" data-action="purge-tombstones">
                <div class="m3-item-main">
                    <div class="m3-item-title">清理已清除同步缓存</div>
                    <div class="m3-item-sub">可清理 {purged_cnt} 条历史墓碑</div>
                </div>
                {ico_next}
            </button>
            <button type="button" class="m3-list-item interactive" data-action="ask-clear-all">
                <div class="m3-item-main">
                    <div class="m3-item-title" style="color:var(--md-error);">清空本地全部数据</div>
                    <div class="m3-item-sub">移除本机所有客户和维修单</div>
                </div>
                {ico_next}
            </button>
        </div>
        "#,
        ico_dl = icon("download"),
        ico_storage = icon("storage"),
        ico_up = icon("upload"),
        ico_next = icon("chevron_right"),
        purged_cnt = purged_cnt,
    )
}

// ======================= M3 模态确认对话框 =======================

fn render_confirm_dialog(app: &UiApp) -> String {
    let Some(ref dlg) = app.confirm_dialog else {
        return String::new();
    };

    let (title, desc, confirm_act, data_attr, btn_cls, btn_txt) = match dlg {
        ConfirmDialog::DiscardEditor => (
            "放弃当前修改？",
            "当前表单有未保存的填写内容，返回后将不会保留。",
            "confirm-discard-editor",
            String::new(),
            "m3-btn-filled danger sm",
            "放弃修改",
        ),
        ConfirmDialog::DeleteRecord(id) => (
            if app.settings.trash_enabled {
                "移入回收站？"
            } else {
                "彻底删除维修记录？"
            },
            if app.settings.trash_enabled {
                "删除后可在回收站内恢复。"
            } else {
                "回收站已关闭，删除后将无法恢复。"
            },
            "confirm-delete-record",
            format!(r#"data-id="{}""#, esc(id)),
            "m3-btn-filled danger sm",
            "删除",
        ),
        ConfirmDialog::DeleteCustomer(cid) => (
            if app.settings.trash_enabled {
                "移入回收站？"
            } else {
                "彻底删除客户？"
            },
            "删除客户档案将同时删除其名下所有维修记录。",
            "confirm-delete-customer",
            format!(r#"data-cid="{}""#, esc(cid)),
            "m3-btn-filled danger sm",
            "删除",
        ),
        ConfirmDialog::PermanentDeleteRecord(id) => (
            "彻底删除该记录？",
            "彻底删除后无法再从回收站恢复。",
            "confirm-perm-del-record",
            format!(r#"data-id="{}""#, esc(id)),
            "m3-btn-filled danger sm",
            "彻底删除",
        ),
        ConfirmDialog::PermanentDeleteCustomer(cid) => (
            "彻底删除该客户？",
            "彻底删除后无法再从回收站恢复。",
            "confirm-perm-del-customer",
            format!(r#"data-cid="{}""#, esc(cid)),
            "m3-btn-filled danger sm",
            "彻底删除",
        ),
        ConfirmDialog::EmptyTrash => (
            "清空回收站？",
            "回收站内所有记录和客户都将被永久清除，无法恢复。",
            "confirm-empty-trash",
            String::new(),
            "m3-btn-filled danger sm",
            "清空",
        ),
        ConfirmDialog::SettleCustomer(cid) => (
            "一键结清账单？",
            "将该客户名下所有「待结账」记录统一标记为「已结清」。",
            "confirm-settle-customer",
            format!(r#"data-cid="{}""#, esc(cid)),
            "m3-btn-filled sm",
            "确认结清",
        ),
        ConfirmDialog::RestoreCloudBackup(fname) => (
            "恢复此历史备份？",
            "将使用所选时间点的云端备份覆盖当前数据。",
            "confirm-restore-backup",
            format!(r#"data-file="{}""#, esc(fname)),
            "m3-btn-filled sm",
            "确认恢复",
        ),
        ConfirmDialog::SeedDemo => (
            "导入示例数据？",
            "将向当前数据库添加 4 位示例客户与 5 条维修记录。",
            "confirm-seed-demo",
            String::new(),
            "m3-btn-filled sm",
            "导入",
        ),
        ConfirmDialog::ClearAllData => (
            "确认清空全部本地数据？",
            "此操作将清除本机所有维修记录与客户档案，建议先备份。",
            "confirm-clear-all",
            String::new(),
            "m3-btn-filled danger sm",
            "确认清空",
        ),
    };

    let require_input = app.settings.confirm_delete_required
        && matches!(
            dlg,
            ConfirmDialog::DeleteRecord(_)
                | ConfirmDialog::DeleteCustomer(_)
                | ConfirmDialog::PermanentDeleteRecord(_)
                | ConfirmDialog::PermanentDeleteCustomer(_)
                | ConfirmDialog::EmptyTrash
                | ConfirmDialog::ClearAllData
        );

    let input_html = if require_input {
        r#"<input id="confirm-delete-input" type="text" class="m3-input" autocomplete="off" style="margin:8px 0 4px;" placeholder="输入「确认删除」" />"#.to_string()
    } else {
        String::new()
    };
    let confirm_btn_id = if require_input {
        r#"id="confirm-delete-btn""#
    } else {
        ""
    };
    let confirm_disabled = if require_input { "disabled" } else { "" };

    format!(
        r#"
        <div class="m3-scrim" data-action="close-confirm">
            <div class="m3-alert-dialog" data-action="noop">
                <h3 class="m3-alert-title">{title}</h3>
                <p class="m3-alert-desc">{desc}</p>
                {input_html}
                <div class="m3-alert-actions">
                    <button type="button" class="m3-btn-text" data-action="close-confirm">取消</button>
                    <button type="button" class="{btn_cls}" data-action="{confirm_act}" {data_attr} {confirm_btn_id} {confirm_disabled}>{btn_txt}</button>
                </div>
            </div>
        </div>
        "#,
        title = title,
        desc = desc,
        input_html = input_html,
        btn_cls = btn_cls,
        confirm_act = confirm_act,
        data_attr = data_attr,
        confirm_btn_id = confirm_btn_id,
        confirm_disabled = confirm_disabled,
        btn_txt = btn_txt,
    )
}
