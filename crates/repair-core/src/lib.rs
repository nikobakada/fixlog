pub mod models;
pub mod query;
pub mod sync;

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
        };
        assert_eq!(r.formatted_price(), "150.50");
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
            },
        ];

        // 按手机号后四位查找
        let by_phone = query_records(
            &records,
            &RecordFilter {
                phone: Some("2222".into()),
                ..Default::default()
            },
        );
        assert_eq!(by_phone.len(), 1);
        assert_eq!(by_phone[0].id, "1");

        // 按客户姓名查找
        let by_name = query_records(
            &records,
            &RecordFilter {
                customer_name: Some("赵女士".into()),
                ..Default::default()
            },
        );
        assert_eq!(by_name.len(), 1);
        assert_eq!(by_name[0].id, "2");

        // 按公司名称查找
        let by_company = query_records(
            &records,
            &RecordFilter {
                company_name: Some("星海科技".into()),
                ..Default::default()
            },
        );
        assert_eq!(by_company.len(), 1);
        assert_eq!(by_company[0].id, "1");

        // 按维修日期精确查找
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
                updated_at: 1200, // 本地较新
                deleted_at: None,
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
                updated_at: 800, // 远端较旧
                deleted_at: None,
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
