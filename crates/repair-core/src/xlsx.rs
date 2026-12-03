//! 纯 Rust 手写 OOXML (.xlsx) 生成器。
//!
//! 使用 ZIP **STORE（无压缩）** 模式打包最小工作簿，不依赖任何第三方 crate，
//! 可在 `wasm32`（安卓 App 前端）与原生端（桌面/服务器）同时编译，导出真正的 Excel 文件。
//!
//! 导出样式：标题居中加粗、表头灰底加粗带边框、数据带细边框、金额右对齐并保留两位小数、
//! 小计/总计行浅色底纹加粗，符合正式对账单/报价单观感。

use std::sync::OnceLock;

use crate::models::{QuoteItem, RepairRecord};

// ============================ 基础数据模型 ============================

/// 单元格：按语义区分为不同样式（标题 / 表头 / 数据 / 金额 / 小计总计）
pub enum CellValue {
    Title(String),
    SubTitle(String),
    Header(String),
    Text(String),
    Money(f64),
    SubtotalLabel(String),
    SubtotalMoney(f64),
}

/// 一个工作表：名称 + 二维单元格 + 可选列宽 + 合并区域
pub struct Sheet {
    pub name: String,
    pub rows: Vec<Vec<CellValue>>,
    pub col_widths: Vec<f64>,
    pub merges: Vec<String>,
}

// ============================ ZIP STORE 封装 ============================

struct ZipEntry {
    name: String,
    data: Vec<u8>,
    crc: u32,
}

fn crc32(data: &[u8]) -> u32 {
    static TABLE: OnceLock<[u32; 256]> = OnceLock::new();
    let table = TABLE.get_or_init(|| {
        let mut t = [0u32; 256];
        let mut i = 0usize;
        while i < 256 {
            let mut c = i as u32;
            let mut k = 0;
            while k < 8 {
                c = if c & 1 != 0 { 0xEDB88320 ^ (c >> 1) } else { c >> 1 };
                k += 1;
            }
            t[i] = c;
            i += 1;
        }
        t
    });
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc = table[((crc ^ b as u32) & 0xFF) as usize] ^ (crc >> 8);
    }
    crc ^ 0xFFFF_FFFF
}

fn le_u16(v: u16, out: &mut Vec<u8>) {
    out.extend_from_slice(&v.to_le_bytes());
}
fn le_u32(v: u32, out: &mut Vec<u8>) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn build_zip(entries: &[ZipEntry]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut offsets: Vec<u32> = Vec::with_capacity(entries.len());

    for e in entries {
        offsets.push(out.len() as u32);
        le_u32(0x0403_4B50, &mut out);
        le_u16(20, &mut out);
        le_u16(0, &mut out);
        le_u16(0, &mut out); // STORE
        le_u16(0, &mut out);
        le_u16(0, &mut out);
        le_u32(e.crc, &mut out);
        le_u32(e.data.len() as u32, &mut out);
        le_u32(e.data.len() as u32, &mut out);
        le_u16(e.name.len() as u16, &mut out);
        le_u16(0, &mut out);
        out.extend_from_slice(e.name.as_bytes());
        out.extend_from_slice(&e.data);
    }

    let cd_start = out.len() as u32;
    for (i, e) in entries.iter().enumerate() {
        le_u32(0x0201_4B50, &mut out);
        le_u16(20, &mut out);
        le_u16(20, &mut out);
        le_u16(0, &mut out);
        le_u16(0, &mut out);
        le_u16(0, &mut out);
        le_u16(0, &mut out);
        le_u32(e.crc, &mut out);
        le_u32(e.data.len() as u32, &mut out);
        le_u32(e.data.len() as u32, &mut out);
        le_u16(e.name.len() as u16, &mut out);
        le_u16(0, &mut out);
        le_u16(0, &mut out);
        le_u16(0, &mut out);
        le_u16(0, &mut out);
        le_u32(0, &mut out);
        le_u32(offsets[i], &mut out);
        out.extend_from_slice(e.name.as_bytes());
    }

    let cd_size = out.len() as u32 - cd_start;
    le_u32(0x0605_4B50, &mut out);
    le_u16(0, &mut out);
    le_u16(0, &mut out);
    le_u16(entries.len() as u16, &mut out);
    le_u16(entries.len() as u16, &mut out);
    le_u32(cd_size, &mut out);
    le_u32(cd_start, &mut out);
    le_u16(0, &mut out);

    out
}

// ============================ XML 工具 ============================

fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(c),
        }
    }
    out
}

fn fmt_num(v: f64) -> String {
    if v == v.trunc() && v.abs() < 1e15 {
        format!("{}", v as i64)
    } else {
        format!("{}", v)
    }
}

fn col_letter(idx: usize) -> String {
    let mut n = idx;
    let mut s = Vec::new();
    loop {
        s.push((b'A' + (n % 26) as u8) as char);
        n = n / 26;
        if n == 0 {
            break;
        }
        n -= 1;
    }
    s.iter().rev().collect()
}

fn render_cell(cell: &CellValue, col: usize, row: usize) -> String {
    let r = format!("{}{}", col_letter(col), row + 1);
    match cell {
        CellValue::Title(t) => format!(
            r#"<c r="{}" s="2" t="inlineStr"><is><t>{}</t></is></c>"#,
            r,
            xml_escape(t)
        ),
        CellValue::SubTitle(t) => format!(
            r#"<c r="{}" s="0" t="inlineStr"><is><t>{}</t></is></c>"#,
            r,
            xml_escape(t)
        ),
        CellValue::Header(t) => format!(
            r#"<c r="{}" s="3" t="inlineStr"><is><t>{}</t></is></c>"#,
            r,
            xml_escape(t)
        ),
        CellValue::Text(t) => format!(
            r#"<c r="{}" s="4" t="inlineStr"><is><t>{}</t></is></c>"#,
            r,
            xml_escape(t)
        ),
        CellValue::Money(v) => format!(r#"<c r="{}" s="5"><v>{}</v></c>"#, r, fmt_num(*v)),
        CellValue::SubtotalLabel(t) => format!(
            r#"<c r="{}" s="6" t="inlineStr"><is><t>{}</t></is></c>"#,
            r,
            xml_escape(t)
        ),
        CellValue::SubtotalMoney(v) => format!(r#"<c r="{}" s="7"><v>{}</v></c>"#, r, fmt_num(*v)),
    }
}

const STYLES_XML: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
<numFmts count="1"><numFmt numFmtId="164" formatCode="0.00"/></numFmts>
<fonts count="3"><font><sz val="11"/><name val="微软雅黑"/></font><font><b/><sz val="14"/><name val="微软雅黑"/></font><font><b/><sz val="11"/><name val="微软雅黑"/></font></fonts>
<fills count="3"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="solid"><fgColor rgb="FFF0F2F5"/></patternFill></fill><fill><patternFill patternType="solid"><fgColor rgb="FFE8EEF7"/></patternFill></fill></fills>
<borders count="2"><border><left/><right/><top/><bottom/><diagonal/></border><border><left style="thin"><color rgb="FFB9BEC6"/></left><right style="thin"><color rgb="FFB9BEC6"/></right><top style="thin"><color rgb="FFB9BEC6"/></top><bottom style="thin"><color rgb="FFB9BEC6"/></bottom><diagonal/></border></borders>
<cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs>
<cellXfs count="8">
<xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/>
<xf numFmtId="164" fontId="0" fillId="0" borderId="0" xfId="0" applyNumberFormat="1" applyAlignment="1"><alignment horizontal="right" vertical="center"/></xf>
<xf numFmtId="0" fontId="1" fillId="0" borderId="0" xfId="0" applyFont="1" applyAlignment="1"><alignment horizontal="center" vertical="center"/></xf>
<xf numFmtId="0" fontId="2" fillId="1" borderId="1" xfId="0" applyFont="1" applyFill="1" applyBorder="1" applyAlignment="1"><alignment horizontal="center" vertical="center"/></xf>
<xf numFmtId="0" fontId="0" fillId="0" borderId="1" xfId="0" applyBorder="1"/>
<xf numFmtId="164" fontId="0" fillId="0" borderId="1" xfId="0" applyNumberFormat="1" applyBorder="1" applyAlignment="1"><alignment horizontal="right" vertical="center"/></xf>
<xf numFmtId="0" fontId="2" fillId="2" borderId="1" xfId="0" applyFont="1" applyFill="1" applyBorder="1"/>
<xf numFmtId="164" fontId="2" fillId="2" borderId="1" xfId="0" applyNumberFormat="1" applyFont="1" applyFill="1" applyBorder="1" applyAlignment="1"><alignment horizontal="right" vertical="center"/></xf>
</cellXfs>
</styleSheet>"#;

fn render_sheet_xml(sheet: &Sheet) -> String {
    let mut cols = String::new();
    if !sheet.col_widths.is_empty() {
        cols.push_str("<cols>");
        for (i, w) in sheet.col_widths.iter().enumerate() {
            cols.push_str(&format!(
                r#"<col min="{}" max="{}" width="{}" customWidth="1"/>"#,
                i + 1,
                i + 1,
                fmt_num(*w)
            ));
        }
        cols.push_str("</cols>");
    }

    let mut rows_xml = String::new();
    for (ri, row) in sheet.rows.iter().enumerate() {
        rows_xml.push_str(&format!(r#"<row r="{}">"#, ri + 1));
        for (ci, cell) in row.iter().enumerate() {
            rows_xml.push_str(&render_cell(cell, ci, ri));
        }
        rows_xml.push_str("</row>");
    }

    let mut merges = String::new();
    if !sheet.merges.is_empty() {
        merges.push_str(&format!(r#"<mergeCells count="{}">"#, sheet.merges.len()));
        for m in &sheet.merges {
            merges.push_str(&format!(r#"<mergeCell ref="{}"/>"#, m));
        }
        merges.push_str("</mergeCells>");
    }

    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">{}{}{}</worksheet>"#,
        cols,
        format!("<sheetData>{}</sheetData>", rows_xml),
        merges
    )
}

fn render_workbook_xml(sheet_count: usize) -> String {
    let mut sheets = String::new();
    for i in 0..sheet_count {
        sheets.push_str(&format!(
            r#"<sheet name="Sheet{}" sheetId="{}" r:id="rId{}"/>"#,
            i + 1,
            i + 1,
            i + 1
        ));
    }
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets>{}</sheets></workbook>"#,
        sheets
    )
}

fn render_workbook_rels_xml(sheet_count: usize) -> String {
    let mut rels = String::from(
        r#"<Relationship Id="rId_styles" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>"#,
    );
    for i in 0..sheet_count {
        rels.push_str(&format!(
            r#"<Relationship Id="rId{}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet{}.xml"/>"#,
            i + 1,
            i + 1
        ));
    }
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{}</Relationships>"#,
        rels
    )
}

fn render_content_types_xml(sheet_count: usize) -> String {
    let mut overrides = String::new();
    for i in 0..sheet_count {
        overrides.push_str(&format!(
            r#"<Override PartName="/xl/worksheets/sheet{}.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>"#,
            i + 1
        ));
    }
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/><Override PartName="/xl/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml"/>{}</Types>"#,
        overrides
    )
}

const RELS_XML: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#;

/// 将一个或多个工作表打包为完整的 `.xlsx` 字节流
pub fn build_xlsx(sheets: &[Sheet]) -> Vec<u8> {
    let n = sheets.len();
    let mut entries: Vec<ZipEntry> = Vec::new();

    let ct = render_content_types_xml(n);
    entries.push(ZipEntry {
        name: "[Content_Types].xml".to_string(),
        crc: crc32(ct.as_bytes()),
        data: ct.into_bytes(),
    });
    entries.push(ZipEntry {
        name: "_rels/.rels".to_string(),
        crc: crc32(RELS_XML.as_bytes()),
        data: RELS_XML.as_bytes().to_vec(),
    });
    entries.push(ZipEntry {
        name: "xl/workbook.xml".to_string(),
        crc: crc32(render_workbook_xml(n).as_bytes()),
        data: render_workbook_xml(n).into_bytes(),
    });
    entries.push(ZipEntry {
        name: "xl/_rels/workbook.xml.rels".to_string(),
        crc: crc32(render_workbook_rels_xml(n).as_bytes()),
        data: render_workbook_rels_xml(n).into_bytes(),
    });
    entries.push(ZipEntry {
        name: "xl/styles.xml".to_string(),
        crc: crc32(STYLES_XML.as_bytes()),
        data: STYLES_XML.as_bytes().to_vec(),
    });
    for (i, sheet) in sheets.iter().enumerate() {
        let xml = render_sheet_xml(sheet);
        entries.push(ZipEntry {
            name: format!("xl/worksheets/sheet{}.xml", i + 1),
            crc: crc32(xml.as_bytes()),
            data: xml.into_bytes(),
        });
    }

    build_zip(&entries)
}

// ============================ 高层业务封装 ============================

fn parse_money(s: &str) -> Option<f64> {
    let t = s.trim().trim_start_matches('¥').trim_start_matches('￥');
    if t.is_empty() {
        return None;
    }
    let cleaned = t.replace(',', "");
    cleaned.parse::<f64>().ok()
}

fn format_month_label(ym: &str) -> String {
    if ym.len() >= 7 && ym.as_bytes()[4] == b'-' {
        let y = &ym[0..4];
        let m = &ym[5..7];
        format!("{}年{}月", y, m.trim_start_matches('0'))
    } else {
        ym.to_string()
    }
}

/// 生成「维修月度结算表」：按月分组展示明细，每月末尾汇总当月金额，末尾总计。
#[allow(clippy::too_many_arguments)]
pub fn build_monthly_settlement_xlsx(
    title: &str,
    shop_name: &str,
    col_date: &str,
    col_customer: &str,
    col_content: &str,
    col_amount: &str,
    col_note: &str,
    show_subtotal: bool,
    show_total: bool,
    records: &[RepairRecord],
) -> Vec<u8> {
    let title = if title.trim().is_empty() {
        "维修月度结算表".to_string()
    } else {
        title.trim().to_string()
    };

    let mut rows: Vec<Vec<CellValue>> = Vec::new();
    let mut merges: Vec<String> = Vec::new();
    let col_count = 5;

    rows.push(vec![CellValue::Title(title.clone())]);
    merges.push(format!("A1:{}1", col_letter(col_count - 1)));

    let mut sub_title = String::new();
    if !shop_name.trim().is_empty() {
        sub_title.push_str(&format!("服务方：{}", shop_name.trim()));
    }
    if !sub_title.is_empty() {
        rows.push(vec![CellValue::SubTitle(sub_title)]);
        merges.push(format!("A2:{}2", col_letter(col_count - 1)));
    }

    rows.push(vec![
        CellValue::Header(col_date.to_string()),
        CellValue::Header(col_customer.to_string()),
        CellValue::Header(col_content.to_string()),
        CellValue::Header(col_amount.to_string()),
        CellValue::Header(col_note.to_string()),
    ]);

    let mut active: Vec<&RepairRecord> = records.iter().filter(|r| !r.is_deleted()).collect();
    active.sort_by(|a, b| a.repair_date.cmp(&b.repair_date).then_with(|| a.id.cmp(&b.id)));

    let mut total_cents = 0i64;

    let mut months: Vec<String> = Vec::new();
    for r in &active {
        let m = if r.repair_date.len() >= 7 {
            r.repair_date[..7].to_string()
        } else {
            "未分组".to_string()
        };
        if !months.contains(&m) {
            months.push(m);
        }
    }

    for m in months {
        let mut m_cents = 0i64;
        for r in active.iter().filter(|r| r.repair_date.starts_with(&m)) {
            m_cents += r.unit_price_cents;
            let cust = if r.company_name.trim().is_empty() {
                r.customer_name.clone()
            } else if r.customer_name.trim().is_empty() {
                r.company_name.clone()
            } else {
                format!("{} {}", r.company_name.trim(), r.customer_name.trim())
            };
            rows.push(vec![
                CellValue::Text(r.repair_date.clone()),
                CellValue::Text(cust),
                CellValue::Text(r.repair_content.clone()),
                CellValue::Money(r.unit_price_cents as f64 / 100.0),
                CellValue::Text(r.notes.clone()),
            ]);
        }
        if show_subtotal {
            let month_label = format_month_label(&m);
            let merge_start = rows.len() + 1;
            rows.push(vec![
                CellValue::SubtotalLabel(format!("{} 合计", month_label)),
                CellValue::SubtotalLabel(String::new()),
                CellValue::SubtotalLabel(String::new()),
                CellValue::SubtotalMoney(m_cents as f64 / 100.0),
                CellValue::SubtotalLabel(String::new()),
            ]);
            let merge_end = rows.len();
            merges.push(format!("A{}:C{}", merge_start, merge_end));
        }
        total_cents += m_cents;
    }

    if show_total && !active.is_empty() {
        let merge_start = rows.len() + 1;
        rows.push(vec![
            CellValue::SubtotalLabel("总计".to_string()),
            CellValue::SubtotalLabel(String::new()),
            CellValue::SubtotalLabel(String::new()),
            CellValue::SubtotalMoney(total_cents as f64 / 100.0),
            CellValue::SubtotalLabel(String::new()),
        ]);
        let merge_end = rows.len();
        merges.push(format!("A{}:C{}", merge_start, merge_end));
    }

    let sheet = Sheet {
        name: "月度结算".to_string(),
        rows,
        col_widths: vec![13.0, 22.0, 40.0, 13.0, 20.0],
        merges,
    };
    build_xlsx(&[sheet])
}

/// 生成「维修报价表」：产品/维修项目、价格、备注，末尾价格合计。
pub fn build_quote_xlsx(
    title: &str,
    shop_name: &str,
    col_item: &str,
    col_price: &str,
    col_note: &str,
    items: &[QuoteItem],
) -> Vec<u8> {
    let title = if title.trim().is_empty() {
        "维修报价表".to_string()
    } else {
        title.trim().to_string()
    };

    let mut rows: Vec<Vec<CellValue>> = Vec::new();
    let mut merges: Vec<String> = Vec::new();
    let col_count = 3;

    rows.push(vec![CellValue::Title(title.clone())]);
    merges.push(format!("A1:{}1", col_letter(col_count - 1)));

    let mut sub_title = String::new();
    if !shop_name.trim().is_empty() {
        sub_title.push_str(&format!("服务方：{}", shop_name.trim()));
    }
    if !sub_title.is_empty() {
        rows.push(vec![CellValue::SubTitle(sub_title)]);
        merges.push(format!("A2:{}2", col_letter(col_count - 1)));
    }

    rows.push(vec![
        CellValue::Header(col_item.to_string()),
        CellValue::Header(col_price.to_string()),
        CellValue::Header(col_note.to_string()),
    ]);

    let mut total: f64 = 0.0;
    let mut has_total = false;
    for it in items {
        if it.item.trim().is_empty() && it.price_text.trim().is_empty() && it.notes.trim().is_empty()
        {
            continue;
        }
        let price_cell = match parse_money(&it.price_text) {
            Some(v) => {
                has_total = true;
                total += v;
                CellValue::Money(v)
            }
            None => CellValue::Text(it.price_text.clone()),
        };
        rows.push(vec![
            CellValue::Text(it.item.clone()),
            price_cell,
            CellValue::Text(it.notes.clone()),
        ]);
    }

    if has_total {
        rows.push(vec![
            CellValue::SubtotalLabel("合计".to_string()),
            CellValue::SubtotalMoney(total),
            CellValue::SubtotalLabel(String::new()),
        ]);
    }

    let sheet = Sheet {
        name: "报价表".to_string(),
        rows,
        col_widths: vec![40.0, 14.0, 24.0],
        merges,
    };
    build_xlsx(&[sheet])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{CustomerType, PaymentStatus};

    fn sample_record() -> RepairRecord {
        RepairRecord {
            id: "r1".into(),
            customer_id: "c1".into(),
            customer_type: CustomerType::Company,
            customer_name: "王工".into(),
            customer_phone: "13800138000".into(),
            company_name: "星辰科技".into(),
            room_number: "302".into(),
            repair_date: "2026-12-01".into(),
            repair_content: "空调检修".into(),
            unit_price_cents: 12000,
            unit_price: 120.0,
            notes: "月结".into(),
            payment_status: PaymentStatus::Unpaid,
            created_at: 1,
            updated_at: 1,
            deleted_at: None,
            purged: false,
        }
    }

    #[test]
    fn test_xlsx_zip_structure() {
        let sheet = Sheet {
            name: "测试".to_string(),
            rows: vec![vec![CellValue::Title("标题".to_string())]],
            col_widths: vec![10.0],
            merges: vec!["A1:A1".to_string()],
        };
        let bytes = build_xlsx(&[sheet]);
        assert!(bytes.len() > 100);
        assert_eq!(&bytes[0..4], &[0x50, 0x4B, 0x03, 0x04]);
    }

    #[test]
    fn test_monthly_and_quote_xlsx() {
        let monthly = build_monthly_settlement_xlsx(
            "结算表",
            "维修店",
            "维修日期",
            "客户名称",
            "维修项目",
            "金额(元)",
            "备注",
            true,
            true,
            &[sample_record()],
        );
        assert!(monthly.len() > 100);
        assert_eq!(&monthly[0..4], &[0x50, 0x4B, 0x03, 0x04]);

        let quote = build_quote_xlsx(
            "报价表",
            "维修店",
            "产品名称 / 维修项目",
            "价格",
            "备注",
            &[QuoteItem {
                item: "修空调".into(),
                price_text: "120".into(),
                notes: String::new(),
            }],
        );
        assert!(quote.len() > 100);
        assert_eq!(&quote[0..4], &[0x50, 0x4B, 0x03, 0x04]);
    }
}
