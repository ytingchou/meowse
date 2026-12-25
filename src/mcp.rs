//! MCP（Model Context Protocol）client — 公司內網限定。
//!
//! 依 MCP 規格 2025-03-26 實作：JSON-RPC 2.0、initialize 握手、
//! notifications/initialized、tools/list（分頁）、tools/call。
//! Transport：stdio（本機程序，newline-delimited JSON）與
//! Streamable HTTP（POST JSON-RPC，application/json 或 text/event-stream 回應，
//! Mcp-Session-Id / MCP-Protocol-Version header）。
//!
//! v0.8：streamable HTTP 支援 https://（TLS 1.2+、SNI、系統 CA＋自訂
//! ca_file、主機名驗證；Linux 動態載入系統 OpenSSL、Windows 用 Schannel，
//! 都不新增 crate 依賴、離線可建置）。resources/prompts 已支援
//! （list/read、list/get）；sampling/roots 等反向請求仍誠實回不支援。
//! v0.9 明示未支援：mTLS（client 憑證）、CRL/OCSP 吊銷檢查、OAuth。
//! 設定出現 clientCert/clientKey/mtls/crl/ocsp 等欄位時連線直接報
//! tls_unsupported 明確錯誤，不默默忽略假裝有做（UI/文件同步明示）。

use serde_json::{json, Value};

use std::collections::{BTreeMap, HashMap};

use std::io::{BufRead, BufReader, Read, Write};

use std::net::{TcpStream, ToSocketAddrs};

use std::path::{Path, PathBuf};

use std::process::{Child, ChildStdin, Stdio};

use std::sync::atomic::{AtomicI64, Ordering};

use std::sync::mpsc::{channel, Sender};

use std::sync::{Arc, Mutex};

use std::time::Duration;


use crate::util;

use crate::util::LockExt;

use crate::effects;

mod config;
pub use self::config::*;

mod rpc;
pub use self::rpc::*;

#[cfg(target_os = "linux")]
mod linux_tls;

#[cfg(windows)]
mod windows_tls;

mod http_transport;
pub use self::http_transport::*;

mod manager;
pub use self::manager::*;

#[cfg(test)]
mod tests;
