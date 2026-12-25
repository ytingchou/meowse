//! v0.12.0「100% 收尾版」：清單 ⬜/🟡 清零的本地實作。
//! 含：加密憑證庫（主密碼 + OS keychain 選配）、MCP OAuth 2.1+PKCE、
//! sampling/roots/elicitation 反向請求處理、Telegram 自架通道、
//! workflow 編排引擎、媒體生成入口（provider 圖片 + 本地 TTS + podcast）、
//! 影片抽幀、聊天匯出 ZIP 匯入、zip 解包（手寫 inflate）、本地語意
//! embedding（hashing n-gram，誠實標示非 transformer）、預算警戒、
//! WCAG 對比量測、瀏覽器租約、結帳確認卡萃取、桌面工具、單例鎖。
//! 硬規則：零新依賴、OS 內建優先、密鑰只存加密庫/環境變數引用、
//! 不寫入日誌/記憶/備份明文。

use serde::{Deserialize, Serialize};

use serde_json::{json, Value};

use std::collections::{BTreeMap, HashMap, HashSet};

use std::io::{Read, Write};

use std::path::{Path, PathBuf};

use std::time::Duration;


use crate::util;

use crate::util::LockExt;

use crate::v11;

use crate::effects;

mod settings_vault;
pub use self::settings_vault::*;

mod oauth;
pub use self::oauth::*;

mod workflow_telegram;
pub use self::workflow_telegram::*;

mod media_zip;
pub use self::media_zip::*;

mod import_embed_instance;
pub use self::import_embed_instance::*;
