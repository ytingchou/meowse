//! app::chat — 對話回合：session、agent 事件、finalize、子代理、送訊息。
//! 自 src/app.rs 機械式拆出（v0.23.1）：方法本體逐字搬移，
//! 私有方法改 pub(super) 供 app 子模組互呼，行為不變。

#[allow(unused_imports)]
use super::*;


mod session;
#[allow(unused_imports)]
pub(crate) use self::session::*;

mod finalize_oneshot;
#[allow(unused_imports)]
pub(crate) use self::finalize_oneshot::*;

mod messages;
#[allow(unused_imports)]
pub(crate) use self::messages::*;
