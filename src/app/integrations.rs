//! app::integrations — Telegram、workflow、MCP OAuth、媒體、Library 與 v12 API。
//! 自 src/app.rs 機械式拆出（v0.23.1）：方法本體逐字搬移，
//! 私有方法改 pub(super) 供 app 子模組互呼，行為不變。

#[allow(unused_imports)]
use super::*;

use super::api::{api_err, api_ok, ApiCtx};


mod telegram_init;
#[allow(unused_imports)]
pub(crate) use self::telegram_init::*;

mod api_media_workflow;
#[allow(unused_imports)]
pub(crate) use self::api_media_workflow::*;

mod library_import;
#[allow(unused_imports)]
pub(crate) use self::library_import::*;
