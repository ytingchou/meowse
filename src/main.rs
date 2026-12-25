// v0.23 層2：clippy deny 清單（見 repo 根 clippy.toml，零命中實測後才加）。
#![deny(clippy::disallowed_methods, clippy::disallowed_macros, clippy::dbg_macro, clippy::todo, clippy::unimplemented)]
use std::io::Write;

use std::sync::Arc;


use meowse::app::{App, VERSION};

use meowse::http::{self, Request, Response};

use meowse::browser;

use meowse::desktop;

use meowse::mcp;

use meowse::pi;

use meowse::util;

use meowse::util::LockExt;

use meowse::effects;

#[path = "main/cli_serve.rs"]
mod cli_serve;
use self::cli_serve::*;

#[path = "main/doctor_cli.rs"]
mod doctor_cli;
use self::doctor_cli::*;


fn print_help() {
    effects::out!(
        "Meowse（喵斯）v{} — Rust + Pi Coding Agent 本地個人助理\n\n\
         用法：\n  meowse [--port N] [--bind 位址] [--no-open] [--demo] 啟動 server 並開瀏覽器（預設綁 0.0.0.0 區網可達、隨機 token 保護；--bind 127.0.0.1 只限本機；預設 supervisor 監控，崩潰自動重啟）\n  \
         meowse --no-supervisor                   不用 supervisor 直接啟動（崩潰不自動重啟）\n  \
         meowse status [--json]                   服務狀態（supervisor/版本/核准/子代理/排程/更新聚合）\n  \
         meowse stop                              停止服務（supervisor 不重啟）\n  \
         meowse restart                           重啟服務（supervisor 帶起新程序）\n  \
         meowse doctor                            檢查 Pi / 模型 / 資料目錄 / 埠 / supervisor\n  \
         meowse ask \"問題\" [--deep|--fast]        一次性 prompt，串流輸出到終端\n  \
         meowse export [路徑] [--encrypt]         匯出備份（--encrypt 用環境變數 MEOWSE_BACKUP_PASSPHRASE 加密）\n  \
         meowse import <路徑>                     從備份還原（加密備份同上環境變數給密碼）\n  \
         meowse install-extension                 安裝核准閘門 + MCP + 瀏覽器 + 排程/記憶工具 extension 到 ~/.pi/agent/extensions/\n  \
         meowse uninstall-extension               移除四個 meowse-*.ts extension（agent 每句出錯/無輸出時先移除驗證是否 extension 引起）\n  \
         meowse mcp list                          列出公司內 MCP server 與狀態\n  \
         meowse mcp test <name>                   測試連線並列工具\n  \
         meowse mcp tools <name>                  列某 server 工具與權限\n  \
         meowse mcp call <name> <tool> '<json>'   呼叫工具（寫入類需 --yes）\n  \
         meowse browser status                    本機瀏覽器狀態（Chrome/Edge、CDP、分頁）\n  \
         meowse browser open <url> [--headless]   開啟網頁（預設 headed 可見視窗）\n  \
         meowse browser extract                   擷取目前頁面文字與元素\n  \
         meowse browser screenshot                截圖存 Library\n  \
         meowse browser close                     關閉瀏覽器（登入狀態保留在獨立 profile）\n  \
         meowse autostart on|off|status           開機自動啟動（Windows HKCU Run / Linux XDG autostart）\n  \
         meowse quick-chat [--start]              開啟/聚焦 Quick chat（Wayland 自訂快捷鍵綁此指令）\n  \
         meowse notify <標題> <內容> [--approval] 送原生通知（受免打擾設定管制）\n  \
         meowse update [--check]                  依 設定＞一般 的私人 GitLab/Azure/manifest 來源檢查新版（未設定不連線）；無 --check 時下載+校驗+備份替換並請求服務重啟（失敗自動回退）\n  \
         meowse --version                         版本\n\n\
         環境變數：MEOWSE_HOME（資料目錄）、MEOWSE_PI（pi 路徑）、MEOWSE_PORT、MEOWSE_BIND（主 server 綁定位址，預設 0.0.0.0；設 127.0.0.1 只限本機）、MEOWSE_TOKEN、MEOWSE_DEMO=1、MEOWSE_BROWSER（Chrome/Edge 路徑）",
        VERSION
    );
}


fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let home = util::home_dir();
    let force_demo = effects::env_var("MEOWSE_DEMO").map(|v| v == "1").unwrap_or(false)
        || args.iter().any(|a| a == "--demo");
    let token = match effects::env_var("MEOWSE_TOKEN") {
        Ok(t) if !t.trim().is_empty() => t,
        _ => match util::random_token_result() {
            Ok(t) => t,
            Err(e) => {
                effects::log!("[meowse] 無法取得 OS 強亂數（{}），拒絕以弱亂數啟動。", e);
                effects::process_exit(1);
            }
        },
    };

    // Phase2：指令按領域分派（arm 本體在 cli_* 函式）
    if cli_service(&args, &home, &token, force_demo) { return; }
    if cli_ask_backup(&args, &home, &token, force_demo) { return; }
    if cli_extension_desktop(&args, &home, &token, force_demo) { return; }
    if cli_update(&args, &home, &token, force_demo) { return; }
    match args.first().map(|s| s.as_str()) {
            Some("mcp") => mcp_cli(&home, &args[1..]),
            Some("browser") => browser_cli(&home, &args[1..]),
            Some(cmd) if !cmd.starts_with("--") => {
            effects::log!("不認識的指令「{}」。跑 `meowse --help` 看全部指令；直接啟動請不帶指令執行 meowse。", cmd);
            effects::process_exit(2);
        },
            _ => {
            // v0.14 supervisor 模式（預設）：父程序監控子程序，崩潰退避
            // 重啟、連續崩潰熔斷、更新後帶新 binary 重啟/失敗回退。
            // 子程序以 MEOWSE_SUPERVISED=1 標記避免遞迴；--no-supervisor 關閉。
            if meowse::v14::is_supervised() || args.iter().any(|a| a == "--no-supervisor") {
                serve(home, token, force_demo, &args);
            } else {
                let exe = effects::current_exe().unwrap_or_else(|e| {
                    effects::log!("找不到目前執行檔路徑，無法啟動 supervisor：{}", e);
                    effects::process_exit(1);
                });
                // token 由 supervisor 產生並傳給子程序，重啟前後 URL 不變
                let extra_env = vec![
                    ("MEOWSE_TOKEN".to_string(), token),
                    ("MEOWSE_HOME".to_string(), home.display().to_string()),
                ];
                let code = meowse::v14::run_supervisor(&home, &exe, &args, &extra_env);
                effects::process_exit(code);
            }
        },
    }
}
