pub mod bridge;

use std::cell::RefCell;
use std::rc::Rc;

use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::spawn_local;
use web_sys::{Document, Element, Event, HtmlElement, HtmlInputElement, HtmlTextAreaElement};

use repair_core::models::{
    CustomerType, PaymentStatus, RecordFilter, RepairRecord, SyncVault,
    UpsertCustomerInput, UpsertRecordInput, WebDavConfig,
};
use repair_core::query::{
    compute_stats, customer_recent_rooms, query_customers, query_records,
};

use crate::bridge::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActiveTab {
    Records,
    Editor,
    Customers,
    Settings,
}

#[derive(Debug, Clone)]
pub struct RecordFormState {
    pub editing_id: Option<String>,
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
}

impl Default for RecordFormState {
    fn default() -> Self {
        Self {
            editing_id: None,
            customer_id: None,
            customer_type: CustomerType::Company,
            company_name: String::new(),
            customer_name: String::new(),
            customer_phone: String::new(),
            room_number: String::new(),
            repair_date: today_ymd(),
            repair_content: String::new(),
            unit_price_text: String::new(),
            payment_status: PaymentStatus::Paid,
            notes: String::new(),
            picker_query: String::new(),
            picker_open: false,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct CustomerModalState {
    pub open: bool,
    pub editing_id: Option<String>,
    pub customer_type: CustomerType,
    pub company_name: String,
    pub name: String,
    pub phone: String,
    pub default_room: String,
    pub address: String,
    pub notes: String,
}

pub struct UiApp {
    pub tab: ActiveTab,
    pub vault: SyncVault,
    pub webdav: WebDavConfig,
    pub filter: RecordFilter,
    pub show_advanced_filter: bool,
    pub form: RecordFormState,
    pub cust_search: String,
    pub cust_type_filter: Option<CustomerType>,
    pub cust_modal: CustomerModalState,
    pub busy_sync: bool,
    pub show_password: bool,
    pub pending_delete_record: Option<String>,
    pub pending_delete_customer: Option<String>,
}

impl Default for UiApp {
    fn default() -> Self {
        Self {
            tab: ActiveTab::Records,
            vault: SyncVault::default(),
            webdav: WebDavConfig {
                remote_dir: "/RepairTracker/".to_string(),
                auto_sync: true,
                ..Default::default()
            },
            filter: RecordFilter::default(),
            show_advanced_filter: false,
            form: RecordFormState::default(),
            cust_search: String::new(),
            cust_type_filter: None,
            cust_modal: CustomerModalState::default(),
            busy_sync: false,
            show_password: false,
            pending_delete_record: None,
            pending_delete_customer: None,
        }
    }
}

fn doc() -> Document {
    web_sys::window().unwrap().document().unwrap()
}

fn today_ymd() -> String {
    let d = js_sys::Date::new_0();
    format!(
        "{:04}-{:02}-{:02}",
        d.get_full_year(),
        d.get_month() + 1,
        d.get_date()
    )
}

fn offset_days_ymd(days: i32) -> String {
    let ms = js_sys::Date::now() + (days as f64) * 86_400_000.0;
    let d = js_sys::Date::new(&JsValue::from_f64(ms));
    format!(
        "{:04}-{:02}-{:02}",
        d.get_full_year(),
        d.get_month() + 1,
        d.get_date()
    )
}

fn current_year_month() -> String {
    let d = js_sys::Date::new_0();
    format!("{:04}-{:02}", d.get_full_year(), d.get_month() + 1)
}

fn month_start_ymd() -> String {
    format!("{}-01", current_year_month())
}

fn format_cents_yuan(cents: i64) -> String {
    let sign = if cents < 0 { "-" } else { "" };
    let abs = cents.abs();
    format!("{}{}.{:02}", sign, abs / 100, abs % 100)
}

fn format_timestamp_ms(ts_opt: Option<i64>) -> String {
    let Some(ts) = ts_opt.filter(|&t| t > 0) else {
        return "尚未同步".to_string();
    };
    let d = js_sys::Date::new(&JsValue::from_f64(ts as f64));
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        d.get_full_year(),
        d.get_month() + 1,
        d.get_date(),
        d.get_hours(),
        d.get_minutes(),
        d.get_seconds()
    )
}

fn esc(s: &str) -> String {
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

fn input_val(id: &str) -> String {
    doc()
        .get_element_by_id(id)
        .and_then(|el| {
            el.clone()
                .dyn_into::<HtmlInputElement>()
                .map(|i| i.value())
                .or_else(|_| el.dyn_into::<HtmlTextAreaElement>().map(|t| t.value()))
                .ok()
        })
        .unwrap_or_default()
}

fn input_checked(id: &str) -> bool {
    doc()
        .get_element_by_id(id)
        .and_then(|el| el.dyn_into::<HtmlInputElement>().ok())
        .map(|i| i.checked())
        .unwrap_or(false)
}

fn show_toast(msg: &str, is_error: bool) {
    let d = doc();
    let Some(box_el) = d.get_element_by_id("toast-host") else {
        return;
    };
    let cls = if is_error {
        "toast-pill toast-error show"
    } else {
        "toast-pill toast-ok show"
    };
    box_el.set_inner_html(&format!(
        r#"<div class="{}">{}</div>"#,
        cls,
        esc(msg)
    ));
    let win = web_sys::window().unwrap();
    let cb = Closure::once_into_js(move || {
        if let Some(el) = web_sys::window()
            .and_then(|w| w.document())
            .and_then(|d| d.get_element_by_id("toast-host"))
        {
            el.set_inner_html("");
        }
    });
    let _ = win.set_timeout_with_callback_and_timeout_and_arguments_0(
        cb.unchecked_ref(),
        3200,
    );
}

fn trigger_csv_download(filename: &str, content: &str) {
    let parts = js_sys::Array::new();
    parts.push(&JsValue::from_str(content));
    let bag = web_sys::BlobPropertyBag::new();
    bag.set_type("text/csv;charset=utf-8;");
    if let Ok(blob) = web_sys::Blob::new_with_str_sequence_and_options(&parts, &bag) {
        if let Ok(url) = web_sys::Url::create_object_url_with_blob(&blob) {
            let d = doc();
            if let Ok(a) = d.create_element("a") {
                let _ = a.set_attribute("href", &url);
                let _ = a.set_attribute("download", filename);
                if let Some(html_a) = a.dyn_ref::<HtmlElement>() {
                    html_a.click();
                }
            }
            let _ = web_sys::Url::revoke_object_url(&url);
        }
    }
}

// ======================= 视图渲染函数 =======================

fn render_full(state: &Rc<RefCell<UiApp>>) {
    let app = state.borrow();
    let d = doc();
    let Some(root) = d.get_element_by_id("app-root") else {
        return;
    };

    let sync_btn_label = if app.busy_sync {
        "同步中..."
    } else {
        "云同步"
    };
    let sync_spin = if app.busy_sync { "spin" } else { "" };

    let main_body = match app.tab {
        ActiveTab::Records => render_records_tab(&app),
        ActiveTab::Editor => render_editor_tab(&app),
        ActiveTab::Customers => render_customers_tab(&app),
        ActiveTab::Settings => render_settings_tab(&app),
    };

    let modal_html = if app.cust_modal.open {
        render_customer_modal(&app.cust_modal)
    } else {
        String::new()
    };

    let html = format!(
        r#"
        <header class="mobile-header">
            <div class="header-top">
                <div class="brand-wrap">
                    <div class="brand-logo">🔧</div>
                    <div>
                        <h1 class="brand-title">修记 · 维修管家</h1>
                        <p class="brand-sub">Rust 驱动 · 企业与家电维保随手记</p>
                    </div>
                </div>
                <button class="btn-sync-pill" data-action="quick-sync" title="立即与 WebDAV 同步">
                    <span class="sync-icon {sync_spin}">🔄</span>
                    <span>{sync_btn_label}</span>
                </button>
            </div>
        </header>

        <main class="mobile-main">
            {main_body}
        </main>

        <nav class="bottom-nav">
            <button class="nav-item {nav_rec}" data-action="switch-tab" data-tab="records">
                <span class="nav-ico">📋</span>
                <span class="nav-txt">维修记录</span>
            </button>
            <button class="nav-item nav-primary {nav_add}" data-action="switch-tab" data-tab="editor">
                <span class="nav-fab">＋</span>
                <span class="nav-txt">{editor_label}</span>
            </button>
            <button class="nav-item {nav_cust}" data-action="switch-tab" data-tab="customers">
                <span class="nav-ico">👥</span>
                <span class="nav-txt">客户档案</span>
            </button>
            <button class="nav-item {nav_set}" data-action="switch-tab" data-tab="settings">
                <span class="nav-ico">☁️</span>
                <span class="nav-txt">WebDAV同步</span>
            </button>
        </nav>

        {modal_html}
        "#,
        sync_spin = sync_spin,
        sync_btn_label = sync_btn_label,
        main_body = main_body,
        nav_rec = if app.tab == ActiveTab::Records { "active" } else { "" },
        nav_add = if app.tab == ActiveTab::Editor { "active" } else { "" },
        nav_cust = if app.tab == ActiveTab::Customers { "active" } else { "" },
        nav_set = if app.tab == ActiveTab::Settings { "active" } else { "" },
        editor_label = if app.form.editing_id.is_some() { "编辑维修" } else { "记一笔" },
        modal_html = modal_html,
    );

    root.set_inner_html(&html);
}

fn has_active_filter(f: &RecordFilter) -> bool {
    f.customer_id.as_deref().is_some_and(|s| !s.is_empty())
        || f.phone.as_deref().is_some_and(|s| !s.trim().is_empty())
        || f.customer_name.as_deref().is_some_and(|s| !s.trim().is_empty())
        || f.company_name.as_deref().is_some_and(|s| !s.trim().is_empty())
        || f.repair_date.as_deref().is_some_and(|s| !s.trim().is_empty())
        || f.date_from.as_deref().is_some_and(|s| !s.trim().is_empty())
        || f.date_to.as_deref().is_some_and(|s| !s.trim().is_empty())
        || f.keyword.as_deref().is_some_and(|s| !s.trim().is_empty())
        || f.customer_type.is_some()
        || f.payment_status.is_some()
}

fn render_records_summary_html(app: &UiApp, filtered: &[RepairRecord]) -> String {
    let ym = current_year_month();
    let stats = compute_stats(filtered, &ym);
    let filter_tag = if has_active_filter(&app.filter) {
        r#"<span class="badge-filter-active">当前筛选汇总</span>"#
    } else {
        r#"<span class="badge-filter-all">全部记录汇总</span>"#
    };

    format!(
        r#"
        <div class="stats-banner">
            <div class="stats-head">
                {filter_tag}
                <button class="link-export" data-action="export-csv">📥 导出对账单 CSV</button>
            </div>
            <div class="stats-grid">
                <div class="stat-box">
                    <span class="stat-val">{total_records}</span>
                    <span class="stat-lbl">维修单数</span>
                </div>
                <div class="stat-box stat-highlight">
                    <span class="stat-val">¥{total_yuan}</span>
                    <span class="stat-lbl">合计金额</span>
                </div>
                <div class="stat-box">
                    <span class="stat-val warn">¥{unpaid_yuan}</span>
                    <span class="stat-lbl">待结账款</span>
                </div>
            </div>
        </div>
        "#,
        filter_tag = filter_tag,
        total_records = stats.total_records,
        total_yuan = format_cents_yuan(stats.total_amount_cents),
        unpaid_yuan = format_cents_yuan(stats.unpaid_amount_cents),
    )
}

fn render_records_list_html(app: &UiApp, filtered: &[RepairRecord]) -> String {
    if filtered.is_empty() {
        let total_any = app.vault.records.iter().filter(|r| !r.is_deleted()).count();
        if total_any == 0 {
            return r#"
                <div class="empty-card">
                    <div class="empty-icon">🛠️</div>
                    <h3>还没有维修记录</h3>
                    <p>点击底部「＋ 记一笔」手填公司或个人家电维修单，或先导入示例数据体验完整查找与对账功能。</p>
                    <div class="empty-actions">
                        <button class="btn-primary" data-action="switch-tab" data-tab="editor">＋ 立即记第一笔</button>
                        <button class="btn-secondary" data-action="seed-demo">✨ 导入示例数据体验</button>
                    </div>
                </div>
            "#
            .to_string();
        } else {
            return r#"
                <div class="empty-card">
                    <div class="empty-icon">🔍</div>
                    <h3>未找到匹配的维修记录</h3>
                    <p>请尝试调整手机号、姓名、公司名称或维修日期筛选条件。</p>
                    <button class="btn-secondary" data-action="reset-filter">清空所有筛选条件</button>
                </div>
            "#
            .to_string();
        }
    }

    let mut cards = String::new();
    for rec in filtered {
        let type_badge = match rec.customer_type {
            CustomerType::Company => {
                let title = if rec.company_name.trim().is_empty() {
                    "公司客户"
                } else {
                    rec.company_name.trim()
                };
                format!(r#"<span class="tag tag-company">🏢 {}</span>"#, esc(title))
            }
            CustomerType::Personal => {
                let extra = if !rec.company_name.trim().is_empty() {
                    format!(" · {}", esc(rec.company_name.trim()))
                } else {
                    String::new()
                };
                format!(r#"<span class="tag tag-personal">🏠 个人客户{}</span>"#, extra)
            }
        };

        let room_badge = if !rec.room_number.trim().is_empty() {
            format!(r#"<span class="tag tag-room">🚪 {}</span>"#, esc(rec.room_number.trim()))
        } else {
            String::new()
        };

        let pay_cls = match rec.payment_status {
            PaymentStatus::Paid => "pay-badge paid",
            PaymentStatus::Unpaid => "pay-badge unpaid",
        };

        let contact_line = {
            let mut parts = Vec::new();
            if !rec.customer_name.trim().is_empty() {
                parts.push(format!("👤 {}", esc(rec.customer_name.trim())));
            }
            if !rec.customer_phone.trim().is_empty() {
                let p = esc(rec.customer_phone.trim());
                parts.push(format!(r#"<a class="phone-link" href="tel:{p}">📞 {p}</a>"#));
            }
            parts.join(" &nbsp;·&nbsp; ")
        };

        let notes_block = if !rec.notes.trim().is_empty() {
            format!(r#"<div class="rec-notes">📝 备注：{}</div>"#, esc(rec.notes.trim()))
        } else {
            String::new()
        };

        let del_btn = if app.pending_delete_record.as_deref() == Some(rec.id.as_str()) {
            format!(
                r#"<button class="act-btn act-danger-confirm" data-action="confirm-delete-record" data-id="{}">确认删除?</button>"#,
                esc(&rec.id)
            )
        } else {
            format!(
                r#"<button class="act-btn act-danger" data-action="ask-delete-record" data-id="{}">删除</button>"#,
                esc(&rec.id)
            )
        };

        let filter_cust_btn = if !rec.customer_id.is_empty() {
            format!(
                r#"<button class="act-btn" data-action="filter-by-customer" data-cid="{}">TA的全部记录</button>"#,
                esc(&rec.customer_id)
            )
        } else {
            String::new()
        };

        cards.push_str(&format!(
            r#"
            <article class="record-card">
                <div class="rec-top">
                    <div class="rec-tags">
                        {type_badge}
                        {room_badge}
                    </div>
                    <div class="rec-price-wrap">
                        <span class="rec-price">¥{price}</span>
                        <button class="{pay_cls}" data-action="toggle-payment" data-id="{id}" title="点击切换结算状态">
                            {pay_label}
                        </button>
                    </div>
                </div>

                <div class="rec-content">{content}</div>

                <div class="rec-meta">
                    <span class="rec-date">📅 {date}</span>
                    <span class="rec-contact">{contact_line}</span>
                </div>

                {notes_block}

                <div class="rec-actions">
                    <button class="act-btn act-primary" data-action="repeat-customer-record" data-id="{id}">＋ 再记一单</button>
                    {filter_cust_btn}
                    <button class="act-btn" data-action="edit-record" data-id="{id}">编辑</button>
                    {del_btn}
                </div>
            </article>
            "#,
            id = esc(&rec.id),
            type_badge = type_badge,
            room_badge = room_badge,
            price = rec.formatted_price(),
            pay_cls = pay_cls,
            pay_label = rec.payment_status.label(),
            content = esc(&rec.repair_content),
            date = esc(&rec.repair_date),
            contact_line = contact_line,
            notes_block = notes_block,
            filter_cust_btn = filter_cust_btn,
            del_btn = del_btn,
        ));
    }

    cards
}

/// 局部刷新记录列表与汇总，绝不重建搜索框 DOM，确保安卓中文拼音输入法连续候选不中断
fn refresh_records_results_dom(app: &UiApp) {
    let filtered = query_records(&app.vault.records, &app.filter);
    let d = doc();
    if let Some(sum_el) = d.get_element_by_id("records-summary-host") {
        sum_el.set_inner_html(&render_records_summary_html(app, &filtered));
    }
    if let Some(list_el) = d.get_element_by_id("records-list-host") {
        list_el.set_inner_html(&render_records_list_html(app, &filtered));
    }
}

fn render_records_tab(app: &UiApp) -> String {
    let filtered = query_records(&app.vault.records, &app.filter);
    let summary_html = render_records_summary_html(app, &filtered);
    let list_html = render_records_list_html(app, &filtered);

    let selected_cust_banner = if let Some(cid) = app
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
            r#"<div class="active-cust-chip">
                <span>👤 正在查看客户：<strong>{}</strong></span>
                <button data-action="clear-customer-filter">✕ 取消限定</button>
            </div>"#,
            esc(&cname)
        )
    } else {
        String::new()
    };

    let adv_open_cls = if app.show_advanced_filter { "open" } else { "" };
    let adv_btn_cls = if app.show_advanced_filter || has_active_filter(&app.filter) {
        "btn-filter-toggle active"
    } else {
        "btn-filter-toggle"
    };

    let customers_options = {
        let mut opts = String::from(r#"<option value="">-- 选择已创建的客户快速筛选 --</option>"#);
        for c in query_customers(&app.vault.customers, None, None) {
            let sel = if app.filter.customer_id.as_deref() == Some(c.id.as_str()) {
                "selected"
            } else {
                ""
            };
            let phone_suffix = if c.phone.trim().is_empty() {
                String::new()
            } else {
                format!(" ({})", esc(c.phone.trim()))
            };
            opts.push_str(&format!(
                r#"<option value="{}" {}>{}{}</option>"#,
                esc(&c.id),
                sel,
                esc(&c.display_title()),
                phone_suffix
            ));
        }
        opts
    };

    format!(
        r#"
        <section class="search-card">
            <div class="search-row">
                <div class="search-input-wrap">
                    <span class="search-ico">🔍</span>
                    <input id="flt-keyword" type="search" class="search-input"
                        placeholder="搜手机号 / 姓名 / 公司名 / 房间号 / 维修内容..."
                        value="{kw}" />
                </div>
                <button class="{adv_btn_cls}" data-action="toggle-adv-filter">
                    精准查找
                </button>
            </div>

            <div class="quick-filter-pills">
                <button class="q-pill {t_all}" data-action="set-type-filter" data-val="">全部</button>
                <button class="q-pill {t_comp}" data-action="set-type-filter" data-val="company">🏢 公司</button>
                <button class="q-pill {t_pers}" data-action="set-type-filter" data-val="personal">🏠 个人</button>
                <span class="pill-sep"></span>
                <button class="q-pill {d_today}" data-action="quick-date-filter" data-range="today">今天</button>
                <button class="q-pill {d_month}" data-action="quick-date-filter" data-range="month">本月</button>
                <button class="q-pill {p_unpaid}" data-action="toggle-unpaid-filter">待结账</button>
                {reset_pill}
            </div>

            {selected_cust_banner}

            <div class="adv-filter-panel {adv_open_cls}">
                <div class="field-group">
                    <label>按已创建客户直接筛选</label>
                    <select id="flt-customer-select" class="form-input">
                        {customers_options}
                    </select>
                </div>
                <div class="filter-grid-2">
                    <div class="field-group">
                        <label>📞 客户手机号</label>
                        <input id="flt-phone" type="tel" inputmode="tel" class="form-input"
                            placeholder="如 138 或后四位" value="{phone}" />
                    </div>
                    <div class="field-group">
                        <label>👤 客户姓名</label>
                        <input id="flt-name" type="text" class="form-input"
                            placeholder="输入姓名查找" value="{cname}" />
                    </div>
                    <div class="field-group">
                        <label>🏢 公司名称</label>
                        <input id="flt-company" type="text" class="form-input"
                            placeholder="输入公司名查找" value="{comp}" />
                    </div>
                    <div class="field-group">
                        <label>📅 指定维修日期</label>
                        <input id="flt-date" type="date" class="form-input" value="{rdate}" />
                    </div>
                </div>
                <div class="filter-grid-2">
                    <div class="field-group">
                        <label>起始日期（区间对账）</label>
                        <input id="flt-date-from" type="date" class="form-input" value="{dfrom}" />
                    </div>
                    <div class="field-group">
                        <label>结束日期</label>
                        <input id="flt-date-to" type="date" class="form-input" value="{dto}" />
                    </div>
                </div>
                <div class="adv-actions">
                    <button class="btn-text-reset" data-action="reset-filter">↺ 重置全部筛选条件</button>
                </div>
            </div>
        </section>

        <div id="records-summary-host">
            {summary_html}
        </div>

        <div id="records-list-host" class="records-list">
            {list_html}
        </div>
        "#,
        kw = esc(app.filter.keyword.as_deref().unwrap_or("")),
        adv_btn_cls = adv_btn_cls,
        t_all = if app.filter.customer_type.is_none() { "active" } else { "" },
        t_comp = if app.filter.customer_type == Some(CustomerType::Company) { "active" } else { "" },
        t_pers = if app.filter.customer_type == Some(CustomerType::Personal) { "active" } else { "" },
        d_today = if app.filter.repair_date.as_deref() == Some(today_ymd().as_str()) { "active" } else { "" },
        d_month = if app.filter.date_from.as_deref() == Some(month_start_ymd().as_str()) { "active" } else { "" },
        p_unpaid = if app.filter.payment_status == Some(PaymentStatus::Unpaid) { "active" } else { "" },
        reset_pill = if has_active_filter(&app.filter) {
            r#"<button class="q-pill reset" data-action="reset-filter">✕ 清空</button>"#
        } else {
            ""
        },
        selected_cust_banner = selected_cust_banner,
        adv_open_cls = adv_open_cls,
        customers_options = customers_options,
        phone = esc(app.filter.phone.as_deref().unwrap_or("")),
        cname = esc(app.filter.customer_name.as_deref().unwrap_or("")),
        comp = esc(app.filter.company_name.as_deref().unwrap_or("")),
        rdate = esc(app.filter.repair_date.as_deref().unwrap_or("")),
        dfrom = esc(app.filter.date_from.as_deref().unwrap_or("")),
        dto = esc(app.filter.date_to.as_deref().unwrap_or("")),
        summary_html = summary_html,
        list_html = list_html,
    )
}

fn render_customer_picker_dropdown_html(app: &UiApp) -> String {
    let list = query_customers(
        &app.vault.customers,
        Some(&app.form.picker_query),
        None,
    );
    if list.is_empty() {
        return r#"<div class="picker-empty">未找到匹配客户，直接在下方填写即可自动建档保存</div>"#.to_string();
    }
    let mut out = String::new();
    for c in list.into_iter().take(12) {
        let icon = match c.customer_type {
            CustomerType::Company => "🏢",
            CustomerType::Personal => "🏠",
        };
        let sub = {
            let mut v = Vec::new();
            if !c.phone.trim().is_empty() {
                v.push(esc(c.phone.trim()));
            }
            if !c.default_room.trim().is_empty() {
                v.push(format!("常用房间: {}", esc(c.default_room.trim())));
            }
            v.join(" · ")
        };
        out.push_str(&format!(
            r#"
            <button type="button" class="picker-item" data-action="pick-customer" data-cid="{id}">
                <div class="picker-main">{icon} {title}</div>
                <div class="picker-sub">{sub}</div>
            </button>
            "#,
            id = esc(&c.id),
            icon = icon,
            title = esc(&c.display_title()),
            sub = sub
        ));
    }
    out
}

fn render_editor_tab(app: &UiApp) -> String {
    let f = &app.form;
    let header_title = if f.editing_id.is_some() {
        "✏️ 修改维修记录"
    } else {
        "📝 新增维修记录"
    };

    let linked_cust_badge = if let Some(ref cid) = f.customer_id {
        let cname = app
            .vault
            .customers
            .iter()
            .find(|c| &c.id == cid)
            .map(|c| c.display_title())
            .unwrap_or_else(|| "已关联客户".to_string());
        format!(
            r#"<div class="linked-cust-bar">
                <span>✅ 已关联老客户：<strong>{}</strong></span>
                <button type="button" data-action="unlink-form-customer">改为新建客户</button>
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
        let mut s = String::from(r#"<div class="chip-row"><span class="chip-hint">历史房间：</span>"#);
        for rm in recent_rooms {
            s.push_str(&format!(
                r#"<button type="button" class="quick-chip" data-action="fill-room" data-val="{v}">{v}</button>"#,
                v = esc(&rm)
            ));
        }
        s.push_str("</div>");
        s
    } else {
        String::new()
    };

    let picker_panel = if app.vault.customers.iter().any(|c| !c.is_deleted()) {
        let drop_html = if f.picker_open {
            format!(
                r#"<div id="picker-results-host" class="picker-dropdown">{}</div>"#,
                render_customer_picker_dropdown_html(app)
            )
        } else {
            String::new()
        };
        format!(
            r#"
            <div class="picker-box">
                <div class="picker-search-bar">
                    <span>⚡</span>
                    <input id="form-cust-picker-input" type="search" class="picker-input"
                        placeholder="点此按 手机号 / 姓名 / 公司名称 选老客户..."
                        value="{pq}" />
                    <button type="button" class="btn-picker-toggle" data-action="toggle-picker">
                        {btn_lbl}
                    </button>
                </div>
                {drop_html}
            </div>
            "#,
            pq = esc(&f.picker_query),
            btn_lbl = if f.picker_open { "收起" } else { "选客户" },
            drop_html = drop_html
        )
    } else {
        String::new()
    };

    let content_presets = [
        "空调不制冷检修",
        "空调加氟+清洗",
        "洗衣机维修",
        "冰箱维修",
        "热水器维修",
        "电脑/网络故障",
        "打印机维修",
        "水电照明维修",
        "门锁五金更换",
    ];
    let mut content_chips = String::new();
    for item in content_presets {
        content_chips.push_str(&format!(
            r#"<button type="button" class="quick-chip" data-action="append-content" data-val="{v}">+{v}</button>"#,
            v = item
        ));
    }

    let note_presets = ["已结清", "月底统一结账", "质保3个月", "质保半年", "含配件费"];
    let mut note_chips = String::new();
    for item in note_presets {
        note_chips.push_str(&format!(
            r#"<button type="button" class="quick-chip" data-action="append-note" data-val="{v}">+{v}</button>"#,
            v = item
        ));
    }

    let cancel_edit_btn = if f.editing_id.is_some() {
        r#"<button type="button" class="btn-secondary full-w" data-action="cancel-edit-record">取消修改，切换为新记一单</button>"#
    } else {
        ""
    };

    format!(
        r#"
        <section class="form-card">
            <div class="form-card-header">
                <h2>{header_title}</h2>
                <span class="form-tip">支持选老客户或直接手填自动建档</span>
            </div>

            {picker_panel}
            {linked_cust_badge}

            <div class="seg-control">
                <button type="button" class="seg-btn {c_comp}" data-action="set-form-ctype" data-val="company">
                    🏢 公司 / 单位维修
                </button>
                <button type="button" class="seg-btn {c_pers}" data-action="set-form-ctype" data-val="personal">
                    🏠 个人 / 家电维修
                </button>
            </div>

            <div class="form-section-box">
                <div class="field-group">
                    <label>🏢 公司名称 {comp_hint}</label>
                    <input id="form-company" type="text" class="form-input"
                        placeholder="例如：星辰数智科技有限公司（个人家电可留空）"
                        value="{comp}" />
                </div>
                <div class="filter-grid-2">
                    <div class="field-group">
                        <label>👤 客户姓名 / 联系人</label>
                        <input id="form-cust-name" type="text" class="form-input"
                            placeholder="如：张先生 / 王行政" value="{cname}" />
                    </div>
                    <div class="field-group">
                        <label>📞 手机号</label>
                        <input id="form-cust-phone" type="tel" inputmode="tel" class="form-input"
                            placeholder="11位手机号或座机" value="{cphone}" />
                    </div>
                </div>
            </div>

            <div class="form-divider"><span>手填维修明细</span></div>

            <div class="filter-grid-2">
                <div class="field-group">
                    <label>🚪 房间号 / 门牌号</label>
                    <input id="form-room" type="text" class="form-input"
                        placeholder="如：302室 / 财务部 / 5栋1202" value="{room}" />
                </div>
                <div class="field-group">
                    <label>📅 维修日期 <span class="req">*</span></label>
                    <div class="date-with-quick">
                        <input id="form-date" type="date" class="form-input" value="{rdate}" />
                    </div>
                    <div class="mini-date-btns">
                        <button type="button" class="mini-btn" data-action="set-form-date" data-offset="0">今天</button>
                        <button type="button" class="mini-btn" data-action="set-form-date" data-offset="-1">昨天</button>
                        <button type="button" class="mini-btn" data-action="set-form-date" data-offset="-2">前天</button>
                    </div>
                </div>
            </div>
            {room_chips}

            <div class="field-group">
                <label>🔧 维修内容 <span class="req">*</span></label>
                <textarea id="form-content" rows="3" class="form-textarea"
                    placeholder="手填具体维修项目，如：格力空调不制冷检修+加氟 / 海尔洗衣机换排水泵...">{content}</textarea>
                <div class="chip-row">{content_chips}</div>
            </div>

            <div class="filter-grid-2 align-end">
                <div class="field-group">
                    <label>💰 单价 (元)</label>
                    <div class="price-input-wrap">
                        <span class="yen-prefix">¥</span>
                        <input id="form-price" type="text" inputmode="decimal" class="form-input price-lg"
                            placeholder="0.00" value="{price}" />
                    </div>
                </div>
                <div class="field-group">
                    <label>结算状态</label>
                    <div class="seg-control compact">
                        <button type="button" class="seg-btn {p_paid}" data-action="set-form-pay" data-val="paid">已结清</button>
                        <button type="button" class="seg-btn {p_unpaid}" data-action="set-form-pay" data-val="unpaid">待结账</button>
                    </div>
                </div>
            </div>

            <div class="field-group">
                <label>📝 备注</label>
                <textarea id="form-notes" rows="2" class="form-textarea"
                    placeholder="可填配件型号、质保期、结账说明等...">{notes}</textarea>
                <div class="chip-row">{note_chips}</div>
            </div>

            <div class="submit-stack">
                <button type="button" class="btn-submit-lg" data-action="save-record">
                    💾 保存维修记录
                </button>
                {cancel_edit_btn}
            </div>
        </section>
        "#,
        header_title = header_title,
        picker_panel = picker_panel,
        linked_cust_badge = linked_cust_badge,
        c_comp = if f.customer_type == CustomerType::Company { "active" } else { "" },
        c_pers = if f.customer_type == CustomerType::Personal { "active" } else { "" },
        comp_hint = if f.customer_type == CustomerType::Company {
            r#"<span class="hint-pill">公司主填</span>"#
        } else {
            r#"<span class="hint-muted">(个人选填)</span>"#
        },
        comp = esc(&f.company_name),
        cname = esc(&f.customer_name),
        cphone = esc(&f.customer_phone),
        room = esc(&f.room_number),
        rdate = esc(&f.repair_date),
        room_chips = room_chips,
        content = esc(&f.repair_content),
        content_chips = content_chips,
        price = esc(&f.unit_price_text),
        p_paid = if f.payment_status == PaymentStatus::Paid { "active" } else { "" },
        p_unpaid = if f.payment_status == PaymentStatus::Unpaid { "active" } else { "" },
        notes = esc(&f.notes),
        note_chips = note_chips,
        cancel_edit_btn = cancel_edit_btn,
    )
}

fn render_customers_list_html(app: &UiApp) -> String {
    let customers = query_customers(
        &app.vault.customers,
        Some(&app.cust_search),
        app.cust_type_filter,
    );

    if customers.is_empty() {
        return r#"
            <div class="empty-card">
                <div class="empty-icon">👥</div>
                <h3>暂无匹配的客户档案</h3>
                <p>您可以点击右上角「＋ 新建客户」提前录入常客，也可以直接在「记一笔」时手填自动保存。</p>
            </div>
        "#
        .to_string();
    }

    let mut out = String::new();
    for c in customers {
        let mut count = 0usize;
        let mut sum_cents = 0i64;
        let mut unpaid_cents = 0i64;
        for r in &app.vault.records {
            if !r.is_deleted() && r.customer_id == c.id {
                count += 1;
                sum_cents += r.unit_price_cents;
                if r.payment_status == PaymentStatus::Unpaid {
                    unpaid_cents += r.unit_price_cents;
                }
            }
        }

        let badge = match c.customer_type {
            CustomerType::Company => r#"<span class="tag tag-company">🏢 公司客户</span>"#,
            CustomerType::Personal => r#"<span class="tag tag-personal">🏠 个人客户</span>"#,
        };

        let unpaid_str = if unpaid_cents > 0 {
            format!(r#" · <span class="warn-txt">待结 ¥{}</span>"#, format_cents_yuan(unpaid_cents))
        } else {
            String::new()
        };

        let del_btn = if app.pending_delete_customer.as_deref() == Some(c.id.as_str()) {
            format!(
                r#"<button class="act-btn act-danger-confirm" data-action="confirm-delete-customer" data-cid="{}">确认删除?</button>"#,
                esc(&c.id)
            )
        } else {
            format!(
                r#"<button class="act-btn act-danger" data-action="ask-delete-customer" data-cid="{}">删除</button>"#,
                esc(&c.id)
            )
        };

        let mut info_lines = Vec::new();
        if !c.phone.trim().is_empty() {
            let p = esc(c.phone.trim());
            info_lines.push(format!(r#"<a class="phone-link" href="tel:{p}">📞 {p}</a>"#));
        }
        if !c.default_room.trim().is_empty() {
            info_lines.push(format!("🚪 常用房间: {}", esc(c.default_room.trim())));
        }
        if !c.address.trim().is_empty() {
            info_lines.push(format!("📍 {}", esc(c.address.trim())));
        }

        out.push_str(&format!(
            r#"
            <article class="customer-card">
                <div class="cust-head">
                    <div>
                        <div class="cust-title">{title}</div>
                        <div class="cust-sub">{info}</div>
                    </div>
                    {badge}
                </div>
                <div class="cust-stats-bar">
                    累计维修 <strong>{count}</strong> 次 · 总额 <strong>¥{total}</strong>{unpaid_str}
                </div>
                <div class="rec-actions">
                    <button class="act-btn act-primary" data-action="new-record-for-customer" data-cid="{id}">＋ 给TA记维修</button>
                    <button class="act-btn" data-action="filter-by-customer" data-cid="{id}">📜 查看维修记录 ({count})</button>
                    <button class="act-btn" data-action="open-edit-customer" data-cid="{id}">编辑</button>
                    {del_btn}
                </div>
            </article>
            "#,
            id = esc(&c.id),
            title = esc(&c.display_title()),
            info = info_lines.join(" &nbsp;·&nbsp; "),
            badge = badge,
            count = count,
            total = format_cents_yuan(sum_cents),
            unpaid_str = unpaid_str,
            del_btn = del_btn,
        ));
    }

    out
}

fn render_customers_tab(app: &UiApp) -> String {
    let list_html = render_customers_list_html(app);
    format!(
        r#"
        <section class="search-card">
            <div class="search-row">
                <div class="search-input-wrap">
                    <span class="search-ico">🔍</span>
                    <input id="cust-search-input" type="search" class="search-input"
                        placeholder="按手机号 / 姓名 / 公司名称查找客户..."
                        value="{q}" />
                </div>
                <button class="btn-primary-sm" data-action="open-new-customer">＋ 新建客户</button>
            </div>
            <div class="quick-filter-pills">
                <button class="q-pill {c_all}" data-action="set-cust-list-type" data-val="">全部客户</button>
                <button class="q-pill {c_comp}" data-action="set-cust-list-type" data-val="company">🏢 公司客户</button>
                <button class="q-pill {c_pers}" data-action="set-cust-list-type" data-val="personal">🏠 个人客户</button>
            </div>
        </section>

        <div id="customers-list-host" class="records-list">
            {list_html}
        </div>
        "#,
        q = esc(&app.cust_search),
        c_all = if app.cust_type_filter.is_none() { "active" } else { "" },
        c_comp = if app.cust_type_filter == Some(CustomerType::Company) { "active" } else { "" },
        c_pers = if app.cust_type_filter == Some(CustomerType::Personal) { "active" } else { "" },
        list_html = list_html,
    )
}

fn render_customer_modal(m: &CustomerModalState) -> String {
    let title = if m.editing_id.is_some() {
        "编辑客户档案"
    } else {
        "新建客户档案"
    };
    format!(
        r#"
        <div class="modal-backdrop">
            <div class="modal-sheet">
                <div class="modal-head">
                    <h3>{title}</h3>
                    <button class="modal-close" data-action="close-customer-modal">✕</button>
                </div>
                <div class="seg-control">
                    <button type="button" class="seg-btn {c_comp}" data-action="set-modal-ctype" data-val="company">🏢 公司客户</button>
                    <button type="button" class="seg-btn {c_pers}" data-action="set-modal-ctype" data-val="personal">🏠 个人客户</button>
                </div>
                <div class="field-group">
                    <label>🏢 公司名称</label>
                    <input id="modal-cust-company" type="text" class="form-input"
                        placeholder="如：某某有限公司（个人可留空）" value="{comp}" />
                </div>
                <div class="filter-grid-2">
                    <div class="field-group">
                        <label>👤 姓名 / 联系人</label>
                        <input id="modal-cust-name" type="text" class="form-input"
                            placeholder="客户姓名" value="{name}" />
                    </div>
                    <div class="field-group">
                        <label>📞 手机号</label>
                        <input id="modal-cust-phone" type="tel" inputmode="tel" class="form-input"
                            placeholder="联系电话" value="{phone}" />
                    </div>
                </div>
                <div class="filter-grid-2">
                    <div class="field-group">
                        <label>🚪 常用房间号</label>
                        <input id="modal-cust-room" type="text" class="form-input"
                            placeholder="如 302室 / 5栋1202" value="{room}" />
                    </div>
                    <div class="field-group">
                        <label>📍 详细地址</label>
                        <input id="modal-cust-addr" type="text" class="form-input"
                            placeholder="园区/小区楼栋" value="{addr}" />
                    </div>
                </div>
                <div class="field-group">
                    <label>📝 备注</label>
                    <input id="modal-cust-notes" type="text" class="form-input"
                        placeholder="如：月结客户 / 老客户" value="{notes}" />
                </div>
                <div class="modal-foot">
                    <button class="btn-secondary" data-action="close-customer-modal">取消</button>
                    <button class="btn-primary" data-action="save-customer-modal">保存客户</button>
                </div>
            </div>
        </div>
        "#,
        title = title,
        c_comp = if m.customer_type == CustomerType::Company { "active" } else { "" },
        c_pers = if m.customer_type == CustomerType::Personal { "active" } else { "" },
        comp = esc(&m.company_name),
        name = esc(&m.name),
        phone = esc(&m.phone),
        room = esc(&m.default_room),
        addr = esc(&m.address),
        notes = esc(&m.notes),
    )
}

fn render_settings_tab(app: &UiApp) -> String {
    let w = &app.webdav;
    let pwd_type = if app.show_password { "text" } else { "password" };
    let pwd_btn = if app.show_password { "隐藏" } else { "显示" };
    let auto_checked = if w.auto_sync { "checked" } else { "" };
    let last_time = format_timestamp_ms(w.last_sync_at);
    let last_msg = w
        .last_sync_message
        .as_deref()
        .unwrap_or("配置 WebDAV 后，手机记录的数据将自动同步至云端，网页端可直接读取显示。");

    format!(
        r#"
        <section class="form-card">
            <div class="form-card-header">
                <h2>☁️ WebDAV 云端同步设置</h2>
                <span class="form-tip">支持坚果云、Nextcloud、Alist、群晖 NAS 及内置服务</span>
            </div>

            <div class="preset-row">
                <span class="chip-hint">快速填入模板：</span>
                <button type="button" class="quick-chip" data-action="preset-webdav" data-url="https://dav.jianguoyun.com/dav/">坚果云</button>
                <button type="button" class="quick-chip" data-action="preset-webdav" data-url="http://127.0.0.1:3080/dav/">本机网页端内置WebDAV</button>
            </div>

            <div class="field-group">
                <label>🌐 WebDAV 服务器地址</label>
                <input id="wd-url" type="url" class="form-input"
                    placeholder="例如：https://dav.jianguoyun.com/dav/"
                    value="{url}" />
            </div>

            <div class="filter-grid-2">
                <div class="field-group">
                    <label>👤 账号 / 用户名</label>
                    <input id="wd-user" type="text" class="form-input"
                        placeholder="登录邮箱或用户名" value="{user}" />
                </div>
                <div class="field-group">
                    <label>🔑 密码 / 应用密码</label>
                    <div class="pwd-wrap">
                        <input id="wd-pass" type="{pwd_type}" class="form-input"
                            placeholder="坚果云请填应用专用密码" value="{pass}" />
                        <button type="button" class="pwd-eye" data-action="toggle-pwd-vis">{pwd_btn}</button>
                    </div>
                </div>
            </div>

            <div class="field-group">
                <label>📂 远端同步目录</label>
                <input id="wd-dir" type="text" class="form-input"
                    placeholder="/RepairTracker/" value="{dir}" />
                <p class="field-help">数据将以标准 JSON (<code>repair_data.json</code>) 加密传输保存在该目录下，网页端配置相同目录即可直接读取展示。</p>
            </div>

            <label class="switch-row">
                <input id="wd-autosync" type="checkbox" {auto_checked} />
                <span>每次保存或修改记录后自动同步到 WebDAV</span>
            </label>

            <div class="sync-status-card">
                <div class="sync-status-time">🕒 最近同步：{last_time}</div>
                <div class="sync-status-msg">{last_msg}</div>
            </div>

            <div class="settings-btn-grid">
                <button type="button" class="btn-secondary" data-action="save-webdav-cfg">💾 保存配置</button>
                <button type="button" class="btn-secondary" data-action="test-webdav-cfg">🔌 测试连接</button>
            </div>
            <button type="button" class="btn-submit-lg" data-action="sync-webdav-full">
                🔄 保存配置并立即双向同步
            </button>
        </section>

        <section class="form-card">
            <div class="form-card-header">
                <h2>🧰 数据工具与备份</h2>
            </div>
            <div class="settings-btn-grid">
                <button type="button" class="btn-secondary" data-action="export-csv">📥 导出 Excel/CSV 对账单</button>
                <button type="button" class="btn-secondary" data-action="seed-demo">✨ 导入示例维修数据</button>
            </div>
        </section>
        "#,
        url = esc(&w.server_url),
        user = esc(&w.username),
        pwd_type = pwd_type,
        pass = esc(&w.password),
        pwd_btn = pwd_btn,
        dir = esc(&w.remote_dir),
        auto_checked = auto_checked,
        last_time = esc(&last_time),
        last_msg = esc(last_msg),
    )
}

// ======================= 同步收集表单输入 =======================

fn sync_editor_dom_into_state(app: &mut UiApp) {
    if app.tab == ActiveTab::Editor {
        app.form.company_name = input_val("form-company");
        app.form.customer_name = input_val("form-cust-name");
        app.form.customer_phone = input_val("form-cust-phone");
        app.form.room_number = input_val("form-room");
        let d = input_val("form-date");
        if !d.is_empty() {
            app.form.repair_date = d;
        }
        app.form.repair_content = input_val("form-content");
        app.form.unit_price_text = input_val("form-price");
        app.form.notes = input_val("form-notes");
    }
}

fn sync_modal_dom_into_state(app: &mut UiApp) {
    if app.cust_modal.open {
        app.cust_modal.company_name = input_val("modal-cust-company");
        app.cust_modal.name = input_val("modal-cust-name");
        app.cust_modal.phone = input_val("modal-cust-phone");
        app.cust_modal.default_room = input_val("modal-cust-room");
        app.cust_modal.address = input_val("modal-cust-addr");
        app.cust_modal.notes = input_val("modal-cust-notes");
    }
}

fn read_webdav_dom(existing: &WebDavConfig) -> WebDavConfig {
    WebDavConfig {
        server_url: input_val("wd-url").trim().to_string(),
        username: input_val("wd-user").trim().to_string(),
        password: input_val("wd-pass"),
        remote_dir: {
            let v = input_val("wd-dir");
            if v.trim().is_empty() {
                "/RepairTracker/".to_string()
            } else {
                v
            }
        },
        auto_sync: input_checked("wd-autosync"),
        last_sync_at: existing.last_sync_at,
        last_sync_message: existing.last_sync_message.clone(),
    }
}

fn find_action_element(mut target: Option<Element>) -> Option<Element> {
    while let Some(el) = target {
        if el.has_attribute("data-action") {
            return Some(el);
        }
        target = el.parent_element();
    }
    None
}

// ======================= 事件绑定与启动入口 =======================

#[wasm_bindgen(start)]
pub fn start_app() {
    let state = Rc::new(RefCell::new(UiApp::default()));
    render_full(&state);

    let d = doc();
    let Some(root) = d.get_element_by_id("app-root") else {
        return;
    };

    // 1. 绑定输入事件（实时过滤，不重绘正在输入的文本框）
    {
        let st = state.clone();
        let on_input = Closure::<dyn FnMut(Event)>::new(move |ev: Event| {
            let Some(el) = ev.target().and_then(|t| t.dyn_into::<Element>().ok()) else {
                return;
            };
            let id = el.id();
            let mut app = st.borrow_mut();
            match id.as_str() {
                "flt-keyword" => {
                    let v = input_val("flt-keyword");
                    app.filter.keyword = if v.trim().is_empty() { None } else { Some(v) };
                    refresh_records_results_dom(&app);
                }
                "flt-phone" => {
                    let v = input_val("flt-phone");
                    app.filter.phone = if v.trim().is_empty() { None } else { Some(v) };
                    refresh_records_results_dom(&app);
                }
                "flt-name" => {
                    let v = input_val("flt-name");
                    app.filter.customer_name = if v.trim().is_empty() { None } else { Some(v) };
                    refresh_records_results_dom(&app);
                }
                "flt-company" => {
                    let v = input_val("flt-company");
                    app.filter.company_name = if v.trim().is_empty() { None } else { Some(v) };
                    refresh_records_results_dom(&app);
                }
                "flt-date" => {
                    let v = input_val("flt-date");
                    app.filter.repair_date = if v.trim().is_empty() { None } else { Some(v) };
                    if app.filter.repair_date.is_some() {
                        app.filter.date_from = None;
                        app.filter.date_to = None;
                    }
                    refresh_records_results_dom(&app);
                }
                "flt-date-from" => {
                    let v = input_val("flt-date-from");
                    app.filter.date_from = if v.trim().is_empty() { None } else { Some(v) };
                    if app.filter.date_from.is_some() {
                        app.filter.repair_date = None;
                    }
                    refresh_records_results_dom(&app);
                }
                "flt-date-to" => {
                    let v = input_val("flt-date-to");
                    app.filter.date_to = if v.trim().is_empty() { None } else { Some(v) };
                    if app.filter.date_to.is_some() {
                        app.filter.repair_date = None;
                    }
                    refresh_records_results_dom(&app);
                }
                "flt-customer-select" => {
                    let v = el
                        .dyn_into::<web_sys::HtmlSelectElement>()
                        .map(|s| s.value())
                        .unwrap_or_default();
                    app.filter.customer_id = if v.is_empty() { None } else { Some(v) };
                    drop(app);
                    render_full(&st);
                }
                "cust-search-input" => {
                    app.cust_search = input_val("cust-search-input");
                    let html = render_customers_list_html(&app);
                    if let Some(host) = doc().get_element_by_id("customers-list-host") {
                        host.set_inner_html(&html);
                    }
                }
                "form-cust-picker-input" => {
                    app.form.picker_query = input_val("form-cust-picker-input");
                    app.form.picker_open = true;
                    let drop_html = render_customer_picker_dropdown_html(&app);
                    if let Some(host) = doc().get_element_by_id("picker-results-host") {
                        host.set_inner_html(&drop_html);
                    } else {
                        sync_editor_dom_into_state(&mut app);
                        drop(app);
                        render_full(&st);
                        if let Some(inp) = doc()
                            .get_element_by_id("form-cust-picker-input")
                            .and_then(|e| e.dyn_into::<HtmlElement>().ok())
                        {
                            let _ = inp.focus();
                        }
                    }
                }
                _ => {}
            }
        });
        let _ = root.add_event_listener_with_callback("input", on_input.as_ref().unchecked_ref());
        let _ = root.add_event_listener_with_callback("change", on_input.as_ref().unchecked_ref());
        on_input.forget();
    }

    // 2. 绑定全局点击委托
    {
        let st = state.clone();
        let on_click = Closure::<dyn FnMut(Event)>::new(move |ev: Event| {
            let target = ev.target().and_then(|t| t.dyn_into::<Element>().ok());
            let Some(btn) = find_action_element(target) else {
                return;
            };
            let action = btn.get_attribute("data-action").unwrap_or_default();

            match action.as_str() {
                "switch-tab" => {
                    let tab_name = btn.get_attribute("data-tab").unwrap_or_default();
                    let mut app = st.borrow_mut();
                    sync_editor_dom_into_state(&mut app);
                    app.pending_delete_record = None;
                    app.pending_delete_customer = None;
                    app.tab = match tab_name.as_str() {
                        "editor" => ActiveTab::Editor,
                        "customers" => ActiveTab::Customers,
                        "settings" => ActiveTab::Settings,
                        _ => ActiveTab::Records,
                    };
                    drop(app);
                    render_full(&st);
                }
                "toggle-adv-filter" => {
                    let mut app = st.borrow_mut();
                    app.show_advanced_filter = !app.show_advanced_filter;
                    drop(app);
                    render_full(&st);
                }
                "set-type-filter" => {
                    let val = btn.get_attribute("data-val").unwrap_or_default();
                    let mut app = st.borrow_mut();
                    app.filter.customer_type = match val.as_str() {
                        "company" => Some(CustomerType::Company),
                        "personal" => Some(CustomerType::Personal),
                        _ => None,
                    };
                    drop(app);
                    render_full(&st);
                }
                "quick-date-filter" => {
                    let range = btn.get_attribute("data-range").unwrap_or_default();
                    let mut app = st.borrow_mut();
                    if range == "today" {
                        let t = today_ymd();
                        if app.filter.repair_date.as_deref() == Some(t.as_str()) {
                            app.filter.repair_date = None;
                        } else {
                            app.filter.repair_date = Some(t);
                            app.filter.date_from = None;
                            app.filter.date_to = None;
                        }
                    } else if range == "month" {
                        let ms = month_start_ymd();
                        if app.filter.date_from.as_deref() == Some(ms.as_str()) {
                            app.filter.date_from = None;
                            app.filter.date_to = None;
                        } else {
                            app.filter.date_from = Some(ms);
                            app.filter.date_to = Some(today_ymd());
                            app.filter.repair_date = None;
                        }
                    }
                    drop(app);
                    render_full(&st);
                }
                "toggle-unpaid-filter" => {
                    let mut app = st.borrow_mut();
                    app.filter.payment_status = if app.filter.payment_status == Some(PaymentStatus::Unpaid) {
                        None
                    } else {
                        Some(PaymentStatus::Unpaid)
                    };
                    drop(app);
                    render_full(&st);
                }
                "reset-filter" => {
                    let mut app = st.borrow_mut();
                    app.filter = RecordFilter::default();
                    drop(app);
                    render_full(&st);
                }
                "clear-customer-filter" => {
                    let mut app = st.borrow_mut();
                    app.filter.customer_id = None;
                    drop(app);
                    render_full(&st);
                }
                "filter-by-customer" => {
                    let cid = btn.get_attribute("data-cid").unwrap_or_default();
                    let mut app = st.borrow_mut();
                    app.filter = RecordFilter {
                        customer_id: Some(cid),
                        ..Default::default()
                    };
                    app.tab = ActiveTab::Records;
                    drop(app);
                    render_full(&st);
                }
                "toggle-picker" => {
                    let mut app = st.borrow_mut();
                    sync_editor_dom_into_state(&mut app);
                    app.form.picker_open = !app.form.picker_open;
                    drop(app);
                    render_full(&st);
                }
                "pick-customer" => {
                    let cid = btn.get_attribute("data-cid").unwrap_or_default();
                    let mut app = st.borrow_mut();
                    sync_editor_dom_into_state(&mut app);
                    if let Some(c) = app.vault.customers.iter().find(|c| c.id == cid).cloned() {
                        app.form.customer_id = Some(c.id);
                        app.form.customer_type = c.customer_type;
                        app.form.company_name = c.company_name;
                        app.form.customer_name = c.name;
                        app.form.customer_phone = c.phone;
                        if app.form.room_number.trim().is_empty() && !c.default_room.is_empty() {
                            app.form.room_number = c.default_room;
                        }
                        app.form.picker_open = false;
                        app.form.picker_query.clear();
                    }
                    drop(app);
                    render_full(&st);
                }
                "unlink-form-customer" => {
                    let mut app = st.borrow_mut();
                    sync_editor_dom_into_state(&mut app);
                    app.form.customer_id = None;
                    drop(app);
                    render_full(&st);
                }
                "set-form-ctype" => {
                    let val = btn.get_attribute("data-val").unwrap_or_default();
                    let mut app = st.borrow_mut();
                    sync_editor_dom_into_state(&mut app);
                    app.form.customer_type = if val == "personal" {
                        CustomerType::Personal
                    } else {
                        CustomerType::Company
                    };
                    drop(app);
                    render_full(&st);
                }
                "set-form-pay" => {
                    let val = btn.get_attribute("data-val").unwrap_or_default();
                    let mut app = st.borrow_mut();
                    sync_editor_dom_into_state(&mut app);
                    app.form.payment_status = if val == "unpaid" {
                        PaymentStatus::Unpaid
                    } else {
                        PaymentStatus::Paid
                    };
                    drop(app);
                    render_full(&st);
                }
                "set-form-date" => {
                    let offset: i32 = btn
                        .get_attribute("data-offset")
                        .and_then(|s| s.parse().ok())
                        .unwrap_or(0);
                    let mut app = st.borrow_mut();
                    sync_editor_dom_into_state(&mut app);
                    app.form.repair_date = offset_days_ymd(offset);
                    drop(app);
                    render_full(&st);
                }
                "fill-room" => {
                    let val = btn.get_attribute("data-val").unwrap_or_default();
                    if let Some(el) = doc()
                        .get_element_by_id("form-room")
                        .and_then(|e| e.dyn_into::<HtmlInputElement>().ok())
                    {
                        el.set_value(&val);
                    }
                    st.borrow_mut().form.room_number = val;
                }
                "append-content" => {
                    let val = btn.get_attribute("data-val").unwrap_or_default();
                    if let Some(el) = doc()
                        .get_element_by_id("form-content")
                        .and_then(|e| e.dyn_into::<HtmlTextAreaElement>().ok())
                    {
                        let cur = el.value();
                        let next = if cur.trim().is_empty() {
                            val
                        } else {
                            format!("{}，{}", cur.trim_end_matches('，'), val)
                        };
                        el.set_value(&next);
                        st.borrow_mut().form.repair_content = next;
                    }
                }
                "append-note" => {
                    let val = btn.get_attribute("data-val").unwrap_or_default();
                    if let Some(el) = doc()
                        .get_element_by_id("form-notes")
                        .and_then(|e| e.dyn_into::<HtmlTextAreaElement>().ok())
                    {
                        let cur = el.value();
                        let next = if cur.trim().is_empty() {
                            val
                        } else {
                            format!("{}，{}", cur.trim_end_matches('，'), val)
                        };
                        el.set_value(&next);
                        st.borrow_mut().form.notes = next;
                    }
                }
                "save-record" => {
                    let input = {
                        let mut app = st.borrow_mut();
                        sync_editor_dom_into_state(&mut app);
                        let f = &app.form;
                        UpsertRecordInput {
                            id: f.editing_id.clone(),
                            customer_id: f.customer_id.clone(),
                            customer_type: f.customer_type,
                            customer_name: f.customer_name.clone(),
                            customer_phone: f.customer_phone.clone(),
                            company_name: f.company_name.clone(),
                            room_number: f.room_number.clone(),
                            repair_date: f.repair_date.clone(),
                            repair_content: f.repair_content.clone(),
                            unit_price_text: Some(f.unit_price_text.clone()),
                            unit_price: None,
                            unit_price_cents: None,
                            notes: f.notes.clone(),
                            payment_status: f.payment_status,
                        }
                    };

                    let st_async = st.clone();
                    spawn_local(async move {
                        match api_upsert_record(input).await {
                            Ok(boot) => {
                                let mut app = st_async.borrow_mut();
                                app.vault = boot.vault;
                                app.webdav = boot.webdav;
                                app.form = RecordFormState::default();
                                app.tab = ActiveTab::Records;
                                drop(app);
                                render_full(&st_async);
                                show_toast("已保存维修记录！", false);
                            }
                            Err(e) => show_toast(&e, true),
                        }
                    });
                }
                "edit-record" => {
                    let rid = btn.get_attribute("data-id").unwrap_or_default();
                    let mut app = st.borrow_mut();
                    if let Some(r) = app.vault.records.iter().find(|r| r.id == rid).cloned() {
                        app.form = RecordFormState {
                            editing_id: Some(r.id),
                            customer_id: if r.customer_id.is_empty() {
                                None
                            } else {
                                Some(r.customer_id)
                            },
                            customer_type: r.customer_type,
                            company_name: r.company_name,
                            customer_name: r.customer_name,
                            customer_phone: r.customer_phone,
                            room_number: r.room_number,
                            repair_date: r.repair_date,
                            repair_content: r.repair_content,
                            unit_price_text: format_cents_yuan(r.unit_price_cents),
                            payment_status: r.payment_status,
                            notes: r.notes,
                            picker_query: String::new(),
                            picker_open: false,
                        };
                        app.tab = ActiveTab::Editor;
                    }
                    drop(app);
                    render_full(&st);
                }
                "repeat-customer-record" => {
                    let rid = btn.get_attribute("data-id").unwrap_or_default();
                    let mut app = st.borrow_mut();
                    if let Some(r) = app.vault.records.iter().find(|r| r.id == rid).cloned() {
                        app.form = RecordFormState {
                            editing_id: None,
                            customer_id: if r.customer_id.is_empty() {
                                None
                            } else {
                                Some(r.customer_id)
                            },
                            customer_type: r.customer_type,
                            company_name: r.company_name,
                            customer_name: r.customer_name,
                            customer_phone: r.customer_phone,
                            room_number: r.room_number,
                            repair_date: today_ymd(),
                            repair_content: String::new(),
                            unit_price_text: String::new(),
                            payment_status: PaymentStatus::Paid,
                            notes: String::new(),
                            picker_query: String::new(),
                            picker_open: false,
                        };
                        app.tab = ActiveTab::Editor;
                    }
                    drop(app);
                    render_full(&st);
                }
                "new-record-for-customer" => {
                    let cid = btn.get_attribute("data-cid").unwrap_or_default();
                    let mut app = st.borrow_mut();
                    if let Some(c) = app.vault.customers.iter().find(|c| c.id == cid).cloned() {
                        app.form = RecordFormState {
                            editing_id: None,
                            customer_id: Some(c.id),
                            customer_type: c.customer_type,
                            company_name: c.company_name,
                            customer_name: c.name,
                            customer_phone: c.phone,
                            room_number: c.default_room,
                            repair_date: today_ymd(),
                            ..Default::default()
                        };
                        app.tab = ActiveTab::Editor;
                    }
                    drop(app);
                    render_full(&st);
                }
                "cancel-edit-record" => {
                    let mut app = st.borrow_mut();
                    app.form = RecordFormState::default();
                    drop(app);
                    render_full(&st);
                }
                "toggle-payment" => {
                    let rid = btn.get_attribute("data-id").unwrap_or_default();
                    let st_async = st.clone();
                    spawn_local(async move {
                        match api_toggle_payment(&rid).await {
                            Ok(boot) => {
                                {
                                    let mut app = st_async.borrow_mut();
                                    app.vault = boot.vault;
                                    app.webdav = boot.webdav;
                                    refresh_records_results_dom(&app);
                                }
                                show_toast("已更新结算状态", false);
                            }
                            Err(e) => show_toast(&e, true),
                        }
                    });
                }
                "ask-delete-record" => {
                    let rid = btn.get_attribute("data-id").unwrap_or_default();
                    let mut app = st.borrow_mut();
                    app.pending_delete_record = Some(rid);
                    refresh_records_results_dom(&app);
                }
                "confirm-delete-record" => {
                    let rid = btn.get_attribute("data-id").unwrap_or_default();
                    let st_async = st.clone();
                    spawn_local(async move {
                        match api_delete_record(&rid).await {
                            Ok(boot) => {
                                let mut app = st_async.borrow_mut();
                                app.vault = boot.vault;
                                app.webdav = boot.webdav;
                                app.pending_delete_record = None;
                                refresh_records_results_dom(&app);
                                show_toast("维修记录已删除", false);
                            }
                            Err(e) => show_toast(&e, true),
                        }
                    });
                }
                "set-cust-list-type" => {
                    let val = btn.get_attribute("data-val").unwrap_or_default();
                    let mut app = st.borrow_mut();
                    app.cust_type_filter = match val.as_str() {
                        "company" => Some(CustomerType::Company),
                        "personal" => Some(CustomerType::Personal),
                        _ => None,
                    };
                    drop(app);
                    render_full(&st);
                }
                "open-new-customer" => {
                    let mut app = st.borrow_mut();
                    app.cust_modal = CustomerModalState {
                        open: true,
                        customer_type: CustomerType::Company,
                        ..Default::default()
                    };
                    drop(app);
                    render_full(&st);
                }
                "open-edit-customer" => {
                    let cid = btn.get_attribute("data-cid").unwrap_or_default();
                    let mut app = st.borrow_mut();
                    if let Some(c) = app.vault.customers.iter().find(|c| c.id == cid).cloned() {
                        app.cust_modal = CustomerModalState {
                            open: true,
                            editing_id: Some(c.id),
                            customer_type: c.customer_type,
                            company_name: c.company_name,
                            name: c.name,
                            phone: c.phone,
                            default_room: c.default_room,
                            address: c.address,
                            notes: c.notes,
                        };
                    }
                    drop(app);
                    render_full(&st);
                }
                "set-modal-ctype" => {
                    let val = btn.get_attribute("data-val").unwrap_or_default();
                    let mut app = st.borrow_mut();
                    sync_modal_dom_into_state(&mut app);
                    app.cust_modal.customer_type = if val == "personal" {
                        CustomerType::Personal
                    } else {
                        CustomerType::Company
                    };
                    drop(app);
                    render_full(&st);
                }
                "close-customer-modal" => {
                    st.borrow_mut().cust_modal.open = false;
                    render_full(&st);
                }
                "save-customer-modal" => {
                    let input = {
                        let mut app = st.borrow_mut();
                        sync_modal_dom_into_state(&mut app);
                        let m = &app.cust_modal;
                        UpsertCustomerInput {
                            id: m.editing_id.clone(),
                            customer_type: m.customer_type,
                            name: m.name.clone(),
                            phone: m.phone.clone(),
                            company_name: m.company_name.clone(),
                            default_room: m.default_room.clone(),
                            address: m.address.clone(),
                            notes: m.notes.clone(),
                        }
                    };
                    let st_async = st.clone();
                    spawn_local(async move {
                        match api_upsert_customer(input).await {
                            Ok(_) => {
                                if let Ok(boot) = api_bootstrap().await {
                                    let mut app = st_async.borrow_mut();
                                    app.vault = boot.vault;
                                    app.webdav = boot.webdav;
                                    app.cust_modal.open = false;
                                }
                                render_full(&st_async);
                                show_toast("客户信息已保存", false);
                            }
                            Err(e) => show_toast(&e, true),
                        }
                    });
                }
                "ask-delete-customer" => {
                    let cid = btn.get_attribute("data-cid").unwrap_or_default();
                    let mut app = st.borrow_mut();
                    app.pending_delete_customer = Some(cid);
                    let html = render_customers_list_html(&app);
                    if let Some(host) = doc().get_element_by_id("customers-list-host") {
                        host.set_inner_html(&html);
                    }
                }
                "confirm-delete-customer" => {
                    let cid = btn.get_attribute("data-cid").unwrap_or_default();
                    let st_async = st.clone();
                    spawn_local(async move {
                        match api_delete_customer(&cid).await {
                            Ok(()) => {
                                if let Ok(boot) = api_bootstrap().await {
                                    let mut app = st_async.borrow_mut();
                                    app.vault = boot.vault;
                                    app.webdav = boot.webdav;
                                    app.pending_delete_customer = None;
                                }
                                render_full(&st_async);
                                show_toast("已删除该客户", false);
                            }
                            Err(e) => show_toast(&e, true),
                        }
                    });
                }
                "preset-webdav" => {
                    let url = btn.get_attribute("data-url").unwrap_or_default();
                    if let Some(el) = doc()
                        .get_element_by_id("wd-url")
                        .and_then(|e| e.dyn_into::<HtmlInputElement>().ok())
                    {
                        el.set_value(&url);
                    }
                    st.borrow_mut().webdav.server_url = url;
                }
                "toggle-pwd-vis" => {
                    let mut app = st.borrow_mut();
                    app.webdav = read_webdav_dom(&app.webdav);
                    app.show_password = !app.show_password;
                    drop(app);
                    render_full(&st);
                }
                "save-webdav-cfg" => {
                    let cfg = {
                        let app = st.borrow();
                        read_webdav_dom(&app.webdav)
                    };
                    let st_async = st.clone();
                    spawn_local(async move {
                        match api_save_webdav(&cfg).await {
                            Ok(saved) => {
                                st_async.borrow_mut().webdav = saved;
                                render_full(&st_async);
                                show_toast("WebDAV 配置已保存", false);
                            }
                            Err(e) => show_toast(&e, true),
                        }
                    });
                }
                "test-webdav-cfg" => {
                    let cfg = {
                        let app = st.borrow();
                        read_webdav_dom(&app.webdav)
                    };
                    show_toast("正在测试 WebDAV 连接...", false);
                    spawn_local(async move {
                        match api_test_webdav(&cfg).await {
                            Ok(msg) => show_toast(&msg, false),
                            Err(e) => show_toast(&e, true),
                        }
                    });
                }
                "sync-webdav-full" | "quick-sync" => {
                    let maybe_cfg = {
                        let mut app = st.borrow_mut();
                        if app.busy_sync {
                            return;
                        }
                        if app.tab == ActiveTab::Settings {
                            app.webdav = read_webdav_dom(&app.webdav);
                            Some(app.webdav.clone())
                        } else {
                            None
                        }
                    };
                    {
                        let mut app = st.borrow_mut();
                        sync_editor_dom_into_state(&mut app);
                        app.busy_sync = true;
                    }
                    render_full(&st);

                    let st_async = st.clone();
                    spawn_local(async move {
                        let res = api_sync_webdav(maybe_cfg.as_ref()).await;
                        if let Ok(boot) = api_bootstrap().await {
                            let mut app = st_async.borrow_mut();
                            app.vault = boot.vault;
                            app.webdav = boot.webdav;
                            app.busy_sync = false;
                        } else {
                            st_async.borrow_mut().busy_sync = false;
                        }
                        render_full(&st_async);
                        match res {
                            Ok(rep) => show_toast(&rep.message, false),
                            Err(e) => {
                                show_toast(&e, true);
                            }
                        }
                    });
                }
                "seed-demo" => {
                    let st_async = st.clone();
                    spawn_local(async move {
                        match api_seed_demo().await {
                            Ok(boot) => {
                                {
                                    let mut app = st_async.borrow_mut();
                                    app.vault = boot.vault;
                                    app.webdav = boot.webdav;
                                    app.tab = ActiveTab::Records;
                                }
                                render_full(&st_async);
                                show_toast("已导入 4 位客户与 5 条示例维修记录", false);
                            }
                            Err(e) => show_toast(&e, true),
                        }
                    });
                }
                "export-csv" => {
                    let flt = st.borrow().filter.clone();
                    spawn_local(async move {
                        match api_export_csv(&flt).await {
                            Ok(csv_text) => {
                                let fname = format!("维修对账记录_{}.csv", today_ymd());
                                trigger_csv_download(&fname, &csv_text);
                                show_toast("已生成 CSV 对账单文件", false);
                            }
                            Err(e) => show_toast(&e, true),
                        }
                    });
                }
                _ => {}
            }
        });
        let _ = root.add_event_listener_with_callback("click", on_click.as_ref().unchecked_ref());
        on_click.forget();
    }

    // 3. 初始加载数据
    let st_boot = state.clone();
    spawn_local(async move {
        if let Ok(boot) = api_bootstrap().await {
            {
                let mut app = st_boot.borrow_mut();
                app.vault = boot.vault;
                app.webdav = boot.webdav;
            }
            render_full(&st_boot);
        }
    });
}
