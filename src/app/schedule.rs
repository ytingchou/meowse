//! app::schedule — 排程引擎、hook 觸發、自我改進排程與排程驗證。
//! 自 src/app.rs 機械式拆出（v0.23.1）：方法本體逐字搬移，
//! 私有方法改 pub(super) 供 app 子模組互呼，行為不變。

#[allow(unused_imports)]
use super::*;

use super::backup::sha1_hex;


mod scheduler;
#[allow(unused_imports)]
pub(crate) use self::scheduler::*;

mod self_improve_hooks;
#[allow(unused_imports)]
pub use self::self_improve_hooks::*;
