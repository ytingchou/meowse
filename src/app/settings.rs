//! app::settings — 設定、更新機制、connector/bot/排程範本與分享包、診斷包。
//! 自 src/app.rs 機械式拆出（v0.23.1）：方法本體逐字搬移，
//! 私有方法改 pub(super) 供 app 子模組互呼，行為不變。

#[allow(unused_imports)]
use super::*;


mod desktop_update;
#[allow(unused_imports)]
pub(crate) use self::desktop_update::*;

mod diagnostic_v20;
#[allow(unused_imports)]
pub(crate) use self::diagnostic_v20::*;
