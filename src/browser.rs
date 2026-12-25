//! v0.4 本機瀏覽器自動化：Chrome DevTools Protocol（CDP）直連使用者自己的
//! Chrome/Edge，不用 Playwright/Puppeteer（公司離線環境不能下載）。
//! WebSocket client 手寫（handshake、frame masking、fragmentation、ping/pong、close），
//! 只用 std + serde_json。CDP 只連 localhost；登入狀態存在獨立 profile
//! （<home>/browser-profile），不碰日常 profile。
//!
//! 安全邊界：agent 絕不輸入密碼/驗證碼/信用卡——type 到 password / cc-* 欄位、
//! 或在結帳頁 click/type/select，一律回 kind="takeover" 錯誤，由 app 層跳
//! 「需要你幫忙」卡請使用者接管可見視窗。per-site 權限 allow/ask/deny 存
//! browser.json，首次新網域預設 ask（localhost/data/about 預設 allow，
//! 但明確設 deny 時照擋）。evaluate 擋 cookie/localStorage/sessionStorage。

use serde::{Deserialize, Serialize};

use serde_json::{json, Value};

use std::collections::BTreeMap;

use std::io::{Read, Write};

use std::net::TcpStream;

use std::path::{Path, PathBuf};

use std::process::{Child, Stdio};

use std::sync::Mutex;

use std::time::{Duration, Instant};


use crate::util;

use crate::util::LockExt;

use crate::effects;

mod protocol;
pub use self::protocol::*;

mod config_detect;
pub use self::config_detect::*;

mod manager;
pub use self::manager::*;

mod manager_actions;
pub use self::manager_actions::*;

#[cfg(test)]
mod tests;
