//! Meowse v0.20 分享包核心邏輯（純函式，serde_json::Value 進出，不碰檔案系統）。
//!
//! 涵蓋：連接器（MCP server）分享包匯出/匯入預覽/套用憑證、通用密鑰掃描
//! 攔截、診斷去敏、設定同步白名單、bot 範本包驗證。整合端負責 API/UI 與
//! 把使用者填的憑證值存進憑證庫；本模組永遠不回傳、不保留密鑰明文，
//! 設定中只留 vault:<名稱> 引用。
//!
//! 安全原則：
//! - 匯出走白名單欄位，未知欄位一律不進包（列入 removedFields 註記）。
//! - env/header 的引用（$VAR、vault:名稱，含 "Bearer vault:名稱" 嵌入形式）
//!   與明文實值都轉成 credentialFields，接收端自己填、自己存憑證庫。
//! - 匯出後必跑 secret_scan，有命中直接 Err 攔截，不產生半成品包。
//! - 匯入預覽與 bot 預覽只回摘要與鍵名，不回任何值。

use serde_json::{json, Map, Value};

#[path = "v20/secret_scan.rs"]
mod secret_scan;
pub use self::secret_scan::*;

#[path = "v20/connector_export.rs"]
mod connector_export;
pub use self::connector_export::*;

#[path = "v20/connector_apply_diag.rs"]
mod connector_apply_diag;
pub use self::connector_apply_diag::*;
