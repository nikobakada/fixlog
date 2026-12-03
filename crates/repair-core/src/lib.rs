pub mod models;
pub mod query;
pub mod sync;
pub mod xlsx;

#[cfg(all(feature = "native", not(target_arch = "wasm32")))]
pub mod storage;

#[cfg(all(feature = "native", not(target_arch = "wasm32")))]
pub mod webdav;

pub use models::*;

#[cfg(test)]
mod tests {
    use super::models::*;
    use super::query::*;
    use super::sync::*;

    #[test]
    fn test_price_parsing_and_formatting() {
        assert_eq!(RepairRecord::parse_price_to_cents("150").unwrap(), 15000);
        assert_eq!(RepairRecord::parse_price_to_cents("¥88.5").unwrap(), 8850);
        assert_eq!(RepairRecord::parse_price_to_cents("1,260.80").unwrap(), 126080);

        let r = RepairRecord {
            id: "r1".into(),
            customer_id: "c1".into(),
            customer_type: CustomerType::Company,
            customer_name: "王总".into(),
            customer_phone: "13800138000".into(),
            company_name: "宏远贸易公司".into(),
            room_number: "302室".into(),
            repair_date: "2026-12-01".into(),
            repair_content: "空调加氟".into(),
            unit_price_cents: 15050,
            unit_price: 150.5,
            notes: "质保三个月".into(),
            payment_status: PaymentStatus::Paid,
            created_at: 100,
            updated_at: 100,
            deleted_at: None,
            purged: false,
        };
        assert_eq!(r.formatted_price(), "150.50");
        assert!(!r.is_modified());
    }

    #[test]
    fn test_priced_presets_backward_compat_and_trash_remaining() {
        let json = r#"{
            "content_presets": [
                "空调检修",
                {"text": "空调加氟", "price_cents": 15000}
            ]
        }"#;
        let settings: AppSettings = serde_json::from_str(json).unwrap();
        assert!(settings.trash_enabled);
        assert_eq!(settings.effective_trash_days(), 60);
        assert_eq!(settings.content_presets.len(), 2);
        assert_eq!(settings.content_presets[0].text, "空调检修");
        assert_eq!(settings.content_presets[0].price_cents, None);
        assert_eq!(settings.content_presets[1].text, "空调加氟");
        assert_eq!(
            settings.content_presets[1].formatted_price_compact().as_deref(),
            Some("150")
        );

        let del_ts = 1_000_000_000_000i64;
        assert_eq!(
            compute_trash_remaining_days(Some(del_ts), del_ts + 10 * 86_400_000, 60),
            50
        );
        assert_eq!(
            compute_trash_remaining_days(Some(del_ts), del_ts + 61 * 86_400_000, 60),
            0
        );
    }

    #[test]
    fn test_utc8_datetime_and_calendar_helpers() {
        let days = days_from_civil(2026, 12, 2);
        let utc_secs = days * 86_400 + 4 * 3600 + 51 * 60 + 59;
        let ms = utc_secs * 1000;

        assert_eq!(format_datetime_utc8(ms, true), "2026-12-02 12:51:59");
        assert_eq!(format_datetime_utc8(ms, false), "2026-12-02 12:51");
        assert_eq!(format_backup_stamp_utc8(ms), "20261202_125159");
        assert_eq!(
            parse_backup_filename_display_time("repair_backup_20261202_125159.json"),
            "2026-12-02 12:51:59"
        );
        assert_eq!(weekday_cn_short(2026, 12, 2), "周三");
        assert_eq!(format_ymd_cn_full("2026-12-02"), "2026年12月2日 周三");
        assert_eq!(days_in_month(2024, 2), 29);
        assert_eq!(days_in_month(2026, 2), 28);
    }

    #[cfg(all(feature = "native", not(target_arch = "wasm32")))]
    #[test]
    fn test_propfind_xml_parsing_multi_namespace() {
        use super::webdav::parse_propfind_entries;

        let xml = r#"<?xml version="1.0" encoding="utf-8"?>
        <d:multistatus xmlns:d="DAV:">
            <d:response>
                <d:href>/dav/FixLog/</d:href>
            </d:response>
            <d:response>
                <d:href>/dav/FixLog/repair_data.json</d:href>
                <d:propstat><d:prop><d:getcontentlength>2048</d:getcontentlength></d:prop></d:propstat>
            </d:response>
            <D:response xmlns:D="DAV:">
                <D:href>/dav/FixLog/repair_backup_20261202_100000.json</D:href>
                <D:propstat><D:prop><D:getcontentlength>1800</D:getcontentlength></D:prop></d:propstat>
            </D:response>
            <ns0:response xmlns:ns0="DAV:">
                <ns0:href>/dav/FixLog/repair_backup_20261202_123000.json</ns0:href>
                <ns0:propstat><ns0:prop><ns0:getcontentlength>1950</ns0:getcontentlength></ns0:prop></ns0:propstat>
            </ns0:response>
        </d:multistatus>"#;

        let entries = parse_propfind_entries(xml);
        assert_eq!(entries.len(), 3);
        assert!(entries
            .iter()
            .any(|(n, sz)| n == "repair_backup_20261202_123000.json" && *sz == Some(1950)));
        assert!(entries
            .iter()
            .any(|(n, sz)| n == "repair_backup_20261202_100000.json" && *sz == Some(1800)));
        assert!(entries
            .iter()
            .any(|(n, sz)| n == "repair_data.json" && *sz == Some(2048)));
    }

    #[test]
    fn test_multi_field_filtering_by_phone_name_company_and_date() {
        let records = vec![
            RepairRecord {
                id: "1".into(),
                customer_id: "c1".into(),
                customer_type: CustomerType::Company,
                customer_name: "刘经理".into(),
                customer_phone: "138-1111-2222".into(),
                company_name: "星海科技有限公司".into(),
                room_number: "501研发部".into(),
                repair_date: "2026-12-01".into(),
                repair_content: "中央空调风盘检修".into(),
                unit_price_cents: 30000,
                unit_price: 300.0,
                notes: "月结".into(),
                payment_status: PaymentStatus::Unpaid,
                created_at: 1000,
                updated_at: 1000,
                deleted_at: None,
                purged: false,
            },
            RepairRecord {
                id: "2".into(),
                customer_id: "c2".into(),
                customer_type: CustomerType::Personal,
                customer_name: "赵女士".into(),
                customer_phone: "13988887777".into(),
                company_name: "".into(),
                room_number: "3栋802".into(),
                repair_date: "2026-11-25".into(),
                repair_content: "西门子冰箱更换启动器".into(),
                unit_price_cents: 16000,
                unit_price: 160.0,
                notes: "已结清".into(),
                payment_status: PaymentStatus::Paid,
                created_at: 900,
                updated_at: 900,
                deleted_at: None,
                purged: false,
            },
        ];

        let by_phone = query_records(
            &records,
            &RecordFilter {
                phone: Some("2222".into()),
                ..Default::default()
            },
        );
        assert_eq!(by_phone.len(), 1);
        assert_eq!(by_phone[0].id, "1");

        let by_name = query_records(
            &records,
            &RecordFilter {
                customer_name: Some("赵女士".into()),
                ..Default::default()
            },
        );
        assert_eq!(by_name.len(), 1);
        assert_eq!(by_name[0].id, "2");

        let by_company = query_records(
            &records,
            &RecordFilter {
                company_name: Some("星海科技".into()),
                ..Default::default()
            },
        );
        assert_eq!(by_company.len(), 1);
        assert_eq!(by_company[0].id, "1");

        let by_date = query_records(
            &records,
            &RecordFilter {
                repair_date: Some("2026-11-25".into()),
                ..Default::default()
            },
        );
        assert_eq!(by_date.len(), 1);
        assert_eq!(by_date[0].id, "2");
    }

    #[test]
    fn test_bidirectional_vault_merge_and_tombstones() {
        let local = SyncVault {
            schema_version: 1,
            updated_at: 1000,
            device_source: "android".into(),
            customers: vec![Customer {
                id: "c1".into(),
                customer_type: CustomerType::Company,
                name: "陈工".into(),
                phone: "13800001111".into(),
                company_name: "博远制造".into(),
                default_room: "201".into(),
                address: "".into(),
                notes: "本地更新".into(),
                created_at: 500,
                updated_at: 1200,
                deleted_at: None,
                purged: false,
            }],
            records: vec![RepairRecord {
                id: "r_local_only".into(),
                customer_id: "c1".into(),
                customer_type: CustomerType::Company,
                customer_name: "陈工".into(),
                customer_phone: "13800001111".into(),
                company_name: "博远制造".into(),
                room_number: "201".into(),
                repair_date: "2026-12-01".into(),
                repair_content: "线路检修".into(),
                unit_price_cents: 10000,
                unit_price: 100.0,
                notes: "".into(),
                payment_status: PaymentStatus::Paid,
                created_at: 1100,
                updated_at: 1100,
                deleted_at: None,
                purged: false,
            }],
        };

        let remote = SyncVault {
            schema_version: 1,
            updated_at: 1500,
            device_source: "web".into(),
            customers: vec![Customer {
                id: "c1".into(),
                customer_type: CustomerType::Company,
                name: "陈工".into(),
                phone: "13800001111".into(),
                company_name: "博远制造".into(),
                default_room: "201".into(),
                address: "".into(),
                notes: "旧版备注".into(),
                created_at: 500,
                updated_at: 800,
                deleted_at: None,
                purged: false,
            }],
            records: vec![RepairRecord {
                id: "r_remote_only".into(),
                customer_id: "c1".into(),
                customer_type: CustomerType::Company,
                customer_name: "陈工".into(),
                customer_phone: "13800001111".into(),
                company_name: "博远制造".into(),
                room_number: "205".into(),
                repair_date: "2026-11-30".into(),
                repair_content: "更换空气开关".into(),
                unit_price_cents: 8000,
                unit_price: 80.0,
                notes: "".into(),
                payment_status: PaymentStatus::Paid,
                created_at: 950,
                updated_at: 950,
                deleted_at: None,
                purged: false,
            }],
        };

        let merged = merge_vaults(&local, Some(&remote), 2000, "android");
        assert_eq!(merged.merged_vault.customers.len(), 1);
        assert_eq!(merged.merged_vault.customers[0].notes, "本地更新");
        assert_eq!(merged.merged_vault.records.len(), 2);
        assert_eq!(merged.pulled_updates, 1);
        assert_eq!(merged.pushed_updates, 2);
    }
}
