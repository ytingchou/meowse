// Phase3 拆分：自 src/browser.rs 機械搬移，行為不變。
#[allow(unused_imports)]
use super::*;


// ---------------------------------------------------------------------------
// BrowserManager
// ---------------------------------------------------------------------------

pub(super) struct Inner {
    child: Option<Child>,
    port: Option<u16>,
    headless: bool,
    attached: bool,
    pub(super) active_tab: String,
    last_error: String,
    last_hint: String,
    pub(super) console: Vec<String>,
    known_downloads: Vec<String>,
    detected: Option<Option<BrowserExe>>,
}


pub struct BrowserManager {
    pub home: PathBuf,
    pub(super) inner: Mutex<Inner>,
}


impl BrowserManager {
    pub fn new(home: PathBuf) -> BrowserManager {
        let mgr = BrowserManager {
            home,
            inner: Mutex::new(Inner {
                child: None,
                port: None,
                headless: false,
                attached: false,
                active_tab: String::new(),
                last_error: String::new(),
                last_hint: String::new(),
                console: vec![],
                known_downloads: vec![],
                detected: None,
            }),
        };
        mgr.adopt_runtime();
        mgr
    }


    fn profile_dir(&self) -> PathBuf {
        self.home.join("browser-profile")
    }

    pub(super) fn downloads_dir(&self) -> PathBuf {
        self.home.join("workspace/library/downloads")
    }

    fn runtime_path(&self) -> PathBuf {
        self.home.join("browser-runtime.json")
    }


    /// 採用先前程序（CLI/server 重啟）留下的瀏覽器實例：runtime 檔記 port，
    /// CDP 還活著就接手管理（stop 時用 Browser.close 關，不靠 kill 子程序）。
    fn adopt_runtime(&self) {
        let Ok(text) = effects::read_string(self.runtime_path()) else { return };
        let Ok(v) = serde_json::from_str::<Value>(&text) else { return };
        let Some(port) = v["port"].as_u64().map(|p| p as u16) else { return };
        if cdp_reachable(port) {
            let mut inner = self.inner.lock_recover();
            inner.port = Some(port);
            inner.headless = v["headless"].as_bool().unwrap_or(false);
            inner.attached = v["attached"].as_bool().unwrap_or(false);
            inner.known_downloads = self.scan_downloads();
        } else {
            let _ = effects::delete_file(self.runtime_path());
        }
    }


    fn write_runtime(&self, port: u16, headless: bool, attached: bool) {
        let v = json!({"port": port, "headless": headless, "attached": attached,
                       "startedAt": util::now_ms(), "profileDir": self.profile_dir().display().to_string()});
        let _ = util::atomic_write(&self.runtime_path(), v.to_string().as_bytes());
    }


    pub(crate) fn log_activity(&self, action: &str, detail: &str, ok: bool, source: &str) {
        let line = json!({"ts": util::now_ms(), "action": action,
                          "detail": detail.chars().take(300).collect::<String>(),
                          "ok": ok, "source": source});
        let path = self.home.join("browser-activity.jsonl");
        if let Ok(mut f) = effects::open_options().create(true).append(true).open(&path) {
            let _ = writeln!(f, "{}", line);
        }
    }


    fn recent_activity(&self, limit: usize) -> Vec<Value> {
        let Ok(text) = effects::read_string(self.home.join("browser-activity.jsonl")) else {
            return vec![];
        };
        let mut lines: Vec<Value> = text
            .lines()
            .filter_map(|l| serde_json::from_str(l).ok())
            .collect();
        if lines.len() > limit {
            lines = lines.split_off(lines.len() - limit);
        }
        lines.reverse();
        lines
    }


    fn latest_screenshot(&self) -> Option<String> {
        let dir = self.home.join("workspace/library");
        let mut best: Option<(std::time::SystemTime, String)> = None;
        if let Ok(rd) = effects::read_dir(&dir) {
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().to_string();
                if name.starts_with("browser-screenshot-") && name.ends_with(".png") {
                    if let Ok(m) = e.metadata() {
                        if let Ok(t) = m.modified() {
                            if best.as_ref().map(|(bt, _)| t > *bt).unwrap_or(true) {
                                best = Some((t, format!("workspace/library/{}", name)));
                            }
                        }
                    }
                }
            }
        }
        best.map(|(_, p)| p)
    }


    fn scan_downloads(&self) -> Vec<String> {
        let mut out = vec![];
        if let Ok(rd) = effects::read_dir(self.downloads_dir()) {
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().to_string();
                if !name.ends_with(".crdownload") && e.path().is_file() {
                    out.push(name);
                }
            }
        }
        out.sort();
        out
    }


    fn detected(&self) -> Option<BrowserExe> {
        let cfg = load_config(&self.home);
        let mut inner = self.inner.lock_recover();
        if inner.detected.is_none() {
            inner.detected = Some(detect_browser(&cfg.browser_path));
        }
        inner.detected.clone().unwrap()
    }


    fn invalidate_detected(&self) {
        self.inner.lock_recover().detected = None;
    }


    /// 目前狀態（不啟動瀏覽器）：stopped | running | error
    pub fn status_json(&self) -> Value {
        let cfg = load_config(&self.home);
        let exe = self.detected();
        let (port, headless, attached, last_error, last_hint, console, active_tab) = {
            let mut inner = self.inner.lock_recover();
            // 子程序死亡偵測
            if let Some(child) = inner.child.as_mut() {
                if let Ok(Some(status)) = child.try_wait() {
                    inner.child = None;
                    if inner.port.is_some() {
                        inner.last_error = format!("瀏覽器程序已結束（{}）", status);
                        inner.last_hint = "到瀏覽器分頁重新啟動；若一直失敗，看資料目錄 browser.log。".into();
                        inner.port = None;
                        let _ = effects::delete_file(self.runtime_path());
                    }
                }
            }
            (
                inner.port,
                inner.headless,
                inner.attached,
                inner.last_error.clone(),
                inner.last_hint.clone(),
                inner.console.clone(),
                inner.active_tab.clone(),
            )
        };
        let running = port.map(cdp_reachable).unwrap_or(false);
        let tabs = if running {
            self.list_tabs(port.unwrap()).unwrap_or_default()
        } else {
            vec![]
        };
        let state = if running {
            "running"
        } else if !last_error.is_empty() {
            "error"
        } else {
            "stopped"
        };
        json!({
            "ok": true,
            "state": state,
            "running": running,
            "headless": headless,
            "attached": attached,
            "port": port,
            "activeTab": active_tab,
            "profileDir": self.profile_dir().display().to_string(),
            "downloadsDir": self.downloads_dir().display().to_string(),
            "browser": exe.as_ref().map(|e| json!({"path": e.path, "kind": e.kind, "version": e.version})),
            "browserFound": exe.is_some(),
            "lastError": last_error,
            "lastHint": last_hint,
            "tabs": tabs,
            "sites": cfg.sites,
            "evaluate": cfg.evaluate,
            "browserPath": cfg.browser_path,
            "attach": cfg.attach,
            "configHeadless": cfg.headless,
            "activity": self.recent_activity(30),
            "downloads": self.scan_downloads(),
            "latestScreenshot": self.latest_screenshot(),
            "console": console,
        })
    }


    pub fn doctor_json(&self) -> Value {
        let cfg = load_config(&self.home);
        // 用快取偵測（與 status_json 共用，update_config 會失效）：
        // 設定＞一般每次渲染都打 /api/doctor，不可每次重新探測/執行瀏覽器。
        let exe = self.detected();
        let status = self.status_json();
        json!({
            "browserFound": exe.is_some(),
            "browser": exe.as_ref().map(|e| json!({"path": e.path, "kind": e.kind, "version": e.version})),
            "configuredPath": cfg.browser_path,
            "envPath": effects::env_var("MEOWSE_BROWSER").unwrap_or_default(),
            "profileDir": self.profile_dir().display().to_string(),
            "profileExists": effects::path_exists(&(self.profile_dir())),
            "attach": cfg.attach,
            "evaluate": cfg.evaluate,
            "state": status["state"],
            "cdpPort": status["port"],
            "hint": if exe.is_none() {
                "找不到 Chrome/Edge：安裝後重試，或在瀏覽器分頁填執行檔路徑 / 設 MEOWSE_BROWSER。公司電腦通常已有 Edge（C:\\Program Files (x86)\\Microsoft\\Edge\\Application\\msedge.exe）。"
            } else { "" },
        })
    }


    /// 啟動（或 attach）。headless=None 用設定值；已在跑且模式不同則重啟切換。
    pub fn start(&self, headless: Option<bool>, source: &str) -> BResult<Value> {
        let cfg = load_config(&self.home);
        let want_headless = headless.unwrap_or(cfg.headless);
        {
            let inner = self.inner.lock_recover();
            if let Some(port) = inner.port {
                if cdp_reachable(port) {
                    if inner.attached || inner.headless == want_headless {
                        return Ok(json!({"ok": true, "state": "running", "port": port,
                                         "headless": inner.headless, "attached": inner.attached,
                                         "message": "瀏覽器已在執行"}));
                    }
                    // 模式不同：往下重啟
                }
            }
        }
        // 需要重啟切換模式時先停（attach 不停使用者的瀏覽器，上面已 return）
        let _ = self.stop(source);

        if !cfg.attach.trim().is_empty() {
            return self.start_attach(&cfg, want_headless, source);
        }
        self.start_launch(&cfg, want_headless, source)
    }

    /// Phase5：start 階段抽出（本體逐字搬移）
    fn start_attach(&self, cfg: &BrowserConfig, want_headless: bool, source: &str) -> BResult<Value> {
        let (_host, port) = validate_attach(&cfg.attach)?;
        if !cdp_reachable(port) {
            let err = BrowserError::crashed(format!(
                "attach 失敗：127.0.0.1:{} 沒有 CDP 回應",
                port
            ));
            self.set_error(&err);
            return Err(BrowserError {
                hint: "先用 --remote-debugging-port=<port> --user-data-dir=<獨立資料夾> 啟動 Chrome/Edge，或清空 attach 設定讓 Meowse 自己啟動。".into(),
                ..err
            });
        }
        {
            let mut inner = self.inner.lock_recover();
            inner.port = Some(port);
            inner.attached = true;
            inner.headless = want_headless;
            inner.last_error.clear();
            inner.known_downloads = self.scan_downloads();
        }
        self.write_runtime(port, want_headless, true);
        self.set_download_behavior(port);
        self.log_activity("start", &format!("attach 既有 CDP 127.0.0.1:{}", port), true, source);
        return Ok(json!({"ok": true, "state": "running", "port": port, "attached": true,
                         "message": "已 attach 既有瀏覽器（停止時只會解除連接，不會關閉它）"}));
    }

    /// Phase5：start 階段抽出（本體逐字搬移）
    fn start_launch(&self, cfg: &BrowserConfig, want_headless: bool, source: &str) -> BResult<Value> {
        let exe = detect_browser(&cfg.browser_path).ok_or_else(|| {
            let specified = effects::env_var("MEOWSE_BROWSER").unwrap_or_default();
            let msg = if !specified.is_empty() {
                format!("MEOWSE_BROWSER 指定的路徑不存在：{}", specified)
            } else if !cfg.browser_path.trim().is_empty() {
                format!("設定的瀏覽器路徑不存在：{}", cfg.browser_path)
            } else {
                "找不到 Chrome/Edge（已查 PATH 與常見安裝路徑）".into()
            };
            BrowserError::not_found(msg)
        })?;

        let profile = self.profile_dir();
        effects::ensure_dir_all(&profile)
            .map_err(|e| BrowserError::crashed(format!("建立獨立 profile 失敗：{}", e)))?;
        effects::ensure_dir_all(self.downloads_dir()).ok();
        // 隨機埠：先綁 0 取得空埠再放掉（小競態可接受，啟動失敗會誠實報錯）
        let port = {
            let listener = effects::tcp_listen(("127.0.0.1", 0))
                .map_err(|e| BrowserError::crashed(format!("找不到空埠：{}", e)))?;
            listener.local_addr().map(|a| a.port()).unwrap_or(0)
        };
        let mut cmd = effects::command(&exe.path);
        cmd.arg(format!("--remote-debugging-port={}", port))
            .arg("--remote-debugging-address=127.0.0.1")
            .arg(format!("--user-data-dir={}", profile.display()))
            .arg("--no-first-run")
            .arg("--no-default-browser-check")
            .arg("--disable-dev-shm-usage");
        if want_headless {
            cmd.arg("--headless").arg("--disable-gpu");
        }
        if effects::env_var("MEOWSE_BROWSER_NO_SANDBOX").map(|v| v == "1").unwrap_or(false)
            || effects::env_var("USER").map(|u| u == "root").unwrap_or(false)
        {
            cmd.arg("--no-sandbox");
        }
        cmd.arg("about:blank");
        let log_path = self.home.join("browser.log");
        if let Ok(log) = effects::create_file(&log_path) {
            if let Ok(log2) = log.try_clone() {
                cmd.stdout(Stdio::from(log)).stderr(Stdio::from(log2));
            }
        }
        crate::v15::configure_child_tree(&mut cmd);
        let mut child = effects::spawn_child(&mut cmd).map_err(|e| {
            BrowserError::crashed(format!("啟動 {} 失敗：{}", exe.path, e))
        })?;
        // 等 CDP 就緒（最多 20 秒），期間子程序死亡就誠實報錯
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            if cdp_reachable(port) {
                break;
            }
            if let Ok(Some(status)) = child.try_wait() {
                let tail = effects::read_string(&log_path)
                    .unwrap_or_default()
                    .lines()
                    .rev()
                    .take(5)
                    .collect::<Vec<_>>()
                    .join(" / ");
                let err = BrowserError::crashed(format!(
                    "瀏覽器啟動後立刻結束（{}）{}",
                    status,
                    if tail.is_empty() { String::new() } else { format!("：{}", tail.chars().take(300).collect::<String>()) }
                ));
                self.set_error(&err);
                return Err(err);
            }
            if Instant::now() >= deadline {
                let _ = child.kill();
                let err = BrowserError::timeout("瀏覽器啟動 20 秒內 CDP 未就緒".into());
                self.set_error(&err);
                return Err(err);
            }
            effects::pause(Duration::from_millis(250));
        }
        {
            let mut inner = self.inner.lock_recover();
            inner.child = Some(child);
            inner.port = Some(port);
            inner.headless = want_headless;
            inner.attached = false;
            inner.last_error.clear();
            inner.last_hint.clear();
            inner.known_downloads = self.scan_downloads();
        }
        self.write_runtime(port, want_headless, false);
        self.set_download_behavior(port);
        self.log_activity(
            "start",
            &format!("啟動 {}（{}，CDP 127.0.0.1:{}，獨立 profile）", exe.kind,
                     if want_headless { "headless" } else { "headed 可見視窗" }, port),
            true,
            source,
        );
        Ok(json!({"ok": true, "state": "running", "port": port, "headless": want_headless,
                  "browser": {"path": exe.path, "kind": exe.kind, "version": exe.version},
                  "profileDir": profile.display().to_string(),
                  "message": if want_headless { "瀏覽器已啟動（headless，看不到視窗；需要登入接管時請切 headed）" }
                             else { "瀏覽器已啟動（可見視窗，需要登入/驗證時你可以直接接管）" }}))
    }


    pub fn stop(&self, source: &str) -> BResult<Value> {
        let (port, attached) = {
            let inner = self.inner.lock_recover();
            (inner.port, inner.attached)
        };
        let Some(port) = port else {
            return Ok(json!({"ok": true, "state": "stopped", "message": "瀏覽器未啟動"}));
        };
        if attached {
            // attach 模式只解除連接，不關使用者的瀏覽器
            let mut inner = self.inner.lock_recover();
            inner.port = None;
            inner.attached = false;
            drop(inner);
            let _ = effects::delete_file(self.runtime_path());
            self.log_activity("stop", "解除 attach（未關閉使用者的瀏覽器）", true, source);
            return Ok(json!({"ok": true, "state": "stopped", "message": "已解除 attach（你的瀏覽器仍在執行）"}));
        }
        // 先請瀏覽器自己關（Browser.close），再 kill 子程序兜底
        if let Ok(version) = cdp_http(port, "GET", "/json/version") {
            if let Some(ws_url) = version["webSocketDebuggerUrl"].as_str() {
                if let Ok(mut cdp) = Cdp::connect_ws_url(ws_url) {
                    let _ = cdp.call("Browser.close", json!({}), Duration::from_secs(3));
                    cdp.ws.close();
                }
            }
        }
        {
            let mut inner = self.inner.lock_recover();
            if let Some(mut child) = inner.child.take() {
                effects::pause(Duration::from_millis(300));
                if matches!(child.try_wait(), Ok(None)) {
                    let _ = crate::v15::kill_tree(&mut child);
                } else {
                    let _ = child.wait();
                }
            }
            inner.port = None;
            inner.active_tab.clear();
        }
        let _ = effects::delete_file(self.runtime_path());
        self.log_activity("stop", "關閉瀏覽器（登入狀態保留在獨立 profile）", true, source);
        Ok(json!({"ok": true, "state": "stopped", "message": "瀏覽器已關閉（登入狀態保留在獨立 profile，下次啟動還在）"}))
    }


    pub(super) fn set_error(&self, err: &BrowserError) {
        let mut inner = self.inner.lock_recover();
        inner.last_error = err.message.clone();
        inner.last_hint = err.hint.clone();
    }


    pub(super) fn set_download_behavior(&self, port: u16) {
        let _ = effects::ensure_dir_all(self.downloads_dir());
        if let Ok(version) = cdp_http(port, "GET", "/json/version") {
            if let Some(ws_url) = version["webSocketDebuggerUrl"].as_str() {
                if let Ok(mut cdp) = Cdp::connect_ws_url(ws_url) {
                    if let Err(e) = cdp.call(
                        "Browser.setDownloadBehavior",
                        json!({"behavior": "allow",
                               "downloadPath": self.downloads_dir().display().to_string(),
                               "eventsEnabled": true}),
                        Duration::from_secs(5),
                    ) {
                        self.log_activity(
                            "download_behavior",
                            &format!("Browser.setDownloadBehavior 失敗（改靠 page-level）：{}", e.message),
                            false,
                            "system",
                        );
                    }
                    cdp.ws.close();
                }
            }
        }
    }


    /// 確保瀏覽器在跑（死亡自動重啟一次）；回傳 CDP port
    pub(super) fn ensure_running(&self, source: &str) -> BResult<u16> {
        {
            let inner = self.inner.lock_recover();
            if let Some(port) = inner.port {
                if cdp_reachable(port) {
                    return Ok(port);
                }
            }
        }
        let was_running = self.inner.lock_recover().port.is_some();
        if was_running {
            self.log_activity("restart", "瀏覽器已結束或無回應，自動重啟", true, source);
            let mut inner = self.inner.lock_recover();
            inner.port = None;
            // v0.15 S-5：先整樹 kill 再丟 handle，卡死瀏覽器不變孤兒佔 profile
            if let Some(mut old) = inner.child.take() {
                drop(inner);
                let _ = crate::v15::kill_tree(&mut old);
            }
        }
        let headless = {
            let inner = self.inner.lock_recover();
            if was_running { Some(inner.headless) } else { None }
        };
        let v = self.start(headless, source)?;
        v["port"].as_u64().map(|p| p as u16).ok_or_else(|| {
            BrowserError::crashed("瀏覽器啟動後拿不到 CDP port".into())
        })
    }


    pub(super) fn list_tabs(&self, port: u16) -> BResult<Vec<Value>> {
        let list = cdp_http(port, "GET", "/json/list")?;
        let active = self.inner.lock_recover().active_tab.clone();
        let mut tabs: Vec<Value> = list
            .as_array()
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .filter(|t| t["type"].as_str() == Some("page"))
            .map(|t| {
                json!({"id": t["id"], "title": t["title"],
                       "url": url_for_log(t["url"].as_str().unwrap_or("")),
                       "active": t["id"].as_str() == Some(active.as_str())})
            })
            .collect();
        if !tabs.iter().any(|t| t["active"].as_bool().unwrap_or(false)) {
            if let Some(first) = tabs.first_mut() {
                first["active"] = json!(true);
            }
        }
        Ok(tabs)
    }


    /// 找要操作的 page target（指定 tabId > active > 第一個 page）
    pub(super) fn target(&self, port: u16, tab_id: Option<&str>) -> BResult<Value> {
        let list = cdp_http(port, "GET", "/json/list")?;
        let pages: Vec<Value> = list
            .as_array()
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .filter(|t| t["type"].as_str() == Some("page"))
            .collect();
        if pages.is_empty() {
            // 沒有分頁就開一個 about:blank
            return self.new_tab_raw(port, "about:blank");
        }
        if let Some(id) = tab_id.filter(|s| !s.is_empty()) {
            if let Some(t) = pages.iter().find(|t| t["id"].as_str() == Some(id)) {
                return Ok(t.clone());
            }
            return Err(BrowserError::bad_request(format!("找不到分頁 {}", id)));
        }
        let active = self.inner.lock_recover().active_tab.clone();
        if let Some(t) = pages.iter().find(|t| t["id"].as_str() == Some(active.as_str())) {
            return Ok(t.clone());
        }
        Ok(pages[0].clone())
    }


    pub(super) fn new_tab_raw(&self, port: u16, url: &str) -> BResult<Value> {
        let path = format!("/json/new?{}", url_encode(url));
        // 新版 Chrome 要求 PUT，舊版 GET；先 PUT 失敗再 GET
        let target = cdp_http(port, "PUT", &path).or_else(|_| cdp_http(port, "GET", &path))?;
        if let Some(id) = target["id"].as_str() {
            self.inner.lock_recover().active_tab = id.to_string();
        }
        Ok(target)
    }


    pub(crate) fn current_url(&self) -> Option<String> {
        let port = self.inner.lock_recover().port?;
        if !cdp_reachable(port) {
            return None;
        }
        self.target(port, None)
            .ok()
            .and_then(|t| t["url"].as_str().map(|s| s.to_string()))
    }


    pub fn set_permission(&self, host: &str, permission: Option<&str>) -> BResult<Value> {
        let host = host.trim().to_lowercase();
        if host.is_empty() {
            return Err(BrowserError::bad_request("host 不可為空".into()));
        }
        let mut cfg = load_config(&self.home);
        match permission {
            Some(p) => {
                let p = p.to_lowercase();
                if !["allow", "ask", "deny"].contains(&p.as_str()) {
                    return Err(BrowserError::bad_request(format!("權限只能是 allow/ask/deny，收到 {}", p)));
                }
                cfg.sites.insert(host.clone(), p.clone());
                save_config(&self.home, &cfg).map_err(BrowserError::bad_request)?;
                self.log_activity("permission", &format!("{} → {}", host, p), true, "user");
            }
            None => {
                cfg.sites.remove(&host);
                save_config(&self.home, &cfg).map_err(BrowserError::bad_request)?;
                self.log_activity("permission", &format!("撤銷 {} 的權限設定（回到預設 ask）", host), true, "user");
            }
        }
        Ok(json!({"ok": true, "sites": cfg.sites}))
    }


    pub fn update_config(&self, patch: &Value) -> BResult<Value> {
        let mut cfg = load_config(&self.home);
        if let Some(v) = patch["headless"].as_bool() {
            cfg.headless = v;
        }
        if let Some(v) = patch["evaluate"].as_str() {
            if !["ask", "off", "allow"].contains(&v) {
                return Err(BrowserError::bad_request("evaluate 只能是 ask/off/allow".into()));
            }
            cfg.evaluate = v.to_string();
        }
        if let Some(v) = patch["browserPath"].as_str() {
            cfg.browser_path = v.trim().to_string();
        }
        if let Some(v) = patch["attach"].as_str() {
            let v = v.trim();
            if !v.is_empty() {
                validate_attach(v)?;
            }
            cfg.attach = v.to_string();
        }
        save_config(&self.home, &cfg).map_err(BrowserError::bad_request)?;
        self.invalidate_detected();
        Ok(json!({"ok": true, "headless": cfg.headless, "evaluate": cfg.evaluate,
                  "browserPath": cfg.browser_path, "attach": cfg.attach}))
    }


    /// 執行一個瀏覽器動作（原始執行；per-site/evaluate/upload 核准閘門在 app 層，
    /// password/結帳接管守門在這裡）。source: agent | user | cli
    pub fn action(&self, action: &str, params: &Value, source: &str) -> BResult<Value> {
        let downloads_before = self.scan_downloads();
        let result = self.action_inner(action, params, source);
        match &result {
            Ok(v) => {
                let detail = v["activityDetail"].as_str().unwrap_or(action).to_string();
                self.log_activity(action, &detail, true, source);
            }
            Err(e) => {
                self.log_activity(action, &format!("失敗：{}", e.message), false, source);
                if e.kind != "takeover" && e.kind != "denied" {
                    self.set_error(e);
                }
            }
        }
        let mut result = result?;
        // 下載偵測：新完成的檔案進 Library 並告知
        if matches!(action, "navigate" | "open" | "click") {
            effects::pause(Duration::from_millis(400));
            let after = self.scan_downloads();
            let new_files: Vec<&String> =
                after.iter().filter(|f| !downloads_before.contains(f)).collect();
            if !new_files.is_empty() {
                let names: Vec<String> = new_files.iter().map(|s| s.to_string()).collect();
                self.log_activity(
                    "download",
                    &format!("下載完成進 Library：{}", names.join("、")),
                    true,
                    source,
                );
                result["downloads"] = json!(names
                    .iter()
                    .map(|n| format!("workspace/library/downloads/{}", n))
                    .collect::<Vec<_>>());
                result["downloadNote"] =
                    json!("檔案已下載到 Library（workspace/library/downloads/），可在 Library 分頁查看。");
            }
        }
        if let Some(obj) = result.as_object_mut() {
            obj.remove("activityDetail");
        }
        Ok(result)
    }


    fn action_inner(&self, action: &str, params: &Value, source: &str) -> BResult<Value> {
        if let Some(v) = self.action_tabs(action, params, source)? { return Ok(v); }
        if let Some(v) = self.action_page(action, params, source)? { return Ok(v); }
        if let Some(v) = self.action_input(action, params, source)? { return Ok(v); }
        if let Some(v) = self.action_keys(action, params, source)? { return Ok(v); }
        match action {
            other => Err(BrowserError::bad_request(format!("未知瀏覽器動作：{}", other))),
        }
    }

}
