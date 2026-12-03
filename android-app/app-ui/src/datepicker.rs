//! 自研 Material Design 3 快捷日历选择器（替代难用的安卓系统原生 `<input type="date">`）

use repair_core::models::{
    days_in_month, format_ymd_cn_full, parse_ymd, weekday_monday_zero,
};

use crate::icons::icon;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DatePickerTarget {
    #[default]
    RecordForm,
    FilterExact,
    FilterFrom,
    FilterTo,
    StatsFrom,
    StatsTo,
    MonthlyFrom,
    MonthlyTo,
}

impl DatePickerTarget {
    pub fn title(&self) -> &'static str {
        match self {
            DatePickerTarget::RecordForm => "选择维修日期",
            DatePickerTarget::FilterExact => "选择指定日期",
            DatePickerTarget::FilterFrom => "选择起始日期",
            DatePickerTarget::FilterTo => "选择结束日期",
            DatePickerTarget::StatsFrom => "对账起始日期",
            DatePickerTarget::StatsTo => "对账结束日期",
            DatePickerTarget::MonthlyFrom => "结算起始日期",
            DatePickerTarget::MonthlyTo => "结算结束日期",
        }
    }

    pub fn allow_clear(&self) -> bool {
        !matches!(self, DatePickerTarget::RecordForm)
    }
}

#[derive(Debug, Clone)]
pub struct DatePickerState {
    pub open: bool,
    pub target: DatePickerTarget,
    pub selected_ymd: String,
    pub view_year: i32,
    pub view_month: u32,
    pub ym_grid_open: bool,
    /// 切换月份时的滑动方向动画标记：-1 向右滑(上月)，1 向左滑(下月)，0 无
    pub slide_dir: i8,
}

impl Default for DatePickerState {
    fn default() -> Self {
        Self {
            open: false,
            target: DatePickerTarget::RecordForm,
            selected_ymd: String::new(),
            view_year: 2026,
            view_month: 12,
            ym_grid_open: false,
            slide_dir: 0,
        }
    }
}

impl DatePickerState {
    pub fn open_for(&mut self, target: DatePickerTarget, current_ymd: &str, today_ymd: &str) {
        self.open = true;
        self.target = target;
        self.selected_ymd = current_ymd.trim().to_string();
        self.ym_grid_open = false;
        self.slide_dir = 0;

        let anchor = if !self.selected_ymd.is_empty() {
            self.selected_ymd.as_str()
        } else {
            today_ymd
        };
        if let Some((y, m, _)) = parse_ymd(anchor) {
            self.view_year = y;
            self.view_month = m;
        } else if let Some((y, m, _)) = parse_ymd(today_ymd) {
            self.view_year = y;
            self.view_month = m;
        }
    }

    pub fn step_month(&mut self, delta: i32) {
        let mut total_m = self.view_year * 12 + (self.view_month as i32 - 1) + delta;
        total_m = total_m.clamp(2000 * 12, 2099 * 12 + 11);
        self.view_year = total_m.div_euclid(12);
        self.view_month = (total_m.rem_euclid(12) + 1) as u32;
        self.slide_dir = if delta > 0 { 1 } else if delta < 0 { -1 } else { 0 };
    }
}

pub fn render_date_picker_modal(
    dp: &DatePickerState,
    today_ymd: &str,
    yesterday_ymd: &str,
    before_yesterday_ymd: &str,
    month_start_ymd: &str,
) -> String {
    if !dp.open {
        return String::new();
    }

    let disp_headline = if dp.selected_ymd.is_empty() {
        "未选择日期".to_string()
    } else {
        format_ymd_cn_full(&dp.selected_ymd)
    };

    let clear_btn = if dp.target.allow_clear() && !dp.selected_ymd.is_empty() {
        r#"<button type="button" class="m3-btn-text danger" data-action="dp-clear">清除日期</button>"#
    } else {
        ""
    };

    let shortcuts_html = format!(
        r#"
        <div class="m3-dp-shortcuts">
            <button type="button" class="m3-chip {s_today}" data-action="dp-pick-day" data-ymd="{today}">今天</button>
            <button type="button" class="m3-chip {s_yest}" data-action="dp-pick-day" data-ymd="{yest}">昨天</button>
            <button type="button" class="m3-chip {s_byest}" data-action="dp-pick-day" data-ymd="{byest}">前天</button>
            <button type="button" class="m3-chip {s_mstart}" data-action="dp-pick-day" data-ymd="{mstart}">本月1日</button>
        </div>
        "#,
        today = today_ymd,
        yest = yesterday_ymd,
        byest = before_yesterday_ymd,
        mstart = month_start_ymd,
        s_today = if dp.selected_ymd == today_ymd { "selected" } else { "" },
        s_yest = if dp.selected_ymd == yesterday_ymd { "selected" } else { "" },
        s_byest = if dp.selected_ymd == before_yesterday_ymd { "selected" } else { "" },
        s_mstart = if dp.selected_ymd == month_start_ymd { "selected" } else { "" },
    );

    let body_html = if dp.ym_grid_open {
        // 年月快速跳转面板
        let cur_y = parse_ymd(today_ymd).map(|(y, _, _)| y).unwrap_or(dp.view_year);
        let mut year_chips = String::new();
        let min_y = (cur_y - 4).min(dp.view_year - 1);
        let max_y = (cur_y + 1).max(dp.view_year + 1);
        for y in min_y..=max_y {
            let cls = if y == dp.view_year {
                "m3-ym-btn active"
            } else {
                "m3-ym-btn"
            };
            year_chips.push_str(&format!(
                r#"<button type="button" class="{cls}" data-action="dp-set-year" data-year="{y}">{y}年</button>"#,
            ));
        }

        let mut month_btns = String::new();
        for m in 1..=12 {
            let cls = if m == dp.view_month {
                "m3-ym-btn active"
            } else {
                "m3-ym-btn"
            };
            month_btns.push_str(&format!(
                r#"<button type="button" class="{cls}" data-action="dp-set-month" data-month="{m}">{m}月</button>"#,
            ));
        }

        format!(
            r#"
            <div class="m3-dp-ym-panel">
                <div class="m3-dp-ym-label">年份</div>
                <div class="m3-dp-year-row">{year_chips}</div>
                <div class="m3-dp-ym-label">月份</div>
                <div class="m3-dp-month-grid">{month_btns}</div>
            </div>
            "#
        )
    } else {
        // 标准周一至周日 7 列日历网格
        let y = dp.view_year;
        let m = dp.view_month;
        let first_wd = weekday_monday_zero(y, m, 1) as usize;
        let total_days = days_in_month(y, m);

        let (prev_y, prev_m) = if m == 1 { (y - 1, 12) } else { (y, m - 1) };
        let prev_total = days_in_month(prev_y, prev_m);
        let (next_y, next_m) = if m == 12 { (y + 1, 1) } else { (y, m + 1) };

        let mut cells = String::new();
        // 前导上月日期
        for idx in 0..first_wd {
            let d = prev_total - (first_wd as u32 - 1 - idx as u32);
            let ymd = format!("{:04}-{:02}-{:02}", prev_y, prev_m, d);
            cells.push_str(&format!(
                r#"<button type="button" class="m3-day-cell muted" data-action="dp-pick-day" data-ymd="{ymd}">{d}</button>"#,
            ));
        }
        // 当月日期
        for d in 1..=total_days {
            let ymd = format!("{:04}-{:02}-{:02}", y, m, d);
            let mut cls = String::from("m3-day-cell");
            if ymd == today_ymd {
                cls.push_str(" today");
            }
            if ymd == dp.selected_ymd {
                cls.push_str(" selected");
            }
            cells.push_str(&format!(
                r#"<button type="button" class="{cls}" data-action="dp-pick-day" data-ymd="{ymd}">{d}</button>"#,
            ));
        }
        // 补齐末尾下月日期（使行高稳定，不跳动）
        let used = first_wd + total_days as usize;
        let trailing = (42usize).saturating_sub(used);
        for d in 1..=trailing {
            let ymd = format!("{:04}-{:02}-{:02}", next_y, next_m, d);
            cells.push_str(&format!(
                r#"<button type="button" class="m3-day-cell muted" data-action="dp-pick-day" data-ymd="{ymd}">{d}</button>"#,
            ));
        }

        let anim_cls = match dp.slide_dir {
            1 => "slide-left",
            -1 => "slide-right",
            _ => "",
        };

        format!(
            r#"
            <div id="dp-swipe-area" class="m3-dp-swipe-area {anim_cls}">
                <div class="m3-weekdays">
                    <span>一</span><span>二</span><span>三</span><span>四</span><span>五</span><span class="wk-end">六</span><span class="wk-end">日</span>
                </div>
                <div class="m3-days-grid">
                    {cells}
                </div>
            </div>
            "#
        )
    };

    format!(
        r#"
        <div class="m3-scrim" data-action="dp-close">
            <div class="m3-dp-dialog" data-action="noop">
                <div class="m3-dp-header">
                    <span class="m3-dp-sub">{title}</span>
                    <div class="m3-dp-headline">{headline}</div>
                </div>

                {shortcuts_html}

                <div class="m3-dp-nav-bar">
                    <button type="button" class="m3-dp-ym-toggle" data-action="dp-toggle-ym">
                        <span>{vy}年 {vm}月</span>
                        {ico_more}
                    </button>
                    <div class="m3-dp-arrows">
                        <button type="button" class="m3-icon-btn sm" data-action="dp-step-month" data-delta="-1" aria-label="上个月">{ico_prev}</button>
                        <button type="button" class="m3-icon-btn sm" data-action="dp-step-month" data-delta="1" aria-label="下个月">{ico_next}</button>
                    </div>
                </div>

                {body_html}

                <div class="m3-dp-footer">
                    <div>{clear_btn}</div>
                    <div class="m3-dp-footer-right">
                        <button type="button" class="m3-btn-text" data-action="dp-close">取消</button>
                    </div>
                </div>
            </div>
        </div>
        "#,
        title = dp.target.title(),
        headline = disp_headline,
        shortcuts_html = shortcuts_html,
        vy = dp.view_year,
        vm = dp.view_month,
        ico_more = icon("expand_more"),
        ico_prev = icon("chevron_left"),
        ico_next = icon("chevron_right"),
        body_html = body_html,
        clear_btn = clear_btn,
    )
}
