use std::collections::HashMap;
use std::time::Duration;

use reqwest::{Client, Method, StatusCode};

use crate::models::{
    format_backup_stamp_utc8, parse_backup_filename_display_time, RemoteBackupInfo, SyncReport,
    SyncVault, WebDavConfig,
};
use crate::storage::{now_ms, LocalStore};
use crate::sync::merge_vaults;

pub const REMOTE_DATA_FILENAME: &str = "repair_data.json";
pub const LEGACY_BACKUP_FILENAME: &str = "repair_data.backup.json";
pub const BACKUP_PREFIX: &str = "repair_backup_";

/// 对路径中的每个分片做最小必要的百分号编码（支持中文目录名如 `/维修记录/`）
fn encode_path_segment(seg: &str) -> String {
    let mut out = String::with_capacity(seg.len());
    for b in seg.as_bytes() {
        match *b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*b as char);
            }
            _ => {
                out.push_str(&format!("%{:02X}", b));
            }
        }
    }
    out
}

fn percent_decode_utf8(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let h = hex_val(bytes[i + 1]);
            let l = hex_val(bytes[i + 2]);
            if let (Some(hv), Some(lv)) = (h, l) {
                out.push((hv << 4) | lv);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn xml_unescape(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
}

/// 拼接规范化的远端目录 URL（保证单斜杠连接并以 `/` 结尾）
pub fn build_remote_dir_url(cfg: &WebDavConfig) -> Result<String, String> {
    let base = cfg.server_url.trim().trim_end_matches('/');
    if base.is_empty() {
        return Err("请先在设置中配置 WebDAV 服务器地址".to_string());
    }
    if !base.starts_with("http://") && !base.starts_with("https://") {
        return Err("WebDAV 地址必须以 http:// 或 https:// 开头".to_string());
    }

    let dir = cfg.effective_remote_dir();
    let segments: Vec<String> = dir
        .split('/')
        .filter(|s| !s.is_empty())
        .map(encode_path_segment)
        .collect();

    if segments.is_empty() {
        Ok(format!("{}/", base))
    } else {
        Ok(format!("{}/{}/", base, segments.join("/")))
    }
}

pub fn build_remote_file_url(cfg: &WebDavConfig, filename: &str) -> Result<String, String> {
    let dir_url = build_remote_dir_url(cfg)?;
    Ok(format!("{}{}", dir_url, encode_path_segment(filename)))
}

fn build_http_client() -> Result<Client, String> {
    Client::builder()
        .timeout(Duration::from_secs(25))
        .connect_timeout(Duration::from_secs(10))
        .user_agent("FixLog-Rust/1.1")
        .build()
        .map_err(|e| format!("初始化 HTTP 客户端失败: {}", e))
}

fn apply_auth(req: reqwest::RequestBuilder, cfg: &WebDavConfig) -> reqwest::RequestBuilder {
    if !cfg.username.trim().is_empty() || !cfg.password.is_empty() {
        req.basic_auth(cfg.username.trim(), Some(&cfg.password))
    } else {
        req
    }
}

/// 解析 WebDAV `PROPFIND` (Depth: 1) 返回的多状态 XML，提取目录内文件名及大小（兼容任意命名空间前缀如 D:, d:, ns0: 或无前缀）
pub fn parse_propfind_entries(xml: &str) -> Vec<(String, Option<u64>)> {
    let lower = xml.to_ascii_lowercase();
    let mut results: HashMap<String, Option<u64>> = HashMap::new();
    let mut cursor = 0usize;

    while let Some(resp_start) = find_xml_open_tag(&lower, cursor, "response") {
        let Some(resp_end_open) = find_xml_close_tag(&lower, resp_start, "response") else {
            break;
        };
        let block_raw = &xml[resp_start..resp_end_open];
        let block_low = &lower[resp_start..resp_end_open];

        if let Some(href_val) = extract_xml_tag_text(block_raw, block_low, "href") {
            let clean_href = percent_decode_utf8(&xml_unescape(href_val.trim()));
            // 排除以 `/` 结尾的集合目录自身
            if !clean_href.ends_with('/') {
                if let Some(fname) = clean_href
                    .rsplit('/')
                    .next()
                    .map(|s| s.trim())
                    .filter(|s| !s.is_empty())
                {
                    let size = extract_xml_tag_text(block_raw, block_low, "getcontentlength")
                        .and_then(|s| s.trim().parse::<u64>().ok());
                    results.insert(fname.to_string(), size);
                }
            }
        }
        cursor = resp_end_open + 1;
    }

    let mut list: Vec<(String, Option<u64>)> = results.into_iter().collect();
    list.sort_by(|a, b| b.0.cmp(&a.0));
    list
}

fn find_xml_open_tag(lower: &str, from: usize, local_name: &str) -> Option<usize> {
    let bytes = lower.as_bytes();
    let mut i = from;
    while let Some(rel) = lower[i..].find('<') {
        let pos = i + rel;
        let rest = &lower[pos + 1..];
        if rest.starts_with('/') || rest.starts_with('?') || rest.starts_with('!') {
            i = pos + 1;
            continue;
        }
        // 取标签名直到空白、`>` 或 `/`
        let end = rest
            .find(|c: char| c.is_ascii_whitespace() || c == '>' || c == '/')
            .unwrap_or(rest.len());
        let qname = &rest[..end];
        let lname = qname.rsplit(':').next().unwrap_or(qname);
        if lname == local_name {
            // 确保不是自闭合标签 `<response/>`
            if let Some(gt_rel) = rest.find('>') {
                let gt_abs = pos + 1 + gt_rel;
                if gt_abs > 0 && bytes[gt_abs - 1] != b'/' {
                    return Some(pos);
                }
            }
        }
        i = pos + 1;
    }
    None
}

fn find_xml_close_tag(lower: &str, from: usize, local_name: &str) -> Option<usize> {
    let mut i = from;
    while let Some(rel) = lower[i..].find("</") {
        let pos = i + rel;
        let rest = &lower[pos + 2..];
        let end = rest
            .find(|c: char| c.is_ascii_whitespace() || c == '>')
            .unwrap_or(rest.len());
        let qname = &rest[..end];
        let lname = qname.rsplit(':').next().unwrap_or(qname);
        if lname == local_name {
            if let Some(gt_rel) = rest.find('>') {
                return Some(pos + 2 + gt_rel + 1);
            }
        }
        i = pos + 2;
    }
    None
}

fn extract_xml_tag_text<'a>(raw: &'a str, lower: &str, local_name: &str) -> Option<&'a str> {
    let open_pos = find_xml_open_tag(lower, 0, local_name)?;
    let content_start = open_pos + lower[open_pos..].find('>')? + 1;
    let close_end = find_xml_close_tag(lower, content_start, local_name)?;
    let close_open = lower[content_start..close_end].rfind("</")? + content_start;
    if close_open >= content_start {
        Some(&raw[content_start..close_open])
    } else {
        None
    }
}

/// 测试 WebDAV 连通性与账号权限
pub async fn test_webdav_connection(cfg: &WebDavConfig) -> Result<String, String> {
    let base = cfg.server_url.trim().trim_end_matches('/');
    if base.is_empty() {
        return Err("WebDAV 服务器地址不能为空".to_string());
    }
    if !base.starts_with("http://") && !base.starts_with("https://") {
        return Err("WebDAV 地址需以 http:// 或 https:// 开头".to_string());
    }

    let client = build_http_client()?;
    let propfind = Method::from_bytes(b"PROPFIND").unwrap();
    let url = format!("{}/", base);

    let resp = apply_auth(client.request(propfind, &url).header("Depth", "0"), cfg)
        .send()
        .await
        .map_err(|e| format!("无法连接 WebDAV 服务器: {}", e))?;

    let status = resp.status();
    if status.is_success() || status.as_u16() == 207 {
        Ok(format!("连接正常 (HTTP {})", status.as_u16()))
    } else if status == StatusCode::UNAUTHORIZED {
        Err("认证失败 (HTTP 401)：请检查用户名与应用专用密码".to_string())
    } else if status == StatusCode::FORBIDDEN {
        Err("权限被拒绝 (HTTP 403)：当前账号无该目录访问权限".to_string())
    } else if status == StatusCode::NOT_FOUND {
        Err("地址不存在 (HTTP 404)：请检查 WebDAV URL 是否正确".to_string())
    } else {
        Err(format!("服务器返回异常状态码: HTTP {}", status))
    }
}

/// 逐级确保 WebDAV 远端目录存在（自动通过 PROPFIND 检测与 MKCOL 创建）
pub async fn ensure_remote_dir(client: &Client, cfg: &WebDavConfig) -> Result<String, String> {
    let base = cfg.server_url.trim().trim_end_matches('/');
    let dir = cfg.effective_remote_dir();
    let segments: Vec<&str> = dir.split('/').filter(|s| !s.is_empty()).collect();

    let propfind = Method::from_bytes(b"PROPFIND").unwrap();
    let mkcol = Method::from_bytes(b"MKCOL").unwrap();

    let mut current_url = format!("{}/", base);
    for seg in segments {
        current_url.push_str(&encode_path_segment(seg));
        current_url.push('/');

        let check = apply_auth(
            client.request(propfind.clone(), &current_url).header("Depth", "0"),
            cfg,
        )
        .send()
        .await
        .map_err(|e| format!("检查远端目录失败: {}", e))?;

        let code = check.status();
        if code.is_success() || code.as_u16() == 207 {
            continue;
        } else if code == StatusCode::UNAUTHORIZED {
            return Err("WebDAV 认证失败 (401)：请检查账号密码".to_string());
        } else if code == StatusCode::NOT_FOUND || code == StatusCode::CONFLICT {
            let create = apply_auth(client.request(mkcol.clone(), &current_url), cfg)
                .send()
                .await
                .map_err(|e| format!("创建远端目录失败: {}", e))?;
            let c_status = create.status();
            if !c_status.is_success() && c_status != StatusCode::METHOD_NOT_ALLOWED {
                return Err(format!(
                    "创建 WebDAV 目录 {} 失败 (HTTP {})",
                    current_url, c_status
                ));
            }
        }
    }

    Ok(current_url)
}

async fn propfind_dir_entries(
    client: &Client,
    cfg: &WebDavConfig,
) -> Result<Vec<(String, Option<u64>)>, String> {
    let dir_url = build_remote_dir_url(cfg)?;
    let propfind = Method::from_bytes(b"PROPFIND").unwrap();
    let resp = apply_auth(
        client
            .request(propfind, &dir_url)
            .header("Depth", "1")
            .header("Cache-Control", "no-cache"),
        cfg,
    )
    .send()
    .await
    .map_err(|e| format!("读取远端目录列表失败: {}", e))?;

    let status = resp.status();
    if status == StatusCode::NOT_FOUND {
        return Ok(Vec::new());
    }
    if status == StatusCode::UNAUTHORIZED {
        return Err("WebDAV 认证失败 (401)：请检查账号密码".to_string());
    }
    if !status.is_success() && status.as_u16() != 207 {
        return Err(format!("列取远端备份失败 (HTTP {})", status));
    }

    let text = resp
        .text()
        .await
        .map_err(|e| format!("解析远端目录响应失败: {}", e))?;
    Ok(parse_propfind_entries(&text))
}

fn filter_sorted_backups(entries: &[(String, Option<u64>)]) -> Vec<RemoteBackupInfo> {
    let mut backups: Vec<RemoteBackupInfo> = entries
        .iter()
        .filter(|(name, _)| name.starts_with(BACKUP_PREFIX) && name.ends_with(".json"))
        .map(|(name, sz)| RemoteBackupInfo {
            filename: name.clone(),
            display_time: parse_backup_filename_display_time(name),
            size_bytes: *sz,
        })
        .collect();
    // 按文件名（时间戳）倒序，最新排最前
    backups.sort_by(|a, b| b.filename.cmp(&a.filename));
    backups
}

/// 列出 WebDAV 目录中已保留的历史版本备份（按时间从新到旧排序）
pub async fn list_remote_backups(cfg: &WebDavConfig) -> Result<Vec<RemoteBackupInfo>, String> {
    if !cfg.is_configured() {
        return Ok(Vec::new());
    }
    let client = build_http_client()?;
    let entries = propfind_dir_entries(&client, cfg).await?;
    Ok(filter_sorted_backups(&entries))
}

async fn fetch_remote_json_file(
    client: &Client,
    cfg: &WebDavConfig,
    filename: &str,
) -> Result<Option<SyncVault>, String> {
    let file_url = build_remote_file_url(cfg, filename)?;

    let resp = apply_auth(
        client
            .get(&file_url)
            .header("Cache-Control", "no-cache, no-store"),
        cfg,
    )
    .send()
    .await
    .map_err(|e| format!("读取 WebDAV 数据失败: {}", e))?;

    let status = resp.status();
    if status == StatusCode::NOT_FOUND {
        return Ok(None);
    }
    if status == StatusCode::UNAUTHORIZED {
        return Err("WebDAV 认证失败 (401)：请检查账号密码".to_string());
    }
    if !status.is_success() {
        return Err(format!("拉取 WebDAV 文件失败 (HTTP {})", status));
    }

    let bytes = resp
        .bytes()
        .await
        .map_err(|e| format!("下载 WebDAV 数据流失败: {}", e))?;

    if bytes.is_empty() {
        return Ok(None);
    }

    let mut vault: SyncVault = serde_json::from_slice(&bytes)
        .map_err(|e| format!("解析云端 {} 失败: {}", filename, e))?;
    for r in &mut vault.records {
        r.normalize_price();
    }
    Ok(Some(vault))
}

/// 直接从 WebDAV 拉取主文件 `repair_data.json`
pub async fn fetch_remote_vault(cfg: &WebDavConfig) -> Result<Option<SyncVault>, String> {
    let client = build_http_client()?;
    fetch_remote_json_file(&client, cfg, REMOTE_DATA_FILENAME).await
}

/// 将数据包上传写入 WebDAV，同时写入带时间戳的版本备份并自动按时间仅保留最后 N 份（默认 3 份）
pub async fn push_remote_vault(cfg: &WebDavConfig, vault: &SyncVault) -> Result<String, String> {
    let (url, _) = push_remote_vault_with_retention(cfg, vault, true).await?;
    Ok(url)
}

pub async fn push_remote_vault_with_retention(
    cfg: &WebDavConfig,
    vault: &SyncVault,
    create_snapshot: bool,
) -> Result<(String, usize), String> {
    let client = build_http_client()?;
    ensure_remote_dir(&client, cfg).await?;

    let file_url = build_remote_file_url(cfg, REMOTE_DATA_FILENAME)?;
    let payload = serde_json::to_vec_pretty(vault)
        .map_err(|e| format!("序列化同步数据失败: {}", e))?;

    let resp = apply_auth(
        client
            .put(&file_url)
            .header("Content-Type", "application/json; charset=utf-8")
            .body(payload.clone()),
        cfg,
    )
    .send()
    .await
    .map_err(|e| format!("上传数据到 WebDAV 失败: {}", e))?;

    if !resp.status().is_success() {
        return Err(format!("上传 WebDAV 数据失败 (HTTP {})", resp.status()));
    }

    let entries_before = propfind_dir_entries(&client, cfg).await.unwrap_or_default();
    let existing_backups = filter_sorted_backups(&entries_before);

    let mut all_backup_names: Vec<String> =
        existing_backups.into_iter().map(|b| b.filename).collect();

    if create_snapshot || all_backup_names.is_empty() {
        let ts = now_ms();
        let mut snap_name = format!("{}{}.json", BACKUP_PREFIX, format_backup_stamp_utc8(ts));
        if all_backup_names.iter().any(|n| n == &snap_name) {
            snap_name = format!(
                "{}{}_{:03}.json",
                BACKUP_PREFIX,
                format_backup_stamp_utc8(ts),
                ts.rem_euclid(1000)
            );
        }
        if let Ok(snap_url) = build_remote_file_url(cfg, &snap_name) {
            let put_ok = apply_auth(
                client
                    .put(&snap_url)
                    .header("Content-Type", "application/json; charset=utf-8")
                    .body(payload),
                cfg,
            )
            .send()
            .await
            .map(|r| r.status().is_success())
            .unwrap_or(false);
            if put_ok && !all_backup_names.contains(&snap_name) {
                all_backup_names.push(snap_name);
            }
        }
    }

    // 清理旧版遗留固定名备份 `repair_data.backup.json`
    if entries_before
        .iter()
        .any(|(name, _)| name == LEGACY_BACKUP_FILENAME)
    {
        if let Ok(legacy_url) = build_remote_file_url(cfg, LEGACY_BACKUP_FILENAME) {
            let _ = apply_auth(client.delete(&legacy_url), cfg).send().await;
        }
    }

    // 按时间倒序排列（最新在前），仅保留最后 `keep` 份（默认 3 份），其余旧备份自动 DELETE
    all_backup_names.sort_by(|a, b| b.cmp(a));
    all_backup_names.dedup();

    let keep = cfg.effective_max_backups();
    let retained = all_backup_names.len().min(keep);
    if all_backup_names.len() > keep {
        for old_name in &all_backup_names[keep..] {
            if let Ok(del_url) = build_remote_file_url(cfg, old_name) {
                let _ = apply_auth(client.delete(&del_url), cfg).send().await;
            }
        }
    }

    Ok((file_url, retained))
}

/// 立即手动创建一份云端时间戳快照并执行保留策略（保留最后 N 份）
pub async fn create_remote_backup_now(
    store: &LocalStore,
    cfg: &WebDavConfig,
    device_source: &str,
) -> Result<Vec<RemoteBackupInfo>, String> {
    if !cfg.is_configured() {
        return Err("请先配置 WebDAV 服务器地址和账号".to_string());
    }
    let mut vault = store.get_vault_snapshot();
    vault.updated_at = now_ms();
    vault.device_source = device_source.to_string();
    push_remote_vault_with_retention(cfg, &vault, true).await?;
    list_remote_backups(cfg).await
}

/// 从指定的云端历史备份恢复数据到本地，并同步覆盖云端当前主文件
pub async fn restore_remote_backup(
    store: &LocalStore,
    cfg: &WebDavConfig,
    backup_filename: &str,
    device_source: &str,
) -> Result<SyncReport, String> {
    if !cfg.is_configured() {
        return Err("请先配置 WebDAV 服务器地址".to_string());
    }
    let clean_name = backup_filename.trim();
    if !clean_name.starts_with(BACKUP_PREFIX) || !clean_name.ends_with(".json") {
        return Err("非法的备份文件名".to_string());
    }

    let client = build_http_client()?;
    let Some(mut restored) = fetch_remote_json_file(&client, cfg, clean_name).await? else {
        return Err("未找到该云端备份文件，可能已被清理".to_string());
    };

    let ts = now_ms();
    restored.updated_at = ts;
    restored.device_source = device_source.to_string();
    store.replace_vault(restored.clone())?;

    // 更新远端主数据文件，不额外刷掉已有备份历史
    let (remote_url, retained) = push_remote_vault_with_retention(cfg, &restored, false).await?;

    let active_customers = restored.customers.iter().filter(|c| !c.is_deleted()).count();
    let active_records = restored.records.iter().filter(|r| !r.is_deleted()).count();
    let disp = parse_backup_filename_display_time(clean_name);
    let message = format!(
        "已恢复备份 ({})：共 {} 条记录、{} 位客户",
        disp, active_records, active_customers
    );
    let _ = store.update_sync_status(Some(ts), message.clone());

    Ok(SyncReport {
        synced_at: ts,
        remote_url,
        total_customers: active_customers,
        total_records: active_records,
        pulled_updates: active_records + active_customers,
        pushed_updates: 0,
        retained_backups: retained,
        message,
    })
}

/// 执行完整的双向增量合并同步（拉取云端 -> 实体级无损合并 -> 保存本地 -> 推送最新并按时间保留最后 3 份备份）
pub async fn sync_bidirectional(
    store: &LocalStore,
    cfg: &WebDavConfig,
    device_source: &str,
) -> Result<SyncReport, String> {
    if !cfg.is_configured() {
        return Err("请先在设置中填写 WebDAV 服务器地址和账号信息".to_string());
    }

    let client = build_http_client()?;
    let remote_opt = fetch_remote_json_file(&client, cfg, REMOTE_DATA_FILENAME).await?;
    let local_vault = store.get_vault_snapshot();
    let ts = now_ms();

    let remote_existed = remote_opt.is_some();
    let merged = merge_vaults(&local_vault, remote_opt.as_ref(), ts, device_source);

    if merged.pulled_updates > 0 || !remote_existed {
        store.replace_vault(merged.merged_vault.clone())?;
    }

    let (remote_url, retained_backups) = if !remote_existed || merged.pushed_updates > 0 {
        push_remote_vault_with_retention(cfg, &merged.merged_vault, true).await?
    } else {
        // 若远端还没有时间戳历史备份（例如从旧版升级首次同步），补建首份时间戳快照并清理超出份数
        let entries = propfind_dir_entries(&client, cfg).await.unwrap_or_default();
        let backups = filter_sorted_backups(&entries);
        if backups.is_empty() || backups.len() > cfg.effective_max_backups() {
            push_remote_vault_with_retention(cfg, &merged.merged_vault, backups.is_empty()).await?
        } else {
            (
                build_remote_file_url(cfg, REMOTE_DATA_FILENAME)?,
                backups.len(),
            )
        }
    };

    let active_customers = merged
        .merged_vault
        .customers
        .iter()
        .filter(|c| !c.is_deleted())
        .count();
    let active_records = merged
        .merged_vault
        .records
        .iter()
        .filter(|r| !r.is_deleted())
        .count();

    let message = format!(
        "同步完成：{} 条记录、{} 位客户（拉取 {}，上传 {}，云端保留 {} 份备份）",
        active_records,
        active_customers,
        merged.pulled_updates,
        merged.pushed_updates,
        retained_backups
    );

    let _ = store.update_sync_status(Some(ts), message.clone());

    Ok(SyncReport {
        synced_at: ts,
        remote_url,
        total_customers: active_customers,
        total_records: active_records,
        pulled_updates: merged.pulled_updates,
        pushed_updates: merged.pushed_updates,
        retained_backups,
        message,
    })
}

/// 仅从 WebDAV 拉取并刷新本地缓存
pub async fn pull_from_webdav_into_store(
    store: &LocalStore,
    cfg: &WebDavConfig,
) -> Result<SyncReport, String> {
    if !cfg.is_configured() {
        return Err("请先填写 WebDAV 服务器配置".to_string());
    }

    let ts = now_ms();
    let remote_url = build_remote_file_url(cfg, REMOTE_DATA_FILENAME)?;

    match fetch_remote_vault(cfg).await? {
        Some(vault) => {
            let active_customers = vault.customers.iter().filter(|c| !c.is_deleted()).count();
            let active_records = vault.records.iter().filter(|r| !r.is_deleted()).count();
            store.replace_vault(vault)?;
            let message = format!(
                "已从 WebDAV 读取最新数据：{} 条维修记录，{} 位客户",
                active_records, active_customers
            );
            let _ = store.update_sync_status(Some(ts), message.clone());
            Ok(SyncReport {
                synced_at: ts,
                remote_url,
                total_customers: active_customers,
                total_records: active_records,
                pulled_updates: active_records + active_customers,
                pushed_updates: 0,
                retained_backups: 0,
                message,
            })
        }
        None => {
            let msg = "连接成功，但云端目录暂无 repair_data.json".to_string();
            let _ = store.update_sync_status(Some(ts), msg.clone());
            Ok(SyncReport {
                synced_at: ts,
                remote_url,
                total_customers: 0,
                total_records: 0,
                pulled_updates: 0,
                pushed_updates: 0,
                retained_backups: 0,
                message: msg,
            })
        }
    }
}
