pub mod bridge;
pub mod datepicker;
pub mod icons;
pub mod views;

use std::cell::RefCell;
use std::rc::Rc;

use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::spawn_local;
use web_sys::{
    Document, Element, Event, FileReader, HtmlElement, HtmlInputElement, HtmlSelectElement,
    HtmlTextAreaElement, MouseEvent, TouchEvent,
};

use repair_core::models::{
    default_content_presets, default_note_presets, format_backup_stamp_utc8, format_cents_compact,
    AppSettings, ColorSeed, ContentPreset, CustomerType, MonthlyRow, PaymentStatus, RecordFilter,
    RepairRecord, SyncVault, ThemeMode, UpsertCustomerInput, UpsertRecordInput, WebDavConfig,
};
use repair_core::query::query_records;
use repair_core::sync::{export_records_csv, format_statement_text};
use repair_core::xlsx::{build_monthly_settlement_xlsx, build_quote_xlsx};

use crate::bridge::*;
use crate::datepicker::{DatePickerState, DatePickerTarget};
use crate::views::*;

fn doc() -> Document {
    web_sys::window().unwrap().document().unwrap()
}

const XLSX_MIME: &str =
    "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet";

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

fn year_start_ymd() -> String {
    let d = js_sys::Date::new_0();
    format!("{:04}-01-01", d.get_full_year())
}

fn prev_month_range() -> (String, String) {
    let d = js_sys::Date::new_0();
    let y = d.get_full_year() as i32;
    let m = (d.get_month() + 1) as i32;
    let (py, pm) = if m == 1 { (y - 1, 12) } else { (y, m - 1) };
    let last_day = repair_core::models::days_in_month(py, pm as u32);
    (
        format!("{:04}-{:02}-01", py, pm),
        format!("{:04}-{:02}-{:02}", py, pm, last_day),
    )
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

fn is_text_input_focused() -> bool {
    doc()
        .active_element()
        .map(|el| {
            let tag = el.tag_name().to_ascii_uppercase();
            tag == "INPUT" || tag == "TEXTAREA"
        })
        .unwrap_or(false)
}

fn scroll_window_top() {
    if let Some(win) = web_sys::window() {
        win.scroll_to_with_x_and_y(0.0, 0.0);
    }
}

fn push_browser_history_if_web() {
    if !is_tauri_runtime() {
        if let Some(win) = web_sys::window() {
            if let Ok(hist) = win.history() {
                let _ = hist.push_state_with_url(&JsValue::from_str("sub"), "", None);
            }
        }
    }
}

fn apply_theme_to_dom(settings: &AppSettings) {
    let d = doc();
    let Some(root_el) = d.document_element() else {
        return;
    };
    let mode_str = match settings.theme_mode {
        ThemeMode::System => "system",
        ThemeMode::Light => "light",
        ThemeMode::Dark => "dark",
    };
    let _ = root_el.set_attribute("data-theme", mode_str);
    let _ = root_el.set_attribute("data-palette", settings.color_seed.as_str());

    let is_dark = match settings.theme_mode {
        ThemeMode::Dark => true,
        ThemeMode::Light => false,
        ThemeMode::System => web_sys::window()
            .and_then(|w| w.match_media("(prefers-color-scheme: dark)").ok().flatten())
            .map(|mq| mq.matches())
            .unwrap_or(false),
    };
    let theme_hex = if is_dark { "#111318" } else { "#F8F9FF" };
    if let Some(meta) = d.get_element_by_id("meta-theme-color") {
        let _ = meta.set_attribute("content", theme_hex);
    }
}

fn show_toast(msg: &str, is_error: bool) {
    let d = doc();
    let Some(box_el) = d.get_element_by_id("toast-host") else {
        return;
    };
    let cls = if is_error {
        "m3-snackbar error"
    } else {
        "m3-snackbar"
    };
    box_el.set_inner_html(&format!(r#"<div class="{}">{}</div>"#, cls, esc(msg)));
    if let Some(win) = web_sys::window() {
        let cb = Closure::once_into_js(move || {
            if let Some(el) = web_sys::window()
                .and_then(|w| w.document())
                .and_then(|d| d.get_element_by_id("toast-host"))
            {
                el.set_inner_html("");
            }
        });
        let _ = win.set_timeout_with_callback_and_timeout_and_arguments_0(cb.unchecked_ref(), 2800);
    }
}

impl Default for UiApp {
    fn default() -> Self {
        let settings = AppSettings::default();
        let today = today_ymd();
        let m_start = month_start_ymd();
        Self {
            root_tab: RootTab::Records,
            nav_stack: Vec::new(),
            vault: SyncVault::default(),
            webdav: WebDavConfig::default(),
            form: RecordFormState::new_with_defaults(
                settings.default_customer_type,
                settings.default_payment_status,
                today.clone(),
            ),
            cust_form: CustomerFormState::default(),
            settings,
            filter: RecordFilter::default(),
            show_adv_filter: false,
            stats_preset: StatsRangePreset::ThisMonth,
            stats_from: Some(m_start),
            stats_to: Some(today),
            cust_search: String::new(),
            cust_type_filter: None,
            cust_detail_search: String::new(),
            monthly_edit_rows: Vec::new(),
            busy_sync: false,
            show_password: false,
            cloud_backups: Vec::new(),
            loading_backups: false,
            date_picker: DatePickerState::default(),
            confirm_dialog: None,
        }
    }
}

fn render_full(state: &Rc<RefCell<UiApp>>) {
    let app = state.borrow();
    apply_theme_to_dom(&app.settings);
    let Some(root) = doc().get_element_by_id("app-root") else {
        return;
    };
    let html = render_app_shell(
        &app,
        &today_ymd(),
        &offset_days_ymd(-1),
        &offset_days_ymd(-2),
        &month_start_ymd(),
        &current_year_month(),
    );
    root.set_inner_html(&html);
}

/// 局部刷新记录列表与汇总，避免打断中文拼音输入法候选词
fn refresh_records_results_dom(app: &UiApp) {
    let filtered = query_records(&app.vault.records, &app.filter);
    let d = doc();
    let ym = current_year_month();
    if let Some(sum_el) = d.get_element_by_id("records-summary-host") {
        sum_el.set_inner_html(&render_records_summary_html(&filtered, &ym));
    }
    if let Some(list_el) = d.get_element_by_id("records-list-host") {
        list_el.set_inner_html(&render_records_list_html(app, &filtered));
    }
}

fn sync_active_forms_into_state(app: &mut UiApp) {
    match app.nav_stack.last() {
        Some(SubPage::RecordEditor) => {
            let comp = input_val("form-company");
            let cname = input_val("form-cust-name");
            let cphone = input_val("form-cust-phone");
            let room = input_val("form-room");
            let content = input_val("form-content");
            let price = input_val("form-price");
            let notes = input_val("form-notes");

            if comp != app.form.company_name
                || cname != app.form.customer_name
                || cphone != app.form.customer_phone
                || room != app.form.room_number
                || content != app.form.repair_content
                || price != app.form.unit_price_text
                || notes != app.form.notes
            {
                app.form.dirty = true;
            }
            app.form.company_name = comp;
            app.form.customer_name = cname;
            app.form.customer_phone = cphone;
            app.form.room_number = room;
            app.form.repair_content = content;
            app.form.unit_price_text = price;
            app.form.notes = notes;
        }
        Some(SubPage::CustomerEditor) => {
            let comp = input_val("cust-form-company");
            let name = input_val("cust-form-name");
            let phone = input_val("cust-form-phone");
            let room = input_val("cust-form-room");
            let addr = input_val("cust-form-addr");
            let notes = input_val("cust-form-notes");

            if comp != app.cust_form.company_name
                || name != app.cust_form.name
                || phone != app.cust_form.phone
                || room != app.cust_form.default_room
                || addr != app.cust_form.address
                || notes != app.cust_form.notes
            {
                app.cust_form.dirty = true;
            }
            app.cust_form.company_name = comp;
            app.cust_form.name = name;
            app.cust_form.phone = phone;
            app.cust_form.default_room = room;
            app.cust_form.address = addr;
            app.cust_form.notes = notes;
        }
        Some(SubPage::SettingsWebDav) => {
            if doc().get_element_by_id("wd-url").is_some() {
                app.webdav = read_webdav_dom(&app.webdav);
            }
        }
        _ => {}
    }
}

fn is_editor_meaningfully_dirty(app: &UiApp) -> bool {
    match app.nav_stack.last() {
        Some(SubPage::RecordEditor) => {
            app.form.dirty
                && (!app.form.repair_content.trim().is_empty()
                    || !app.form.unit_price_text.trim().is_empty()
                    || !app.form.company_name.trim().is_empty()
                    || !app.form.customer_name.trim().is_empty()
                    || !app.form.customer_phone.trim().is_empty())
        }
        Some(SubPage::CustomerEditor) => {
            app.cust_form.dirty
                && (!app.cust_form.company_name.trim().is_empty()
                    || !app.cust_form.name.trim().is_empty()
                    || !app.cust_form.phone.trim().is_empty())
        }
        _ => false,
    }
}

fn read_webdav_dom(existing: &WebDavConfig) -> WebDavConfig {
    let dir_val = input_val("wd-dir");
    WebDavConfig {
        server_url: input_val("wd-url").trim().to_string(),
        username: input_val("wd-user").trim().to_string(),
        password: input_val("wd-pass"),
        remote_dir: if dir_val.trim().is_empty() {
            "/FixLog/".to_string()
        } else {
            dir_val
        },
        auto_sync: input_checked("wd-autosync"),
        max_backups: existing.effective_max_backups(),
        last_sync_at: existing.last_sync_at,
        last_sync_message: existing.last_sync_message.clone(),
    }
}

/// 统一逐级返回控制：返回 `true` 表示已在应用内部回退一级；返回 `false` 表示已处于最顶层首页
fn handle_navigation_back(st: &Rc<RefCell<UiApp>>) -> bool {
    let handled = {
        let mut app = st.borrow_mut();
        sync_active_forms_into_state(&mut app);

        if app.confirm_dialog.is_some() {
            app.confirm_dialog = None;
            true
        } else if app.date_picker.open {
            app.date_picker.open = false;
            true
        } else if matches!(app.nav_stack.last(), Some(SubPage::RecordEditor))
            && app.form.picker_open
        {
            app.form.picker_open = false;
            true
        } else if !app.nav_stack.is_empty() {
            if app.settings.confirm_before_discard && is_editor_meaningfully_dirty(&app) {
                app.confirm_dialog = Some(ConfirmDialog::DiscardEditor);
            } else {
                app.nav_stack.pop();
            }
            true
        } else if app.root_tab == RootTab::Records && app.show_adv_filter {
            app.show_adv_filter = false;
            true
        } else if app.root_tab != RootTab::Records {
            app.root_tab = RootTab::Records;
            true
        } else {
            false
        }
    };

    if handled {
        render_full(st);
    }
    handled
}

fn push_subpage(st: &Rc<RefCell<UiApp>>, page: SubPage) {
    {
        let mut app = st.borrow_mut();
        sync_active_forms_into_state(&mut app);
        app.nav_stack.push(page);
    }
    push_browser_history_if_web();
    render_full(st);
    scroll_window_top();
}

/// 若已配置 WebDAV 且开启自动同步，后台无阻塞自动执行双向同步并保留最后 N 份备份
fn trigger_background_auto_sync(st: &Rc<RefCell<UiApp>>) {
    let should_sync = {
        let mut app = st.borrow_mut();
        if app.webdav.auto_sync && app.webdav.is_configured() && !app.busy_sync {
            app.busy_sync = true;
            true
        } else {
            false
        }
    };
    if !should_sync {
        return;
    }
    if !is_text_input_focused() {
        render_full(st);
    }

    let st_async = st.clone();
    spawn_local(async move {
        let _ = api_sync_webdav(None).await;
        if let Ok(boot) = api_bootstrap().await {
            let mut app = st_async.borrow_mut();
            app.vault = boot.vault;
            app.webdav = boot.webdav;
            app.busy_sync = false;
        } else {
            st_async.borrow_mut().busy_sync = false;
        }
        if !is_text_input_focused() {
            render_full(&st_async);
        }
    });
}

fn load_cloud_backups_async(st: &Rc<RefCell<UiApp>>) {
    let configured = {
        let mut app = st.borrow_mut();
        if !app.webdav.is_configured() {
            app.cloud_backups.clear();
            false
        } else {
            app.loading_backups = true;
            true
        }
    };
    if !configured {
        return;
    }
    let st_async = st.clone();
    spawn_local(async move {
        let res = api_list_webdav_backups().await;
        {
            let mut app = st_async.borrow_mut();
            app.loading_backups = false;
            if let Ok(list) = res {
                app.cloud_backups = list;
            }
        }
        if !is_text_input_focused() {
            render_full(&st_async);
        }
    });
}

fn save_settings_and_refresh(st: &Rc<RefCell<UiApp>>, next: AppSettings) {
    {
        st.borrow_mut().settings = next.clone();
    }
    render_full(st);
    let st_async = st.clone();
    spawn_local(async move {
        if let Ok(saved) = api_save_settings(&next).await {
            st_async.borrow_mut().settings = saved;
        }
    });
}

fn sanitize_filename(s: &str) -> String {
    let mut out: String = s
        .chars()
        .filter(|c| !matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|'))
        .collect();
    out = out.trim().to_string();
    out.truncate(60);
    if out.is_empty() {
        "表格".to_string()
    } else {
        out
    }
}

fn sync_monthly_export_fields(app: &mut UiApp) {
    app.settings.monthly_settlement_header =
        input_val("monthly-header-input").trim().to_string();
    app.settings.monthly_settlement_filename =
        input_val("monthly-filename-input").trim().to_string();
    app.settings.monthly_col_room = input_val("monthly-col-room").trim().to_string();
    app.settings.monthly_col_date = input_val("monthly-col-date").trim().to_string();
    app.settings.monthly_col_content = input_val("monthly-col-content").trim().to_string();
    app.settings.monthly_col_amount = input_val("monthly-col-amount").trim().to_string();
    app.settings.monthly_col_note = input_val("monthly-col-note").trim().to_string();
}

fn sync_quote_export_fields(app: &mut UiApp) {
    app.settings.quote_header = input_val("quote-header-input").trim().to_string();
    app.settings.quote_filename = input_val("quote-filename-input").trim().to_string();
    // 报价表列名与行数据已通过 input 事件实时同步，此处无需再读
}

fn build_monthly_xlsx_bytes(app: &UiApp) -> Vec<u8> {
    build_monthly_settlement_xlsx(
        &app.settings.monthly_settlement_header,
        &app.settings.shop_name,
        &app.settings.monthly_col_room,
        &app.settings.monthly_col_date,
        &app.settings.monthly_col_content,
        &app.settings.monthly_col_amount,
        &app.settings.monthly_col_note,
        app.settings.monthly_show_subtotal,
        app.settings.monthly_show_total,
        app.settings.monthly_blank_notes,
        &app.monthly_edit_rows,
    )
}

fn build_quote_xlsx_bytes(app: &UiApp) -> Vec<u8> {
    build_quote_xlsx(
        &app.settings.quote_header,
        &app.settings.shop_name,
        &app.settings.quote_columns,
        &app.settings.quote_rows,
    )
}

/// 根据数据源（客户 + 日期范围）筛选记录，生成可编辑的月度结算行副本
fn rebuild_monthly_rows(app: &mut UiApp) {
    let filter = RecordFilter {
        customer_id: if app.settings.monthly_customer_id.trim().is_empty() {
            None
        } else {
            Some(app.settings.monthly_customer_id.clone())
        },
        date_from: if app.settings.monthly_date_from.trim().is_empty() {
            None
        } else {
            Some(app.settings.monthly_date_from.clone())
        },
        date_to: if app.settings.monthly_date_to.trim().is_empty() {
            None
        } else {
            Some(app.settings.monthly_date_to.clone())
        },
        ..Default::default()
    };
    let recs = query_records(&app.vault.records, &filter);
    app.monthly_edit_rows = recs
        .iter()
        .map(|r| MonthlyRow {
            room: r.room_number.clone(),
            date: r.repair_date.clone(),
            content: r.repair_content.clone(),
            price: format_cents_compact(r.unit_price_cents),
            note: r.notes.clone(),
        })
        .collect();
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

#[wasm_bindgen(start)]
pub fn start_app() {
    let state = Rc::new(RefCell::new(UiApp::default()));
    render_full(&state);

    // 1. 注册全局安卓原生返回手势回调 `window.__fixlogBack`
    if let Some(win) = web_sys::window() {
        let st_back = state.clone();
        let back_cb = Closure::<dyn FnMut() -> JsValue>::new(move || {
            if handle_navigation_back(&st_back) {
                JsValue::from_str("HANDLED")
            } else {
                JsValue::from_str("ROOT")
            }
        });
        let _ = js_sys::Reflect::set(
            &win,
            &JsValue::from_str("__fixlogBack"),
            back_cb.as_ref().unchecked_ref(),
        );
        back_cb.forget();

        // 浏览器端预览 popstate 返回栈同步
        if !is_tauri_runtime() {
            let st_pop = state.clone();
            let on_pop = Closure::<dyn FnMut(Event)>::new(move |_ev: Event| {
                let _ = handle_navigation_back(&st_pop);
            });
            let _ = win.add_event_listener_with_callback("popstate", on_pop.as_ref().unchecked_ref());
            on_pop.forget();
        }
    }

    let d = doc();

    // 2. 绑定隐藏的本地 JSON 备份文件导入控件
    if let Some(file_inp) = d.get_element_by_id("hidden-json-file-input") {
        let st_file = state.clone();
        let on_file_change = Closure::<dyn FnMut(Event)>::new(move |ev: Event| {
            let Some(inp) = ev
                .target()
                .and_then(|t| t.dyn_into::<HtmlInputElement>().ok())
            else {
                return;
            };
            let Some(file) = inp.files().and_then(|fl| fl.get(0)) else {
                return;
            };
            let Ok(reader) = FileReader::new() else {
                return;
            };
            let r_clone = reader.clone();
            let st_onload = st_file.clone();
            let onload = Closure::<dyn FnMut(Event)>::new(move |_e: Event| {
                if let Ok(res) = r_clone.result() {
                    if let Some(txt) = res.as_string() {
                        match serde_json::from_str::<SyncVault>(&txt) {
                            Ok(vault) => {
                                let st_inner = st_onload.clone();
                                spawn_local(async move {
                                    match api_import_vault(&vault).await {
                                        Ok(boot) => {
                                            {
                                                let mut app = st_inner.borrow_mut();
                                                app.vault = boot.vault;
                                                app.webdav = boot.webdav;
                                            }
                                            render_full(&st_inner);
                                            trigger_background_auto_sync(&st_inner);
                                            show_toast("已成功导入并无损合并备份数据", false);
                                        }
                                        Err(e) => show_toast(&e, true),
                                    }
                                });
                            }
                            Err(_) => show_toast("JSON 备份文件格式不正确", true),
                        }
                    }
                }
            });
            reader.set_onload(Some(onload.as_ref().unchecked_ref()));
            onload.forget();
            let _ = reader.read_as_text(&file);
            inp.set_value("");
        });
        let _ = file_inp.add_event_listener_with_callback(
            "change",
            on_file_change.as_ref().unchecked_ref(),
        );
        on_file_change.forget();
    }

    let Some(root) = d.get_element_by_id("app-root") else {
        return;
    };

    // 3. 绑定输入与选择框变化事件（局部刷新，保障中文输入法不断焦）
    {
        let st = state.clone();
        let on_input = Closure::<dyn FnMut(Event)>::new(move |ev: Event| {
            let Some(el) = ev.target().and_then(|t| t.dyn_into::<Element>().ok()) else {
                return;
            };
            let id = el.id();
            let ev_type = ev.type_();

            // 处理设置页 Switch 开关 change
            if ev_type == "change" {
                if let Some(act) = el.get_attribute("data-action") {
                    match act.as_str() {
                        "toggle-show-ts" => {
                            let mut next = st.borrow().settings.clone();
                            next.show_record_timestamps = el
                                .dyn_into::<HtmlInputElement>()
                                .map(|i| i.checked())
                                .unwrap_or(true);
                            save_settings_and_refresh(&st, next);
                            return;
                        }
                        "toggle-confirm-discard" => {
                            let mut next = st.borrow().settings.clone();
                            next.confirm_before_discard = el
                                .dyn_into::<HtmlInputElement>()
                                .map(|i| i.checked())
                                .unwrap_or(true);
                            save_settings_and_refresh(&st, next);
                            return;
                        }
                        "toggle-trash-enabled" => {
                            let mut next = st.borrow().settings.clone();
                            next.trash_enabled = el
                                .dyn_into::<HtmlInputElement>()
                                .map(|i| i.checked())
                                .unwrap_or(true);
                            save_settings_and_refresh(&st, next);
                            return;
                        }
                        "toggle-confirm-delete" => {
                            let mut next = st.borrow().settings.clone();
                            next.confirm_delete_required = el
                                .dyn_into::<HtmlInputElement>()
                                .map(|i| i.checked())
                                .unwrap_or(true);
                            save_settings_and_refresh(&st, next);
                            return;
                        }
                        "toggle-monthly-subtotal" => {
                            let mut next = st.borrow().settings.clone();
                            next.monthly_show_subtotal = el
                                .dyn_into::<HtmlInputElement>()
                                .map(|i| i.checked())
                                .unwrap_or(true);
                            save_settings_and_refresh(&st, next);
                            return;
                        }
                        "toggle-monthly-total" => {
                            let mut next = st.borrow().settings.clone();
                            next.monthly_show_total = el
                                .dyn_into::<HtmlInputElement>()
                                .map(|i| i.checked())
                                .unwrap_or(true);
                            save_settings_and_refresh(&st, next);
                            return;
                        }
                        "toggle-monthly-blank-notes" => {
                            let mut next = st.borrow().settings.clone();
                            next.monthly_blank_notes = el
                                .dyn_into::<HtmlInputElement>()
                                .map(|i| i.checked())
                                .unwrap_or(false);
                            save_settings_and_refresh(&st, next);
                            return;
                        }
                        "toggle-monthly-editable" => {
                            let mut next = st.borrow().settings.clone();
                            next.monthly_editable = el
                                .dyn_into::<HtmlInputElement>()
                                .map(|i| i.checked())
                                .unwrap_or(true);
                            save_settings_and_refresh(&st, next);
                            return;
                        }
                        _ => {}
                    }
                }
            }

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
                "flt-customer-select" => {
                    let v = el
                        .dyn_into::<HtmlSelectElement>()
                        .map(|s| s.value())
                        .unwrap_or_default();
                    app.filter.customer_id = if v.is_empty() { None } else { Some(v) };
                    drop(app);
                    render_full(&st);
                }
                "monthly-customer-select" => {
                    let v = el
                        .dyn_into::<HtmlSelectElement>()
                        .map(|s| s.value())
                        .unwrap_or_default();
                    app.settings.monthly_customer_id = v;
                    rebuild_monthly_rows(&mut app);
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
                        sync_active_forms_into_state(&mut app);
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
                "monthly-header-input" => {
                    let v = input_val("monthly-header-input");
                    app.settings.monthly_settlement_header = v.clone();
                    if let Some(el) = doc().get_element_by_id("monthly-preview-title") {
                        el.set_inner_html(&esc(&v));
                    }
                }
                "quote-header-input" => {
                    let v = input_val("quote-header-input");
                    app.settings.quote_header = v.clone();
                    if let Some(el) = doc().get_element_by_id("quote-preview-title") {
                        el.set_inner_html(&esc(&v));
                    }
                }
                "confirm-delete-input" => {
                    let v = input_val("confirm-delete-input");
                    if let Some(btn_el) = doc().get_element_by_id("confirm-delete-btn") {
                        if v == "确认删除" {
                            let _ = btn_el.remove_attribute("disabled");
                        } else {
                            let _ = btn_el.set_attribute("disabled", "true");
                        }
                    }
                }
                "cust-detail-search" => {
                    app.cust_detail_search = input_val("cust-detail-search");
                    let cid = match app.nav_stack.last() {
                        Some(SubPage::CustomerDetail(cid)) => cid.clone(),
                        _ => String::new(),
                    };
                    if !cid.is_empty() {
                        let html = render_customer_records_html(&app, &cid);
                        if let Some(host) = doc().get_element_by_id("cust-detail-records-host") {
                            host.set_inner_html(&html);
                        }
                    }
                }
                "monthly-col-room" => {
                    let v = input_val("monthly-col-room");
                    app.settings.monthly_col_room = v.clone();
                    if let Some(el) = doc().get_element_by_id("m-col-room") {
                        el.set_inner_html(&esc(&v));
                    }
                }
                "monthly-col-date" => {
                    let v = input_val("monthly-col-date");
                    app.settings.monthly_col_date = v.clone();
                    if let Some(el) = doc().get_element_by_id("m-col-date") {
                        el.set_inner_html(&esc(&v));
                    }
                }
                "monthly-col-content" => {
                    let v = input_val("monthly-col-content");
                    app.settings.monthly_col_content = v.clone();
                    if let Some(el) = doc().get_element_by_id("m-col-content") {
                        el.set_inner_html(&esc(&v));
                    }
                }
                "monthly-col-amount" => {
                    let v = input_val("monthly-col-amount");
                    app.settings.monthly_col_amount = v.clone();
                    if let Some(el) = doc().get_element_by_id("m-col-amount") {
                        el.set_inner_html(&esc(&v));
                    }
                }
                "monthly-col-note" => {
                    let v = input_val("monthly-col-note");
                    app.settings.monthly_col_note = v.clone();
                    if let Some(el) = doc().get_element_by_id("m-col-note") {
                        el.set_inner_html(&esc(&v));
                    }
                }
                _ => {
                    // 月度结算表可编辑单元格 monthly-cell-{idx}-{field}
                    if let Some(rest) = id.strip_prefix("monthly-cell-") {
                        if let Some(sep) = rest.rfind('-') {
                            let idx_str = &rest[..sep];
                            let field = &rest[sep + 1..];
                            if let Ok(idx) = idx_str.parse::<usize>() {
                                if idx < app.monthly_edit_rows.len() {
                                    let v = input_val(&id);
                                    match field {
                                        "room" => app.monthly_edit_rows[idx].room = v,
                                        "date" => app.monthly_edit_rows[idx].date = v,
                                        "content" => app.monthly_edit_rows[idx].content = v,
                                        "price" => app.monthly_edit_rows[idx].price = v,
                                        "note" => app.monthly_edit_rows[idx].note = v,
                                        _ => {}
                                    }
                                }
                            }
                        }
                    }
                    // 报价表列名 quote-colname-{c}
                    else if let Some(cstr) = id.strip_prefix("quote-colname-") {
                        if let Ok(c) = cstr.parse::<usize>() {
                            if c < app.settings.quote_columns.len() {
                                app.settings.quote_columns[c] = input_val(&id);
                            }
                        }
                    }
                    // 报价表单元格 quote-cell-{r}-{c}
                    else if let Some(rest) = id.strip_prefix("quote-cell-") {
                        if let Some(sep) = rest.find('-') {
                            let r_str = &rest[..sep];
                            let c_str = &rest[sep + 1..];
                            if let (Ok(r), Ok(c)) =
                                (r_str.parse::<usize>(), c_str.parse::<usize>())
                            {
                                if r < app.settings.quote_rows.len()
                                    && c < app.settings.quote_columns.len()
                                {
                                    if app.settings.quote_rows[r].len() < c + 1 {
                                        app.settings.quote_rows[r].resize(c + 1, String::new());
                                    }
                                    app.settings.quote_rows[r][c] = input_val(&id);
                                }
                            }
                        }
                    }
                }
            }
        });
        let _ = root.add_event_listener_with_callback("input", on_input.as_ref().unchecked_ref());
        let _ = root.add_event_listener_with_callback("change", on_input.as_ref().unchecked_ref());
        on_input.forget();
    }

    // 4. 绑定全局点击事件委托
    {
        let st = state.clone();
        let on_click = Closure::<dyn FnMut(Event)>::new(move |ev: Event| {
            let target = ev.target().and_then(|t| t.dyn_into::<Element>().ok());
            let Some(btn) = find_action_element(target) else {
                return;
            };
            let action = btn.get_attribute("data-action").unwrap_or_default();

            match action.as_str() {
                "noop" => {}

                "nav-back" => {
                    let _ = handle_navigation_back(&st);
                }

                "switch-tab" => {
                    let tab_name = btn.get_attribute("data-tab").unwrap_or_default();
                    let mut app = st.borrow_mut();
                    sync_active_forms_into_state(&mut app);
                    app.nav_stack.clear();
                    app.root_tab = match tab_name.as_str() {
                        "stats" => RootTab::Stats,
                        "customers" => RootTab::Customers,
                        _ => RootTab::Records,
                    };
                    drop(app);
                    render_full(&st);
                    scroll_window_top();
                }

                "open-settings" => {
                    push_subpage(&st, SubPage::SettingsRoot);
                }

                "open-presets" => {
                    push_subpage(&st, SubPage::SettingsPresets);
                }

                "open-export-center" => {
                    push_subpage(&st, SubPage::ExportCenter);
                }

                // ===== 电话直接调起原生拨号盘（杜绝打开 tel:xxx/ 网页） =====
                "dial-phone" => {
                    ev.prevent_default();
                    ev.stop_propagation();
                    let phone = btn.get_attribute("data-phone").unwrap_or_default();
                    match platform_dial_phone(&phone) {
                        Ok(msg) => {
                            if msg.starts_with("已复制") {
                                show_toast(&msg, false);
                            }
                        }
                        Err(e) => show_toast(&e, true),
                    }
                }

                // ===== 自研 M3 日期选择器控制 =====
                "open-dp" => {
                    let target_code = btn.get_attribute("data-target").unwrap_or_default();
                    let mut app = st.borrow_mut();
                    sync_active_forms_into_state(&mut app);
                    let (dp_target, cur_val) = match target_code.as_str() {
                        "filter_exact" => (
                            DatePickerTarget::FilterExact,
                            app.filter.repair_date.clone().unwrap_or_default(),
                        ),
                        "filter_from" => (
                            DatePickerTarget::FilterFrom,
                            app.filter.date_from.clone().unwrap_or_default(),
                        ),
                        "filter_to" => (
                            DatePickerTarget::FilterTo,
                            app.filter.date_to.clone().unwrap_or_default(),
                        ),
                        "stats_from" => (
                            DatePickerTarget::StatsFrom,
                            app.stats_from.clone().unwrap_or_default(),
                        ),
                        "stats_to" => (
                            DatePickerTarget::StatsTo,
                            app.stats_to.clone().unwrap_or_default(),
                        ),
                        "monthly_from" => (
                            DatePickerTarget::MonthlyFrom,
                            app.settings.monthly_date_from.clone(),
                        ),
                        "monthly_to" => (
                            DatePickerTarget::MonthlyTo,
                            app.settings.monthly_date_to.clone(),
                        ),
                        _ => (DatePickerTarget::RecordForm, app.form.repair_date.clone()),
                    };
                    let t = today_ymd();
                    app.date_picker.open_for(dp_target, &cur_val, &t);
                    drop(app);
                    push_browser_history_if_web();
                    render_full(&st);
                }

                "dp-close" => {
                    st.borrow_mut().date_picker.open = false;
                    render_full(&st);
                }

                "dp-toggle-ym" => {
                    let mut app = st.borrow_mut();
                    app.date_picker.ym_grid_open = !app.date_picker.ym_grid_open;
                    drop(app);
                    render_full(&st);
                }

                "dp-step-month" => {
                    let delta: i32 = btn
                        .get_attribute("data-delta")
                        .and_then(|s| s.parse().ok())
                        .unwrap_or(0);
                    let mut app = st.borrow_mut();
                    app.date_picker.ym_grid_open = false;
                    app.date_picker.step_month(delta);
                    drop(app);
                    render_full(&st);
                }

                "dp-set-year" => {
                    if let Some(y) = btn
                        .get_attribute("data-year")
                        .and_then(|s| s.parse::<i32>().ok())
                    {
                        st.borrow_mut().date_picker.view_year = y;
                        render_full(&st);
                    }
                }

                "dp-set-month" => {
                    if let Some(m) = btn
                        .get_attribute("data-month")
                        .and_then(|s| s.parse::<u32>().ok())
                    {
                        let mut app = st.borrow_mut();
                        app.date_picker.view_month = m;
                        app.date_picker.ym_grid_open = false;
                        drop(app);
                        render_full(&st);
                    }
                }

                "dp-pick-day" => {
                    let ymd = btn.get_attribute("data-ymd").unwrap_or_default();
                    if ymd.is_empty() {
                        return;
                    }
                    let mut app = st.borrow_mut();
                    let target = app.date_picker.target;
                    app.date_picker.open = false;
                    match target {
                        DatePickerTarget::RecordForm => {
                            app.form.repair_date = ymd;
                            app.form.dirty = true;
                        }
                        DatePickerTarget::FilterExact => {
                            app.filter.repair_date = Some(ymd);
                            app.filter.date_from = None;
                            app.filter.date_to = None;
                        }
                        DatePickerTarget::FilterFrom => {
                            app.filter.date_from = Some(ymd);
                            app.filter.repair_date = None;
                        }
                        DatePickerTarget::FilterTo => {
                            app.filter.date_to = Some(ymd);
                            app.filter.repair_date = None;
                        }
                        DatePickerTarget::StatsFrom => {
                            app.stats_from = Some(ymd);
                            app.stats_preset = StatsRangePreset::Custom;
                        }
                        DatePickerTarget::StatsTo => {
                            app.stats_to = Some(ymd);
                            app.stats_preset = StatsRangePreset::Custom;
                        }
                        DatePickerTarget::MonthlyFrom => {
                            app.settings.monthly_date_from = ymd;
                        }
                        DatePickerTarget::MonthlyTo => {
                            app.settings.monthly_date_to = ymd;
                        }
                    }
                    if matches!(
                        target,
                        DatePickerTarget::MonthlyFrom | DatePickerTarget::MonthlyTo
                    ) {
                        rebuild_monthly_rows(&mut app);
                    }
                    drop(app);
                    render_full(&st);
                }

                "dp-clear" => {
                    let mut app = st.borrow_mut();
                    let target = app.date_picker.target;
                    app.date_picker.open = false;
                    match target {
                        DatePickerTarget::FilterExact => app.filter.repair_date = None,
                        DatePickerTarget::FilterFrom => app.filter.date_from = None,
                        DatePickerTarget::FilterTo => app.filter.date_to = None,
                        DatePickerTarget::StatsFrom => {
                            app.stats_from = None;
                            app.stats_preset = StatsRangePreset::Custom;
                        }
                        DatePickerTarget::StatsTo => {
                            app.stats_to = None;
                            app.stats_preset = StatsRangePreset::Custom;
                        }
                        DatePickerTarget::MonthlyFrom => {
                            app.settings.monthly_date_from = String::new();
                        }
                        DatePickerTarget::MonthlyTo => {
                            app.settings.monthly_date_to = String::new();
                        }
                        DatePickerTarget::RecordForm => {}
                    }
                    if matches!(
                        target,
                        DatePickerTarget::MonthlyFrom | DatePickerTarget::MonthlyTo
                    ) {
                        rebuild_monthly_rows(&mut app);
                    }
                    drop(app);
                    render_full(&st);
                }

                // ===== 首页搜索与筛选 =====
                "toggle-adv-filter" => {
                    let mut app = st.borrow_mut();
                    app.show_adv_filter = !app.show_adv_filter;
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
                    app.filter.payment_status =
                        if app.filter.payment_status == Some(PaymentStatus::Unpaid) {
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

                // ===== 二级页面跳转与记录增删改 =====
                "open-record-detail" => {
                    let rid = btn.get_attribute("data-id").unwrap_or_default();
                    if !rid.is_empty() {
                        push_subpage(&st, SubPage::RecordDetail(rid));
                    }
                }
                "open-new-record" => {
                    {
                        let mut app = st.borrow_mut();
                        let def_c = app.settings.default_customer_type;
                        let def_p = app.settings.default_payment_status;
                        app.form = RecordFormState::new_with_defaults(def_c, def_p, today_ymd());
                    }
                    push_subpage(&st, SubPage::RecordEditor);
                }
                "edit-record" => {
                    let rid = btn.get_attribute("data-id").unwrap_or_default();
                    let found = {
                        let mut app = st.borrow_mut();
                        if let Some(r) = app.vault.records.iter().find(|r| r.id == rid).cloned() {
                            app.form = RecordFormState {
                                editing_id: Some(r.id),
                                orig_created_at: r.created_at,
                                orig_updated_at: r.updated_at,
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
                                dirty: false,
                            };
                            true
                        } else {
                            false
                        }
                    };
                    if found {
                        push_subpage(&st, SubPage::RecordEditor);
                    }
                }
                "repeat-record" => {
                    let rid = btn.get_attribute("data-id").unwrap_or_default();
                    let found = {
                        let mut app = st.borrow_mut();
                        let def_pay = app.settings.default_payment_status;
                        if let Some(r) = app.vault.records.iter().find(|r| r.id == rid).cloned() {
                            app.form = RecordFormState {
                                editing_id: None,
                                orig_created_at: 0,
                                orig_updated_at: 0,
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
                                payment_status: def_pay,
                                notes: String::new(),
                                picker_query: String::new(),
                                picker_open: false,
                                dirty: false,
                            };
                            true
                        } else {
                            false
                        }
                    };
                    if found {
                        push_subpage(&st, SubPage::RecordEditor);
                    }
                }
                "new-record-for-customer" => {
                    let cid = btn.get_attribute("data-cid").unwrap_or_default();
                    let found = {
                        let mut app = st.borrow_mut();
                        let def_pay = app.settings.default_payment_status;
                        if let Some(c) = app.vault.customers.iter().find(|c| c.id == cid).cloned() {
                            app.form = RecordFormState {
                                editing_id: None,
                                orig_created_at: 0,
                                orig_updated_at: 0,
                                customer_id: Some(c.id),
                                customer_type: c.customer_type,
                                company_name: c.company_name,
                                customer_name: c.name,
                                customer_phone: c.phone,
                                room_number: c.default_room,
                                repair_date: today_ymd(),
                                repair_content: String::new(),
                                unit_price_text: String::new(),
                                payment_status: def_pay,
                                notes: String::new(),
                                picker_query: String::new(),
                                picker_open: false,
                                dirty: false,
                            };
                            true
                        } else {
                            false
                        }
                    };
                    if found {
                        push_subpage(&st, SubPage::RecordEditor);
                    }
                }
                "toggle-picker" => {
                    let mut app = st.borrow_mut();
                    sync_active_forms_into_state(&mut app);
                    app.form.picker_open = !app.form.picker_open;
                    drop(app);
                    render_full(&st);
                }
                "pick-customer" => {
                    let cid = btn.get_attribute("data-cid").unwrap_or_default();
                    let mut app = st.borrow_mut();
                    sync_active_forms_into_state(&mut app);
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
                        app.form.dirty = true;
                    }
                    drop(app);
                    render_full(&st);
                }
                "unlink-form-customer" => {
                    let mut app = st.borrow_mut();
                    sync_active_forms_into_state(&mut app);
                    app.form.customer_id = None;
                    drop(app);
                    render_full(&st);
                }
                "set-form-ctype" => {
                    let val = btn.get_attribute("data-val").unwrap_or_default();
                    let mut app = st.borrow_mut();
                    sync_active_forms_into_state(&mut app);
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
                    sync_active_forms_into_state(&mut app);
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
                    sync_active_forms_into_state(&mut app);
                    app.form.repair_date = offset_days_ymd(offset);
                    app.form.dirty = true;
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
                    let mut app = st.borrow_mut();
                    app.form.room_number = val;
                    app.form.dirty = true;
                }
                "append-content" => {
                    let val = btn.get_attribute("data-val").unwrap_or_default();
                    let preset_price: i64 = btn
                        .get_attribute("data-price")
                        .and_then(|s| s.parse().ok())
                        .unwrap_or(0);
                    let content_was_empty = if let Some(el) = doc()
                        .get_element_by_id("form-content")
                        .and_then(|e| e.dyn_into::<HtmlTextAreaElement>().ok())
                    {
                        let cur = el.value();
                        let was_empty = cur.trim().is_empty();
                        let next = if was_empty {
                            val
                        } else {
                            format!("{}，{}", cur.trim_end_matches('，'), val)
                        };
                        el.set_value(&next);
                        let mut app = st.borrow_mut();
                        app.form.repair_content = next;
                        app.form.dirty = true;
                        was_empty
                    } else {
                        true
                    };

                    if preset_price > 0 {
                        if let Some(price_el) = doc()
                            .get_element_by_id("form-price")
                            .and_then(|e| e.dyn_into::<HtmlInputElement>().ok())
                        {
                            let cur_txt = price_el.value();
                            let cur_cents = RepairRecord::parse_price_to_cents(&cur_txt).unwrap_or(0);
                            let next_cents = if content_was_empty || cur_cents == 0 {
                                preset_price
                            } else {
                                cur_cents.saturating_add(preset_price)
                            };
                            let formatted = format_cents_compact(next_cents);
                            price_el.set_value(&formatted);
                            st.borrow_mut().form.unit_price_text = formatted;
                        }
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
                        let mut app = st.borrow_mut();
                        app.form.notes = next;
                        app.form.dirty = true;
                    }
                }
                "save-record" => {
                    let input = {
                        let mut app = st.borrow_mut();
                        sync_active_forms_into_state(&mut app);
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
                                {
                                    let mut app = st_async.borrow_mut();
                                    app.vault = boot.vault;
                                    app.webdav = boot.webdav;
                                    app.form.dirty = false;
                                    if matches!(app.nav_stack.last(), Some(SubPage::RecordEditor)) {
                                        app.nav_stack.pop();
                                    }
                                }
                                render_full(&st_async);
                                show_toast("已保存记录", false);
                                trigger_background_auto_sync(&st_async);
                            }
                            Err(e) => show_toast(&e, true),
                        }
                    });
                }
                "toggle-payment" => {
                    ev.stop_propagation();
                    let rid = btn.get_attribute("data-id").unwrap_or_default();
                    let st_async = st.clone();
                    spawn_local(async move {
                        match api_toggle_payment(&rid).await {
                            Ok(boot) => {
                                {
                                    let mut app = st_async.borrow_mut();
                                    app.vault = boot.vault;
                                    app.webdav = boot.webdav;
                                }
                                render_full(&st_async);
                                show_toast("结算状态已更新", false);
                                trigger_background_auto_sync(&st_async);
                            }
                            Err(e) => show_toast(&e, true),
                        }
                    });
                }
                "share-single-record" => {
                    let rid = btn.get_attribute("data-id").unwrap_or_default();
                    let maybe_txt = {
                        let app = st.borrow();
                        app.vault
                            .records
                            .iter()
                            .find(|r| r.id == rid)
                            .map(|r| {
                                format_statement_text(
                                    std::slice::from_ref(r),
                                    &r.customer_display_name(),
                                    &app.settings.shop_name,
                                )
                            })
                    };
                    if let Some(txt) = maybe_txt {
                        if !platform_share_text("维修单明细", &txt) {
                            show_toast("已复制维修单据到剪贴板", false);
                        }
                    }
                }

                // ===== 客户档案页 & 客户详情/编辑 =====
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
                "open-customer-detail" => {
                    let cid = btn.get_attribute("data-cid").unwrap_or_default();
                    if !cid.is_empty() {
                        push_subpage(&st, SubPage::CustomerDetail(cid));
                    }
                }
                "open-new-customer" => {
                    {
                        let mut app = st.borrow_mut();
                        let def_c = app.settings.default_customer_type;
                        app.cust_form = CustomerFormState {
                            customer_type: def_c,
                            ..Default::default()
                        };
                    }
                    push_subpage(&st, SubPage::CustomerEditor);
                }
                "open-edit-customer" => {
                    let cid = btn.get_attribute("data-cid").unwrap_or_default();
                    let found = {
                        let mut app = st.borrow_mut();
                        if let Some(c) = app.vault.customers.iter().find(|c| c.id == cid).cloned() {
                            app.cust_form = CustomerFormState {
                                editing_id: Some(c.id),
                                customer_type: c.customer_type,
                                company_name: c.company_name,
                                name: c.name,
                                phone: c.phone,
                                default_room: c.default_room,
                                address: c.address,
                                notes: c.notes,
                                dirty: false,
                            };
                            true
                        } else {
                            false
                        }
                    };
                    if found {
                        push_subpage(&st, SubPage::CustomerEditor);
                    }
                }
                "set-cust-form-type" => {
                    let val = btn.get_attribute("data-val").unwrap_or_default();
                    let mut app = st.borrow_mut();
                    sync_active_forms_into_state(&mut app);
                    app.cust_form.customer_type = if val == "personal" {
                        CustomerType::Personal
                    } else {
                        CustomerType::Company
                    };
                    drop(app);
                    render_full(&st);
                }
                "save-customer" => {
                    let input = {
                        let mut app = st.borrow_mut();
                        sync_active_forms_into_state(&mut app);
                        let m = &app.cust_form;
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
                                    app.cust_form.dirty = false;
                                    if matches!(
                                        app.nav_stack.last(),
                                        Some(SubPage::CustomerEditor)
                                    ) {
                                        app.nav_stack.pop();
                                    }
                                }
                                render_full(&st_async);
                                show_toast("已保存客户档案", false);
                                trigger_background_auto_sync(&st_async);
                            }
                            Err(e) => show_toast(&e, true),
                        }
                    });
                }
                "share-customer-statement" => {
                    let cid = btn.get_attribute("data-cid").unwrap_or_default();
                    let txt = {
                        let app = st.borrow();
                        let cname = app
                            .vault
                            .customers
                            .iter()
                            .find(|c| c.id == cid)
                            .map(|c| c.display_title())
                            .unwrap_or_default();
                        let flt = RecordFilter {
                            customer_id: Some(cid),
                            ..Default::default()
                        };
                        let recs = query_records(&app.vault.records, &flt);
                        format_statement_text(&recs, &cname, &app.settings.shop_name)
                    };
                    if !platform_share_text("客户维修对账单", &txt) {
                        show_toast("已复制对账单文字到剪贴板", false);
                    }
                }

                // ===== 对账统计页 =====
                "set-stats-style" => {
                    let style: u32 = btn
                        .get_attribute("data-style")
                        .and_then(|s| s.parse().ok())
                        .unwrap_or(0);
                    let mut next = st.borrow().settings.clone();
                    next.stats_style = style;
                    save_settings_and_refresh(&st, next);
                }
                "set-stats-preset" => {
                    let code = btn.get_attribute("data-preset").unwrap_or_default();
                    let mut app = st.borrow_mut();
                    match code.as_str() {
                        "this_month" => {
                            app.stats_preset = StatsRangePreset::ThisMonth;
                            app.stats_from = Some(month_start_ymd());
                            app.stats_to = Some(today_ymd());
                        }
                        "prev_month" => {
                            let (f, t) = prev_month_range();
                            app.stats_preset = StatsRangePreset::PrevMonth;
                            app.stats_from = Some(f);
                            app.stats_to = Some(t);
                        }
                        "this_year" => {
                            app.stats_preset = StatsRangePreset::ThisYear;
                            app.stats_from = Some(year_start_ymd());
                            app.stats_to = Some(today_ymd());
                        }
                        _ => {
                            app.stats_preset = StatsRangePreset::All;
                            app.stats_from = None;
                            app.stats_to = None;
                        }
                    }
                    drop(app);
                    render_full(&st);
                }
                "share-stats-statement" => {
                    let txt = {
                        let app = st.borrow();
                        let flt = RecordFilter {
                            date_from: app.stats_from.clone(),
                            date_to: app.stats_to.clone(),
                            ..Default::default()
                        };
                        let recs = query_records(&app.vault.records, &flt);
                        let range_lbl = match (&app.stats_from, &app.stats_to) {
                            (Some(f), Some(t)) => format!("{} 至 {}", f, t),
                            _ => "汇总对账".to_string(),
                        };
                        format_statement_text(&recs, &range_lbl, &app.settings.shop_name)
                    };
                    if !platform_share_text("维修对账汇总", &txt) {
                        show_toast("已复制对账汇总到剪贴板", false);
                    }
                }
                "export-stats-csv" => {
                    let flt = {
                        let app = st.borrow();
                        RecordFilter {
                            date_from: app.stats_from.clone(),
                            date_to: app.stats_to.clone(),
                            ..Default::default()
                        }
                    };
                    spawn_local(async move {
                        match api_export_csv(&flt).await {
                            Ok(csv) => {
                                let fname = format!("维修对账单_{}.csv", today_ymd());
                                match platform_save_export_file(&fname, "text/csv;charset=utf-8", &csv) {
                                    Ok(msg) => show_toast(&msg, false),
                                    Err(e) => show_toast(&e, true),
                                }
                            }
                            Err(e) => show_toast(&e, true),
                        }
                    });
                }

                // ===== 表格导出（月度结算 / 报价表） =====
                "export-monthly-xlsx" | "share-monthly-xlsx" => {
                    let is_share = action == "share-monthly-xlsx";
                    let (bytes, fname) = {
                        let mut app = st.borrow_mut();
                        sync_monthly_export_fields(&mut app);
                        let fname = format!(
                            "{}.xlsx",
                            sanitize_filename(&app.settings.monthly_settlement_filename)
                        );
                        let bytes = build_monthly_xlsx_bytes(&app);
                        (bytes, fname)
                    };
                    if is_share {
                        match platform_share_export_bytes(&fname, XLSX_MIME, &bytes, "分享月度结算表")
                        {
                            Ok(msg) => show_toast(&msg, false),
                            Err(e) => show_toast(&e, true),
                        }
                    } else {
                        match platform_save_export_bytes(&fname, XLSX_MIME, &bytes) {
                            Ok(msg) => show_toast(&msg, false),
                            Err(e) => show_toast(&e, true),
                        }
                    }
                    let settings = st.borrow().settings.clone();
                    spawn_local(async move {
                        let _ = api_save_settings(&settings).await;
                    });
                }
                "export-quote-xlsx" | "share-quote-xlsx" => {
                    let is_share = action == "share-quote-xlsx";
                    let (bytes, fname) = {
                        let mut app = st.borrow_mut();
                        sync_quote_export_fields(&mut app);
                        let fname =
                            format!("{}.xlsx", sanitize_filename(&app.settings.quote_filename));
                        let bytes = build_quote_xlsx_bytes(&app);
                        (bytes, fname)
                    };
                    if is_share {
                        match platform_share_export_bytes(&fname, XLSX_MIME, &bytes, "分享报价表") {
                            Ok(msg) => show_toast(&msg, false),
                            Err(e) => show_toast(&e, true),
                        }
                    } else {
                        match platform_save_export_bytes(&fname, XLSX_MIME, &bytes) {
                            Ok(msg) => show_toast(&msg, false),
                            Err(e) => show_toast(&e, true),
                        }
                    }
                    let settings = st.borrow().settings.clone();
                    spawn_local(async move {
                        let _ = api_save_settings(&settings).await;
                    });
                }
                "add-quote-row" => {
                    let settings = {
                        let mut app = st.borrow_mut();
                        let cols = app.settings.quote_columns.len().max(1);
                        app.settings.quote_rows.push(vec![String::new(); cols]);
                        app.settings.clone()
                    };
                    render_full(&st);
                    spawn_local(async move {
                        let _ = api_save_settings(&settings).await;
                    });
                }
                "del-quote-row" => {
                    if let Some(idx) = btn
                        .get_attribute("data-idx")
                        .and_then(|s| s.parse::<usize>().ok())
                    {
                        let settings = {
                            let mut app = st.borrow_mut();
                            if idx < app.settings.quote_rows.len() {
                                app.settings.quote_rows.remove(idx);
                            }
                            app.settings.clone()
                        };
                        render_full(&st);
                        spawn_local(async move {
                            let _ = api_save_settings(&settings).await;
                        });
                    }
                }
                "add-quote-col" => {
                    let settings = {
                        let mut app = st.borrow_mut();
                        let name = format!("项目{}", app.settings.quote_columns.len() + 1);
                        app.settings.quote_columns.push(name);
                        for row in &mut app.settings.quote_rows {
                            row.push(String::new());
                        }
                        app.settings.clone()
                    };
                    render_full(&st);
                    spawn_local(async move {
                        let _ = api_save_settings(&settings).await;
                    });
                }
                "del-quote-col" => {
                    if let Some(c) = btn
                        .get_attribute("data-col")
                        .and_then(|s| s.parse::<usize>().ok())
                    {
                        let settings = {
                            let mut app = st.borrow_mut();
                            if app.settings.quote_columns.len() > 1
                                && c < app.settings.quote_columns.len()
                            {
                                app.settings.quote_columns.remove(c);
                                for row in &mut app.settings.quote_rows {
                                    if c < row.len() {
                                        row.remove(c);
                                    }
                                }
                            }
                            app.settings.clone()
                        };
                        render_full(&st);
                        spawn_local(async move {
                            let _ = api_save_settings(&settings).await;
                        });
                    }
                }

                // ===== 设置页与二级设置子页面 =====
                "open-subpage" => {
                    let p = btn.get_attribute("data-page").unwrap_or_default();
                    match p.as_str() {
                        "webdav" => {
                            push_subpage(&st, SubPage::SettingsWebDav);
                            load_cloud_backups_async(&st);
                        }
                        "presets" => push_subpage(&st, SubPage::SettingsPresets),
                        "data" => push_subpage(&st, SubPage::SettingsData),
                        "trash" => push_subpage(&st, SubPage::RecycleBin),
                        "monthly" => {
                            {
                                let mut app = st.borrow_mut();
                                rebuild_monthly_rows(&mut app);
                            }
                            push_subpage(&st, SubPage::ExportMonthly);
                        }
                        "quote" => {
                            {
                                let mut app = st.borrow_mut();
                                // 保证报价表至少有一列
                                if app.settings.quote_columns.is_empty() {
                                    app.settings.quote_columns = repair_core::models::default_quote_columns();
                                }
                            }
                            push_subpage(&st, SubPage::QuoteTable);
                        }
                        _ => {}
                    }
                }
                "set-trash-days" => {
                    let days: u32 = btn
                        .get_attribute("data-days")
                        .and_then(|s| s.parse().ok())
                        .unwrap_or(60);
                    let mut next = st.borrow().settings.clone();
                    next.trash_retention_days = days;
                    save_settings_and_refresh(&st, next);
                    show_toast(&format!("回收站自动清理周期已设为 {} 天", days), false);
                }
                "set-def-ctype" => {
                    let val = btn.get_attribute("data-val").unwrap_or_default();
                    let mut next = st.borrow().settings.clone();
                    next.default_customer_type = if val == "personal" {
                        CustomerType::Personal
                    } else {
                        CustomerType::Company
                    };
                    save_settings_and_refresh(&st, next);
                }
                "set-def-pay" => {
                    let val = btn.get_attribute("data-val").unwrap_or_default();
                    let mut next = st.borrow().settings.clone();
                    next.default_payment_status = if val == "unpaid" {
                        PaymentStatus::Unpaid
                    } else {
                        PaymentStatus::Paid
                    };
                    save_settings_and_refresh(&st, next);
                }
                "save-shop-name" => {
                    let mut next = st.borrow().settings.clone();
                    next.shop_name = input_val("set-shop-name").trim().to_string();
                    save_settings_and_refresh(&st, next);
                    show_toast("对账单署名已保存", false);
                }
                "set-theme-mode" => {
                    let mode = btn.get_attribute("data-mode").unwrap_or_default();
                    let mut next = st.borrow().settings.clone();
                    next.theme_mode = match mode.as_str() {
                        "light" => ThemeMode::Light,
                        "dark" => ThemeMode::Dark,
                        _ => ThemeMode::System,
                    };
                    save_settings_and_refresh(&st, next);
                }
                "set-color-seed" => {
                    let code = btn.get_attribute("data-seed").unwrap_or_default();
                    let mut next = st.borrow().settings.clone();
                    next.color_seed = match code.as_str() {
                        "teal" => ColorSeed::Teal,
                        "violet" => ColorSeed::Violet,
                        "amber" => ColorSeed::Amber,
                        _ => ColorSeed::Blue,
                    };
                    save_settings_and_refresh(&st, next);
                }

                // 常用快捷词条增删（支持预设单价）
                "add-content-preset" => {
                    let val = input_val("new-content-preset").trim().to_string();
                    let price_txt = input_val("new-content-price").trim().to_string();
                    if !val.is_empty() {
                        let price_cents = if price_txt.is_empty() {
                            None
                        } else {
                            match RepairRecord::parse_price_to_cents(&price_txt) {
                                Ok(c) if c > 0 => Some(c),
                                Ok(_) => None,
                                Err(e) => {
                                    show_toast(&e, true);
                                    return;
                                }
                            }
                        };
                        let mut next = st.borrow().settings.clone();
                        if let Some(existing) =
                            next.content_presets.iter_mut().find(|p| p.text == val)
                        {
                            existing.price_cents = price_cents;
                        } else {
                            next.content_presets
                                .push(ContentPreset::new(val, price_cents));
                        }
                        save_settings_and_refresh(&st, next);
                    }
                }
                "del-content-preset" => {
                    if let Some(idx) = btn
                        .get_attribute("data-idx")
                        .and_then(|s| s.parse::<usize>().ok())
                    {
                        let mut next = st.borrow().settings.clone();
                        if idx < next.content_presets.len() {
                            next.content_presets.remove(idx);
                            save_settings_and_refresh(&st, next);
                        }
                    }
                }
                "add-note-preset" => {
                    let val = input_val("new-note-preset").trim().to_string();
                    if !val.is_empty() {
                        let mut next = st.borrow().settings.clone();
                        if !next.note_presets.contains(&val) {
                            next.note_presets.push(val);
                        }
                        save_settings_and_refresh(&st, next);
                    }
                }
                "del-note-preset" => {
                    if let Some(idx) = btn
                        .get_attribute("data-idx")
                        .and_then(|s| s.parse::<usize>().ok())
                    {
                        let mut next = st.borrow().settings.clone();
                        if idx < next.note_presets.len() {
                            next.note_presets.remove(idx);
                            save_settings_and_refresh(&st, next);
                        }
                    }
                }
                "reset-default-presets" => {
                    let mut next = st.borrow().settings.clone();
                    next.content_presets = default_content_presets();
                    next.note_presets = default_note_presets();
                    save_settings_and_refresh(&st, next);
                    show_toast("已恢复默认词条", false);
                }

                // ===== WebDAV 二级页设置与多版本备份管理 =====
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
                "set-wd-keep" => {
                    let keep: usize = btn
                        .get_attribute("data-keep")
                        .and_then(|s| s.parse().ok())
                        .unwrap_or(3);
                    let cfg = {
                        let mut app = st.borrow_mut();
                        app.webdav = read_webdav_dom(&app.webdav);
                        app.webdav.max_backups = keep;
                        app.webdav.last_sync_message = Some(format!(
                            "已调整策略：下次同步起按时间保留最后 {} 份版本备份",
                            keep
                        ));
                        app.webdav.clone()
                    };
                    render_full(&st);
                    let st_async = st.clone();
                    spawn_local(async move {
                        if let Ok(saved) = api_save_webdav(&cfg).await {
                            st_async.borrow_mut().webdav = saved;
                        }
                    });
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
                                load_cloud_backups_async(&st_async);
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
                    show_toast("正在测试连接...", false);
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
                        if matches!(app.nav_stack.last(), Some(SubPage::SettingsWebDav)) {
                            app.webdav = read_webdav_dom(&app.webdav);
                            Some(app.webdav.clone())
                        } else {
                            None
                        }
                    };
                    st.borrow_mut().busy_sync = true;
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
                        load_cloud_backups_async(&st_async);
                        match res {
                            Ok(rep) => show_toast(&rep.message, false),
                            Err(e) => show_toast(&e, true),
                        }
                    });
                }
                "refresh-cloud-backups" => {
                    load_cloud_backups_async(&st);
                    render_full(&st);
                }
                "create-cloud-backup" => {
                    show_toast("正在上传快照并清理超出份数...", false);
                    let st_async = st.clone();
                    spawn_local(async move {
                        match api_create_webdav_backup().await {
                            Ok(list) => {
                                st_async.borrow_mut().cloud_backups = list;
                                render_full(&st_async);
                                show_toast("已生成最新云端备份", false);
                            }
                            Err(e) => show_toast(&e, true),
                        }
                    });
                }

                // ===== 本地导出 / 导入 / 维护 =====
                "export-csv" => {
                    let flt = st.borrow().filter.clone();
                    spawn_local(async move {
                        match api_export_csv(&flt).await {
                            Ok(csv_text) => {
                                let fname = format!("维修对账单_{}.csv", today_ymd());
                                match platform_save_export_file(
                                    &fname,
                                    "text/csv;charset=utf-8",
                                    &csv_text,
                                ) {
                                    Ok(msg) => show_toast(&msg, false),
                                    Err(e) => show_toast(&e, true),
                                }
                            }
                            Err(e) => show_toast(&e, true),
                        }
                    });
                }
                "export-all-csv" => {
                    let csv_text = {
                        let app = st.borrow();
                        let all = query_records(&app.vault.records, &RecordFilter::default());
                        export_records_csv(&all)
                    };
                    let fname = format!("全部维修记录_{}.csv", today_ymd());
                    match platform_save_export_file(&fname, "text/csv;charset=utf-8", &csv_text) {
                        Ok(msg) => show_toast(&msg, false),
                        Err(e) => show_toast(&e, true),
                    }
                }
                "export-vault-json" => {
                    let json_res = {
                        let app = st.borrow();
                        serde_json::to_string_pretty(&app.vault)
                    };
                    if let Ok(json_str) = json_res {
                        let stamp = format_backup_stamp_utc8(js_sys::Date::now() as i64);
                        let fname = format!("fixlog_backup_{}.json", stamp);
                        match platform_save_export_file(&fname, "application/json", &json_str) {
                            Ok(msg) => show_toast(&msg, false),
                            Err(e) => show_toast(&e, true),
                        }
                    }
                }
                "trigger-import-json" => {
                    if let Some(el) = doc()
                        .get_element_by_id("hidden-json-file-input")
                        .and_then(|e| e.dyn_into::<HtmlElement>().ok())
                    {
                        el.click();
                    }
                }
                "purge-tombstones" => {
                    let st_async = st.clone();
                    spawn_local(async move {
                        match api_purge_tombstones().await {
                            Ok(boot) => {
                                {
                                    let mut app = st_async.borrow_mut();
                                    app.vault = boot.vault;
                                }
                                render_full(&st_async);
                                show_toast("已清理历史删除缓存", false);
                            }
                            Err(e) => show_toast(&e, true),
                        }
                    });
                }

                // ===== 模态确认对话框打开与执行 =====
                "close-confirm" => {
                    st.borrow_mut().confirm_dialog = None;
                    render_full(&st);
                }
                "confirm-discard-editor" => {
                    {
                        let mut app = st.borrow_mut();
                        app.confirm_dialog = None;
                        app.form.dirty = false;
                        app.cust_form.dirty = false;
                        app.nav_stack.pop();
                    }
                    render_full(&st);
                }
                "ask-delete-record" => {
                    let id = btn.get_attribute("data-id").unwrap_or_default();
                    st.borrow_mut().confirm_dialog = Some(ConfirmDialog::DeleteRecord(id));
                    push_browser_history_if_web();
                    render_full(&st);
                }
                "confirm-delete-record" => {
                    let rid = btn.get_attribute("data-id").unwrap_or_default();
                    let st_async = st.clone();
                    spawn_local(async move {
                        match api_delete_record(&rid).await {
                            Ok(boot) => {
                                {
                                    let mut app = st_async.borrow_mut();
                                    app.vault = boot.vault;
                                    app.webdav = boot.webdav;
                                    app.confirm_dialog = None;
                                    if matches!(
                                        app.nav_stack.last(),
                                        Some(SubPage::RecordDetail(ref x)) if x == &rid
                                    ) {
                                        app.nav_stack.pop();
                                    }
                                }
                                render_full(&st_async);
                                let msg = if st_async.borrow().settings.trash_enabled {
                                    "已移入回收站"
                                } else {
                                    "已删除维修记录"
                                };
                                show_toast(msg, false);
                                trigger_background_auto_sync(&st_async);
                            }
                            Err(e) => show_toast(&e, true),
                        }
                    });
                }
                "ask-delete-customer" => {
                    let cid = btn.get_attribute("data-cid").unwrap_or_default();
                    st.borrow_mut().confirm_dialog = Some(ConfirmDialog::DeleteCustomer(cid));
                    push_browser_history_if_web();
                    render_full(&st);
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
                                    app.confirm_dialog = None;
                                    if matches!(
                                        app.nav_stack.last(),
                                        Some(SubPage::CustomerDetail(ref x)) if x == &cid
                                    ) {
                                        app.nav_stack.pop();
                                    }
                                }
                                render_full(&st_async);
                                let msg = if st_async.borrow().settings.trash_enabled {
                                    "客户已移入回收站"
                                } else {
                                    "客户档案已删除"
                                };
                                show_toast(msg, false);
                                trigger_background_auto_sync(&st_async);
                            }
                            Err(e) => show_toast(&e, true),
                        }
                    });
                }
                "ask-settle-customer" => {
                    ev.stop_propagation();
                    let cid = btn.get_attribute("data-cid").unwrap_or_default();
                    st.borrow_mut().confirm_dialog = Some(ConfirmDialog::SettleCustomer(cid));
                    push_browser_history_if_web();
                    render_full(&st);
                }
                "confirm-settle-customer" => {
                    let cid = btn.get_attribute("data-cid").unwrap_or_default();
                    let st_async = st.clone();
                    spawn_local(async move {
                        match api_settle_customer_unpaid(&cid).await {
                            Ok(boot) => {
                                {
                                    let mut app = st_async.borrow_mut();
                                    app.vault = boot.vault;
                                    app.webdav = boot.webdav;
                                    app.confirm_dialog = None;
                                }
                                render_full(&st_async);
                                show_toast("已将该客户待结账单全部结清", false);
                                trigger_background_auto_sync(&st_async);
                            }
                            Err(e) => show_toast(&e, true),
                        }
                    });
                }
                "ask-restore-backup" => {
                    let fname = btn.get_attribute("data-file").unwrap_or_default();
                    st.borrow_mut().confirm_dialog = Some(ConfirmDialog::RestoreCloudBackup(fname));
                    push_browser_history_if_web();
                    render_full(&st);
                }
                "confirm-restore-backup" => {
                    let fname = btn.get_attribute("data-file").unwrap_or_default();
                    st.borrow_mut().confirm_dialog = None;
                    render_full(&st);
                    show_toast("正在从云端备份恢复...", false);
                    let st_async = st.clone();
                    spawn_local(async move {
                        match api_restore_webdav_backup(&fname).await {
                            Ok(rep) => {
                                if let Ok(boot) = api_bootstrap().await {
                                    let mut app = st_async.borrow_mut();
                                    app.vault = boot.vault;
                                    app.webdav = boot.webdav;
                                }
                                render_full(&st_async);
                                show_toast(&rep.message, false);
                            }
                            Err(e) => show_toast(&e, true),
                        }
                    });
                }
                "ask-seed-demo" => {
                    st.borrow_mut().confirm_dialog = Some(ConfirmDialog::SeedDemo);
                    push_browser_history_if_web();
                    render_full(&st);
                }
                "confirm-seed-demo" => {
                    let st_async = st.clone();
                    spawn_local(async move {
                        match api_seed_demo().await {
                            Ok(boot) => {
                                {
                                    let mut app = st_async.borrow_mut();
                                    app.vault = boot.vault;
                                    app.webdav = boot.webdav;
                                    app.confirm_dialog = None;
                                    app.nav_stack.clear();
                                    app.root_tab = RootTab::Records;
                                }
                                render_full(&st_async);
                                show_toast("已导入示例客户与维修记录", false);
                                trigger_background_auto_sync(&st_async);
                            }
                            Err(e) => show_toast(&e, true),
                        }
                    });
                }
                "restore-record" => {
                    let rid = btn.get_attribute("data-id").unwrap_or_default();
                    let st_async = st.clone();
                    spawn_local(async move {
                        match api_restore_record(&rid).await {
                            Ok(boot) => {
                                {
                                    let mut app = st_async.borrow_mut();
                                    app.vault = boot.vault;
                                    app.webdav = boot.webdav;
                                }
                                render_full(&st_async);
                                show_toast("已恢复维修记录", false);
                                trigger_background_auto_sync(&st_async);
                            }
                            Err(e) => show_toast(&e, true),
                        }
                    });
                }
                "restore-customer" => {
                    let cid = btn.get_attribute("data-cid").unwrap_or_default();
                    let st_async = st.clone();
                    spawn_local(async move {
                        match api_restore_customer(&cid).await {
                            Ok(boot) => {
                                {
                                    let mut app = st_async.borrow_mut();
                                    app.vault = boot.vault;
                                    app.webdav = boot.webdav;
                                }
                                render_full(&st_async);
                                show_toast("已恢复客户档案", false);
                                trigger_background_auto_sync(&st_async);
                            }
                            Err(e) => show_toast(&e, true),
                        }
                    });
                }
                "ask-perm-del-record" => {
                    let id = btn.get_attribute("data-id").unwrap_or_default();
                    st.borrow_mut().confirm_dialog = Some(ConfirmDialog::PermanentDeleteRecord(id));
                    push_browser_history_if_web();
                    render_full(&st);
                }
                "confirm-perm-del-record" => {
                    let id = btn.get_attribute("data-id").unwrap_or_default();
                    let st_async = st.clone();
                    spawn_local(async move {
                        match api_permanent_delete_record(&id).await {
                            Ok(boot) => {
                                {
                                    let mut app = st_async.borrow_mut();
                                    app.vault = boot.vault;
                                    app.webdav = boot.webdav;
                                    app.confirm_dialog = None;
                                }
                                render_full(&st_async);
                                show_toast("已彻底删除该记录", false);
                                trigger_background_auto_sync(&st_async);
                            }
                            Err(e) => show_toast(&e, true),
                        }
                    });
                }
                "ask-perm-del-customer" => {
                    let cid = btn.get_attribute("data-cid").unwrap_or_default();
                    st.borrow_mut().confirm_dialog =
                        Some(ConfirmDialog::PermanentDeleteCustomer(cid));
                    push_browser_history_if_web();
                    render_full(&st);
                }
                "confirm-perm-del-customer" => {
                    let cid = btn.get_attribute("data-cid").unwrap_or_default();
                    let st_async = st.clone();
                    spawn_local(async move {
                        match api_permanent_delete_customer(&cid).await {
                            Ok(boot) => {
                                {
                                    let mut app = st_async.borrow_mut();
                                    app.vault = boot.vault;
                                    app.webdav = boot.webdav;
                                    app.confirm_dialog = None;
                                }
                                render_full(&st_async);
                                show_toast("已彻底删除该客户", false);
                                trigger_background_auto_sync(&st_async);
                            }
                            Err(e) => show_toast(&e, true),
                        }
                    });
                }
                "ask-empty-trash" => {
                    st.borrow_mut().confirm_dialog = Some(ConfirmDialog::EmptyTrash);
                    push_browser_history_if_web();
                    render_full(&st);
                }
                "confirm-empty-trash" => {
                    let st_async = st.clone();
                    spawn_local(async move {
                        match api_empty_trash().await {
                            Ok(boot) => {
                                {
                                    let mut app = st_async.borrow_mut();
                                    app.vault = boot.vault;
                                    app.webdav = boot.webdav;
                                    app.confirm_dialog = None;
                                }
                                render_full(&st_async);
                                show_toast("已清空回收站", false);
                                trigger_background_auto_sync(&st_async);
                            }
                            Err(e) => show_toast(&e, true),
                        }
                    });
                }
                "ask-clear-all" => {
                    st.borrow_mut().confirm_dialog = Some(ConfirmDialog::ClearAllData);
                    push_browser_history_if_web();
                    render_full(&st);
                }
                "confirm-clear-all" => {
                    let st_async = st.clone();
                    spawn_local(async move {
                        match api_clear_all_data().await {
                            Ok(boot) => {
                                {
                                    let mut app = st_async.borrow_mut();
                                    app.vault = boot.vault;
                                    app.confirm_dialog = None;
                                }
                                render_full(&st_async);
                                show_toast("已清空本地数据", false);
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

    // 4.5 绑定自研日历左右滑动切换月份手势（兼容移动端触屏滑动与电脑端鼠标拖拽）
    {
        let swipe_start: Rc<RefCell<Option<(f64, f64)>>> = Rc::new(RefCell::new(None));

        let st_ts = state.clone();
        let sw_ts = swipe_start.clone();
        let on_touch_start = Closure::<dyn FnMut(TouchEvent)>::new(move |ev: TouchEvent| {
            let app = st_ts.borrow();
            if !app.date_picker.open || app.date_picker.ym_grid_open {
                return;
            }
            if let Some(target) = ev.target().and_then(|t| t.dyn_into::<Element>().ok()) {
                if target.closest("#dp-swipe-area").ok().flatten().is_some() {
                    if let Some(touch) = ev.touches().item(0) {
                        *sw_ts.borrow_mut() =
                            Some((touch.client_x() as f64, touch.client_y() as f64));
                    }
                }
            }
        });
        let _ = root
            .add_event_listener_with_callback("touchstart", on_touch_start.as_ref().unchecked_ref());
        on_touch_start.forget();

        let st_te = state.clone();
        let sw_te = swipe_start.clone();
        let on_touch_end = Closure::<dyn FnMut(TouchEvent)>::new(move |ev: TouchEvent| {
            let Some((sx, sy)) = sw_te.borrow_mut().take() else {
                return;
            };
            let Some(touch) = ev.changed_touches().item(0) else {
                return;
            };
            let dx = touch.client_x() as f64 - sx;
            let dy = touch.client_y() as f64 - sy;
            if dx.abs() >= 42.0 && dx.abs() > dy.abs() * 1.15 {
                let delta = if dx < 0.0 { 1 } else { -1 };
                {
                    let mut app = st_te.borrow_mut();
                    if app.date_picker.open && !app.date_picker.ym_grid_open {
                        app.date_picker.step_month(delta);
                    }
                }
                render_full(&st_te);
            }
        });
        let _ =
            root.add_event_listener_with_callback("touchend", on_touch_end.as_ref().unchecked_ref());
        on_touch_end.forget();

        // 桌面端鼠标水平拖拽切月支持
        let drag_start: Rc<RefCell<Option<(f64, f64)>>> = Rc::new(RefCell::new(None));
        let st_md = state.clone();
        let dr_md = drag_start.clone();
        let on_mouse_down = Closure::<dyn FnMut(MouseEvent)>::new(move |ev: MouseEvent| {
            let app = st_md.borrow();
            if !app.date_picker.open || app.date_picker.ym_grid_open {
                return;
            }
            if let Some(target) = ev.target().and_then(|t| t.dyn_into::<Element>().ok()) {
                if target.closest("#dp-swipe-area").ok().flatten().is_some() {
                    *dr_md.borrow_mut() = Some((ev.client_x() as f64, ev.client_y() as f64));
                }
            }
        });
        let _ = root
            .add_event_listener_with_callback("mousedown", on_mouse_down.as_ref().unchecked_ref());
        on_mouse_down.forget();

        let st_mu = state.clone();
        let dr_mu = drag_start.clone();
        let on_mouse_up = Closure::<dyn FnMut(MouseEvent)>::new(move |ev: MouseEvent| {
            let Some((sx, sy)) = dr_mu.borrow_mut().take() else {
                return;
            };
            let dx = ev.client_x() as f64 - sx;
            let dy = ev.client_y() as f64 - sy;
            if dx.abs() >= 48.0 && dx.abs() > dy.abs() * 1.2 {
                let delta = if dx < 0.0 { 1 } else { -1 };
                {
                    let mut app = st_mu.borrow_mut();
                    if app.date_picker.open && !app.date_picker.ym_grid_open {
                        app.date_picker.step_month(delta);
                    }
                }
                render_full(&st_mu);
            }
        });
        let _ =
            root.add_event_listener_with_callback("mouseup", on_mouse_up.as_ref().unchecked_ref());
        on_mouse_up.forget();
    }

    // 5. 启动加载本地快照，并在开启自动同步时自动执行一次静默同步
    let st_boot = state.clone();
    spawn_local(async move {
        if let Ok(boot) = api_bootstrap().await {
            {
                let mut app = st_boot.borrow_mut();
                app.vault = boot.vault;
                app.webdav = boot.webdav;
                app.settings = boot.settings;
            }
            render_full(&st_boot);
            trigger_background_auto_sync(&st_boot);
        }
    });
}
