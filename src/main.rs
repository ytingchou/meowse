use std::io::Write;
use std::sync::Arc;

use meowse::app::{App, VERSION};
use meowse::http::{self, Request, Response};
use meowse::pi;
use meowse::util;

fn print_help() {
    println!(
        "Meowse（喵斯）v{} — Rust + Pi Coding Agent 本地個人助理\n\n\
         用法：\n  meowse [--port N] [--no-open] [--demo]   啟動 server 並開瀏覽器（預設）\n  \
         meowse doctor                            檢查 Pi / 模型 / 資料目錄 / 埠\n  \
         meowse ask \"問題\" [--deep|--fast]        一次性 prompt，串流輸出到終端\n  \
         meowse export [路徑]                     匯出備份（記憶/目標/排程/對話）\n  \
         meowse import <路徑>                     從備份還原（會先備份現況）\n  \
         meowse install-extension                 安裝核准閘門 extension 到 ~/.pi/agent/extensions/\n  \
         meowse --version                         版本\n\n\
         環境變數：MEOWSE_HOME（資料目錄）、MEOWSE_PI（pi 路徑）、MEOWSE_PORT、MEOWSE_TOKEN、MEOWSE_DEMO=1",
        VERSION
    );
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let home = util::home_dir();
    let force_demo = std::env::var("MEOWSE_DEMO").map(|v| v == "1").unwrap_or(false)
        || args.iter().any(|a| a == "--demo");
    let token = std::env::var("MEOWSE_TOKEN").unwrap_or_else(|_| util::random_token());

    match args.first().map(|s| s.as_str()) {
        Some("--version") | Some("-V") | Some("version") => println!("meowse {}", VERSION),
        Some("--help") | Some("-h") | Some("help") => print_help(),
        Some("doctor") => doctor(&home),
        Some("ask") => {
            let mode = if args.iter().any(|a| a == "--deep") {
                "deep"
            } else if args.iter().any(|a| a == "--fast") {
                "fast"
            } else {
                "auto"
            };
            let text: Vec<&str> = args[1..]
                .iter()
                .map(|s| s.as_str())
                .filter(|a| !a.starts_with("--"))
                .collect();
            if text.is_empty() {
                eprintln!("用法：meowse ask \"問題\" [--deep|--fast]");
                std::process::exit(2);
            }
            let app = App::new(home, token, force_demo);
            if app.demo {
                eprintln!("⚠️ DEMO 模式（找不到 Pi 或指定 --demo）：echo agent，非真 Pi。跑 `meowse doctor` 看修法。");
            }
            // 等模型探測完成（最多 5 秒）再路由
            std::thread::sleep(std::time::Duration::from_millis(300));
            match app.run_oneshot(&text.join(" "), mode) {
                Ok((out, steps)) => {
                    if !steps.is_empty() {
                        eprintln!("（已完成 {} 個步驟）", steps.len());
                    }
                    println!("{}", out);
                }
                Err(e) => {
                    eprintln!("失敗：{}", e);
                    std::process::exit(1);
                }
            }
        }
        Some("export") => {
            let app = App::new(home.clone(), token, force_demo);
            match app.export_json() {
                Ok(content) => {
                    let path = args.get(1).cloned().unwrap_or_else(|| {
                        format!("meowse-backup-{}.json", util::date_key(util::now_ms(), 480))
                    });
                    match std::fs::write(&path, &content) {
                        Ok(()) => println!("已匯出備份：{}（{} bytes）", path, content.len()),
                        Err(e) => {
                            eprintln!("寫入失敗：{}", e);
                            std::process::exit(1);
                        }
                    }
                }
                Err(e) => {
                    eprintln!("匯出失敗：{}", e);
                    std::process::exit(1);
                }
            }
        }
        Some("import") => {
            let path = match args.get(1) {
                Some(p) => p.clone(),
                None => {
                    eprintln!("用法：meowse import <備份檔>");
                    std::process::exit(2);
                }
            };
            let content = std::fs::read_to_string(&path).unwrap_or_else(|e| {
                eprintln!("讀不到備份檔：{}", e);
                std::process::exit(1);
            });
            let app = App::new(home, token, force_demo);
            match app.import_json(&content) {
                Ok(()) => println!("已還原備份（還原前的現況已另存 backup-before-import-*.json）"),
                Err(e) => {
                    eprintln!("還原失敗：{}", e);
                    std::process::exit(1);
                }
            }
        }
        Some("install-extension") => {
            let dir = util::user_home().join(".pi/agent/extensions");
            let _ = std::fs::create_dir_all(&dir);
            let dest = dir.join("meowse-approval.ts");
            match std::fs::write(&dest, include_str!("../extensions/meowse-approval.ts")) {
                Ok(()) => println!(
                    "已安裝核准閘門 extension：{}\n之後 Pi 執行危險 bash / 寫敏感檔案前，會跳「需要你幫忙」核准卡。",
                    dest.display()
                ),
                Err(e) => {
                    eprintln!("安裝失敗：{}", e);
                    std::process::exit(1);
                }
            }
        }
        _ => serve(home, token, force_demo, &args),
    }
}

fn serve(home: std::path::PathBuf, token: String, force_demo: bool, args: &[String]) {
    let app = App::new(home.clone(), token.clone(), force_demo);
    let mut port: u16 = std::env::var("MEOWSE_PORT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(7788);
    if let Some(i) = args.iter().position(|a| a == "--port") {
        if let Some(v) = args.get(i + 1).and_then(|v| v.parse().ok()) {
            port = v;
        }
    }
    // 埠被占用就往上找（最多 +20）
    let mut chosen = None;
    for p in port..port.saturating_add(20) {
        if std::net::TcpListener::bind(("127.0.0.1", p)).is_ok() {
            chosen = Some(p);
            break;
        }
    }
    let port = match chosen {
        Some(p) => p,
        None => {
            eprintln!("找不到可用埠（{} 起 20 個都被占用）", port);
            std::process::exit(1);
        }
    };
    let url = format!("http://127.0.0.1:{}/?token={}", port, token);
    println!("🐱 Meowse v{} 啟動", VERSION);
    println!("   資料目錄：{}", home.display());
    if app.demo {
        println!("   ⚠️ DEMO 模式：找不到 Pi（或指定 --demo），目前是 echo agent，不是真 agent。");
        println!("      跑 `meowse doctor` 看原因與修法。");
    } else {
        let info = app.pi_info.lock().unwrap().clone();
        println!("   Pi：{}（{}）", info.path, info.version);
    }
    println!("   開啟：{}", url);
    println!("   （只綁 localhost + 隨機 token；Ctrl+C 結束）");
    let _ = std::io::stdout().flush();

    let sched_app = app.clone();
    std::thread::spawn(move || sched_app.scheduler_loop());

    if !args.iter().any(|a| a == "--no-open") {
        open_browser(&url);
    }
    let handler_app = app.clone();
    let handler: http::Handler = Arc::new(move |req: Request| -> Response { handler_app.handle(req) });
    if let Err(e) = http::serve(port, handler) {
        eprintln!("server 啟動失敗：{}", e);
        std::process::exit(1);
    }
}

fn open_browser(url: &str) {
    #[cfg(target_os = "windows")]
    let _ = std::process::Command::new("cmd").args(["/C", "start", "", url]).spawn();
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("open").arg(url).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let _ = std::process::Command::new("xdg-open").arg(url).spawn();
}

fn doctor(home: &std::path::Path) {
    println!("🐱 Meowse doctor（v{}）", VERSION);
    println!("資料目錄：{}（{}）", home.display(), if home.exists() { "存在" } else { "尚未建立，首次啟動會建立" });
    let writable = {
        let _ = std::fs::create_dir_all(home);
        let probe = home.join(".doctor-probe");
        let ok = std::fs::write(&probe, b"ok").is_ok();
        let _ = std::fs::remove_file(&probe);
        ok
    };
    println!("資料目錄可寫：{}", if writable { "是" } else { "否 ⚠️" });

    // 讀設定（不建立完整 App，避免副作用）
    let cfg: meowse::store::Config = std::fs::read_to_string(home.join("data.json"))
        .ok()
        .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
        .and_then(|v| serde_json::from_value(v["config"].clone()).ok())
        .unwrap_or_default();
    println!("模型 pattern：deep=「{}」 fast=「{}」 thinking={}", cfg.deep_pattern, cfg.fast_pattern, cfg.thinking);

    let info = pi::find_pi(&cfg.pi_path);
    if info.found {
        println!("Pi：找到 {}（版本：{}）", info.path, info.version);
        match pi::probe_models(&info.path, home) {
            Ok(models) => {
                println!("可用模型（{} 個）：", models.len());
                for m in &models {
                    println!(
                        "  - {}/{}（{}）",
                        m["provider"].as_str().unwrap_or("?"),
                        m["id"].as_str().unwrap_or("?"),
                        m["name"].as_str().unwrap_or("")
                    );
                }
                for (label, pattern) in [("deep", &cfg.deep_pattern), ("fast", &cfg.fast_pattern)] {
                    match util::match_model(&models, pattern) {
                        Some((i, reason)) => println!(
                            "{} 路由 → {}/{}（{}）",
                            label,
                            models[i]["provider"].as_str().unwrap_or("?"),
                            models[i]["id"].as_str().unwrap_or("?"),
                            reason
                        ),
                        None => println!("{} 路由 → 無可用模型 ⚠️", label),
                    }
                }
            }
            Err(e) => println!("模型探測失敗：{} ⚠️（Pi 已找到但 RPC 無回應，檢查 Pi 設定/provider）", e),
        }
    } else {
        println!("Pi：找不到 ⚠️");
        println!("  原因：{}", info.error);
        println!("  {}", info.hint);
        println!("  在接上真 Pi 之前，Meowse 會以明確標示的 DEMO 模式（echo agent）運行。");
    }

    let ext = util::user_home().join(".pi/agent/extensions/meowse-approval.ts");
    println!(
        "核准閘門 extension：{}",
        if ext.exists() {
            format!("已安裝（{}）", ext.display())
        } else {
            "未安裝（跑 `meowse install-extension` 安裝；未安裝時危險指令不會跳核准卡）".into()
        }
    );
    let port = cfg.port;
    println!(
        "埠 {}：{}",
        port,
        if std::net::TcpListener::bind(("127.0.0.1", port)).is_ok() {
            "可用"
        } else {
            "被占用（啟動時會自動往上找）"
        }
    );
    println!("真 Pi 整合狀態：{}", if info.found { "已偵測到 Pi，RPC 探測結果如上" } else { "未驗證（本機沒有 Pi）" });
}
