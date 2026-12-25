//! app::agent_tools — agent 工具 dispatch（agent_tool / v12 / v13 工具）。
//! 自 src/app.rs 機械式拆出（v0.23.1）：方法本體逐字搬移，
//! 私有方法改 pub(super) 供 app 子模組互呼，行為不變。

#[allow(unused_imports)]
use super::*;


mod tools_core;
#[allow(unused_imports)]
pub(crate) use self::tools_core::*;

mod tools_platform;
#[allow(unused_imports)]
pub(crate) use self::tools_platform::*;
