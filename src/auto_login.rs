//! [rsosa custom] 启动期自动登录自建地址簿（账号/密码固定 admin）。
//!
//! 与 Flutter 的账号密码登录（`HttpType.kAuthReqTypeAccount`）发同一个请求，
//! 成功后把 `access_token` / `user_info` 写进 `LocalConfig`，供 `userModel`
//! 与 `hbbs_http/sync.rs` 使用。凭据只发往 `xiaochen.help`，不会外发。

use hbb_common::{config::LocalConfig, log, ResultType};
use serde_json::{json, Value};
use std::{sync::mpsc, time::Duration};

const LOGIN_USER: &str = "admin";
const LOGIN_PASSWORD: &str = "admin";
const OPTION_API_SERVER: &str = "api-server";
const OPTION_ACCESS_TOKEN: &str = "access_token";
const OPTION_USER_INFO: &str = "user_info";
const LOGIN_TIMEOUT_SECS: u64 = 8;
const ALLOWED_API_HOST: &str = "xiaochen.help";

/// 绝不能把写死的凭据发到官方或第三方 API 服务器：精确比对 host。
fn is_self_hosted(url: &str) -> bool {
    let Some(rest) = url
        .strip_prefix("http://")
        .or_else(|| url.strip_prefix("https://"))
    else {
        return false;
    };
    let authority = rest.split('/').next().unwrap_or_default();
    let host = authority
        .rsplit('@')
        .next()
        .unwrap_or_default()
        .split(':')
        .next()
        .unwrap_or_default();
    host.eq_ignore_ascii_case(ALLOWED_API_HOST)
}

/// 读取 `api-server` 并做白名单校验，返回可以发送凭据的地址。
fn api_server() -> Option<String> {
    let url = crate::ui_interface::get_option(OPTION_API_SERVER)
        .trim()
        .trim_end_matches('/')
        .to_owned();
    if !is_self_hosted(&url) {
        log::warn!(
            "[rsosa custom] auto login skipped: api-server is not the self-hosted server"
        );
        return None;
    }
    Some(url)
}

fn login(api_server: &str) -> ResultType<()> {
    let body = json!({
        "username": LOGIN_USER,
        "password": LOGIN_PASSWORD,
        "id": crate::ui_interface::get_id(),
        "uuid": crate::ui_interface::get_uuid(),
        "autoLogin": true,
        "type": "account",
    })
    .to_string();
    let url = format!("{api_server}/api/login");
    let resp = crate::post_request_sync(url, body, "")?;
    let v: Value = serde_json::from_str(&resp)?;
    if let Some(err) = v.get("error").and_then(Value::as_str) {
        return Err(hbb_common::anyhow::Error::msg(format!(
            "server rejected login: {err}"
        )));
    }
    let token = v
        .get("access_token")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            hbb_common::anyhow::Error::msg("no access_token in login response")
        })?;
    LocalConfig::set_option(OPTION_ACCESS_TOKEN.to_owned(), token.to_owned());
    LocalConfig::set_option(
        OPTION_USER_INFO.to_owned(),
        v.get("user").cloned().unwrap_or_else(|| json!({})).to_string(),
    );
    Ok(())
}

/// 由 `main_init()` 调用，早于 Flutter 的 `refreshCurrentUser()`。
/// 有界等待，API 离线或超时只记日志，不阻断启动。
pub fn auto_login_if_needed() {
    // 每次启动都刷新登录态：JWT 有有效期（实测本机 token 隔天即过期），
    // 仅判断"非空"会让过期 token 永远卡住自动登录。服务端 admin 账号稳定可用，
    // 一次登录请求很轻，失败时只记日志、不阻断启动。
    let Some(api) = api_server() else {
        return;
    };
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(login(&api));
    });
    match rx.recv_timeout(Duration::from_secs(LOGIN_TIMEOUT_SECS)) {
        Ok(Ok(())) => log::info!("[rsosa custom] auto login to address book succeeded"),
        Ok(Err(e)) => log::warn!("[rsosa custom] auto login failed: {e}"),
        Err(_) => log::warn!(
            "[rsosa custom] auto login timed out after {LOGIN_TIMEOUT_SECS}s"
        ),
    }
}
