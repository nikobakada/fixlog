use std::time::Duration;

use reqwest::{Client, Method, StatusCode};

use crate::models::{SyncReport, SyncVault, WebDavConfig};
use crate::storage::{now_ms, LocalStore};
use crate::sync::merge_vaults;

pub const REMOTE_DATA_FILENAME: &str = "repair_data.json";
pub const REMOTE_BACKUP_FILENAME: &str = "repair_data.backup.json";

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

/// 拼接规范化的远端目录 URL（保证单斜杠连接并以 `/` 结尾）
pub fn build_remote_dir_url(cfg: &WebDavConfig) -> Result<String, String> {
    let base = cfg.server_url.trim().trim_end_matches('/');
    if base.is_empty() {
        return Err("请先配置 WebDAV 服务器地址".to_string());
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
        .user_agent("RepairTracker-Rust/1.0")
        .build()
        .map_err(|e| format!("初始化 HTTP 客户端失败: {}", e))
}

fn apply_auth(
    req: reqwest::RequestBuilder,
    cfg: &WebDavConfig,
) -> reqwest::RequestBuilder {
    if !cfg.username.trim().is_empty() || !cfg.password.is_empty() {
        req.basic_auth(cfg.username.trim(), Some(&cfg.password))
    } else {
        req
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

    let resp = apply_auth(
        client
            .request(propfind, &url)
            .header("Depth", "0"),
        cfg,
    )
    .send()
    .await
    .map_err(|e| format!("无法连接 WebDAV 服务器: {}", e))?;

    let status = resp.status();
    if status.is_success() || status.as_u16() == 207 {
        Ok(format!("连接成功 (HTTP {})，WebDAV 服务可用", status.as_u16()))
    } else if status == StatusCode::UNAUTHORIZED {
        Err("认证失败 (HTTP 401)：请检查用户名和密码（如使用坚果云，请填写「应用专用密码」而非登录密码）".to_string())
    } else if status == StatusCode::FORBIDDEN {
        Err("权限被拒绝 (HTTP 403)：当前账号对该 WebDAV 目录无访问权限".to_string())
    } else if status == StatusCode::NOT_FOUND {
        Err("根地址不存在 (HTTP 404)：请检查 WebDAV 服务器 URL 是否填写正确".to_string())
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
            // 201 Created / 405 Method Not Allowed (已存在) 均视为成功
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

/// 直接从 WebDAV 拉取 `repair_data.json`（网页端可直接调用此函数读取已同步的数据）
pub async fn fetch_remote_vault(cfg: &WebDavConfig) -> Result<Option<SyncVault>, String> {
    let client = build_http_client()?;
    let file_url = build_remote_file_url(cfg, REMOTE_DATA_FILENAME)?;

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
        .map_err(|e| format!("解析云端 repair_data.json 失败: {}", e))?;
    for r in &mut vault.records {
        r.normalize_price();
    }
    Ok(Some(vault))
}

/// 将数据包上传写入 WebDAV（同时写入主数据文件与云端备份副本）
pub async fn push_remote_vault(cfg: &WebDavConfig, vault: &SyncVault) -> Result<String, String> {
    let client = build_http_client()?;
    ensure_remote_dir(&client, cfg).await?;

    let file_url = build_remote_file_url(cfg, REMOTE_DATA_FILENAME)?;
    let backup_url = build_remote_file_url(cfg, REMOTE_BACKUP_FILENAME)?;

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
        return Err(format!(
            "上传 WebDAV 数据失败 (HTTP {})",
            resp.status()
        ));
    }

    // 顺带更新云端冗余备份文件（忽略备份错误以免阻塞主流程）
    let _ = apply_auth(
        client
            .put(&backup_url)
            .header("Content-Type", "application/json; charset=utf-8")
            .body(payload),
        cfg,
    )
    .send()
    .await;

    Ok(file_url)
}

/// 执行完整的双向增量合并同步（拉取云端 -> 实体级无损合并 -> 保存本地 -> 推送最新到云端）
pub async fn sync_bidirectional(
    store: &LocalStore,
    cfg: &WebDavConfig,
    device_source: &str,
) -> Result<SyncReport, String> {
    if !cfg.is_configured() {
        return Err("请先在设置中填写 WebDAV 服务器地址和账号信息".to_string());
    }

    let remote_opt = fetch_remote_vault(cfg).await?;
    let local_vault = store.get_vault_snapshot();
    let ts = now_ms();

    let remote_existed = remote_opt.is_some();
    let merged = merge_vaults(&local_vault, remote_opt.as_ref(), ts, device_source);

    // 若从云端拉到了新内容，更新本地存储
    if merged.pulled_updates > 0 || !remote_existed {
        store.replace_vault(merged.merged_vault.clone())?;
    }

    let remote_url = if !remote_existed || merged.pushed_updates > 0 {
        push_remote_vault(cfg, &merged.merged_vault).await?
    } else {
        build_remote_file_url(cfg, REMOTE_DATA_FILENAME)?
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
        "同步完成：共 {} 条维修记录、{} 位客户（拉取更新 {} 项，上传更新 {} 项）",
        active_records, active_customers, merged.pulled_updates, merged.pushed_updates
    );

    let _ = store.update_sync_status(Some(ts), message.clone());

    Ok(SyncReport {
        synced_at: ts,
        remote_url,
        total_customers: active_customers,
        total_records: active_records,
        pulled_updates: merged.pulled_updates,
        pushed_updates: merged.pushed_updates,
        message,
    })
}

/// 仅从 WebDAV 拉取并刷新本地缓存（适用于网页端直接读取并展示 WebDAV 中的同步数据）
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
                message,
            })
        }
        None => {
            let msg = "连接成功，但 WebDAV 目录中暂未发现 repair_data.json（请先在 App 端点击同步上传，或在当前页面创建记录）".to_string();
            let _ = store.update_sync_status(Some(ts), msg.clone());
            Ok(SyncReport {
                synced_at: ts,
                remote_url,
                total_customers: 0,
                total_records: 0,
                pulled_updates: 0,
                pushed_updates: 0,
                message: msg,
            })
        }
    }
}
