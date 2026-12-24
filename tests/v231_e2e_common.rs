// v0.23.1 E2E 共用黑箱 harness：只驅動真 binary（CLI + HTTP），
// 不 import meowse lib——大幅重構（拆模組/換實作）只要行為不變，
// 這些測試就不該碎。各 v231_e2e_*.rs 以 include! 引入本檔。
// 硬規則：不含任何 credentials 字面量，auth 值一律執行期產生。

#[allow(dead_code)]
use serde_json::{json, Value};
#[allow(dead_code)]
use std::io::{Read, Write};
#[allow(dead_code)]
use std::net::TcpStream;
#[allow(dead_code)]
use std::path::PathBuf;
#[allow(dead_code)]
use std::process::{Child, Command, Stdio};
#[allow(dead_code)]
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[allow(dead_code)]
pub fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_meowse")
}

/// 執行期產生的 auth 值（pid + 奈秒 + 計數器），不寫死任何字面量。
#[allow(dead_code)]
pub fn fresh_auth() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!(
        "e2e-{}-{}-{}",
        std::process::id(),
        nanos,
        N.fetch_add(1, Ordering::SeqCst)
    )
}

#[allow(dead_code)]
pub fn temp_home(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("meowse-e2e-{}-{}", tag, fresh_auth()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[allow(dead_code)]
pub fn free_port() -> u16 {
    std::net::TcpListener::bind(("127.0.0.1", 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

/// 一次 HTTP 請求（Connection: close 讀到 EOF）。回 (status, headers, body)。
/// auth=None 表示不帶 header；Some("") 帶空值。
#[allow(dead_code)]
pub fn http_raw(
    port: u16,
    method: &str,
    path: &str,
    auth: Option<&str>,
    body: Option<&Value>,
    extra_headers: &[(&str, &str)],
) -> (u16, String, String) {
    let mut stream = TcpStream::connect(("127.0.0.1", port))
        .unwrap_or_else(|e| panic!("連不上 127.0.0.1:{}（{} {}）：{}", port, method, path, e));
    stream
        .set_read_timeout(Some(Duration::from_secs(30)))
        .unwrap();
    let body_str = body.map(|b| b.to_string()).unwrap_or_default();
    let mut req = format!(
        "{} {} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n",
        method,
        path,
        body_str.len()
    );
    if let Some(a) = auth {
        req.push_str(&format!("X-Meowse-Token: {}\r\n", a));
    }
    for (k, v) in extra_headers {
        req.push_str(&format!("{}: {}\r\n", k, v));
    }
    req.push_str("\r\n");
    req.push_str(&body_str);
    stream.write_all(req.as_bytes()).unwrap();
    let mut raw = Vec::new();
    let _ = stream.read_to_end(&mut raw);
    let text = String::from_utf8_lossy(&raw).into_owned();
    let status: u16 = text
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let (headers, body) = match text.split_once("\r\n\r\n") {
        Some((h, b)) => (h.to_string(), b.to_string()),
        None => (text.clone(), String::new()),
    };
    (status, headers, body)
}

#[allow(dead_code)]
pub fn http_json(
    port: u16,
    method: &str,
    path: &str,
    auth: Option<&str>,
    body: Option<Value>,
) -> (u16, Value) {
    let (status, _h, text) = http_raw(port, method, path, auth, body.as_ref(), &[]);
    let v = serde_json::from_str(&text).unwrap_or_else(|_| json!({ "_raw": text }));
    (status, v)
}

/// 輪詢直到 cond 為真或逾時 panic（附說明，方便重構後定位哪個行為變了）。
#[allow(dead_code)]
pub fn wait_for<F: FnMut() -> bool>(desc: &str, secs: u64, mut cond: F) {
    let deadline = Instant::now() + Duration::from_secs(secs);
    loop {
        if cond() {
            return;
        }
        if Instant::now() > deadline {
            panic!("逾時 {} 秒仍未達成：{}", secs, desc);
        }
        std::thread::sleep(Duration::from_millis(150));
    }
}

/// 真 binary server 實例（DEMO、只綁 127.0.0.1、不開瀏覽器/系統匣）。
/// Drop 時殺掉整個 process group 並清掉 home（keep_home 者除外）。
#[allow(dead_code)]
pub struct Server {
    pub child: Option<Child>,
    pub port: u16,
    pub home: PathBuf,
    pub auth: String,
    pub keep_home: bool,
    log: PathBuf,
}

#[allow(dead_code)]
impl Server {
    /// 一般模式：--no-supervisor 直接 serve。
    pub fn start(tag: &str) -> Server {
        Self::start_in(temp_home(tag), false)
    }

    /// supervisor 模式（預設啟動方式）：父程序監控子程序。
    pub fn start_supervised(tag: &str) -> Server {
        Self::start_in(temp_home(tag), true)
    }

    pub fn start_in(home: PathBuf, supervised: bool) -> Server {
        Self::start_in_with(home, supervised, &[])
    }

    pub fn start_in_with(home: PathBuf, supervised: bool, extra: &[&str]) -> Server {
        let auth = fresh_auth();
        // 埠競態（free_port 後被別人搶走/binary 往上找埠）最多重試 3 次
        for attempt in 0..3 {
            let port = free_port();
            let log = home.join(format!("e2e-server-{}.log", attempt));
            let log_file = std::fs::File::create(&log).unwrap();
            let log_err = log_file.try_clone().unwrap();
            let mut cmd = Command::new(bin());
            if !supervised {
                cmd.arg("--no-supervisor");
            }
            cmd.args([
                "--no-open",
                "--no-tray",
                "--demo",
                "--bind",
                "127.0.0.1",
                "--port",
                &port.to_string(),
            ])
            .args(extra)
            .env("MEOWSE_HOME", &home)
            .env("MEOWSE_TOKEN", &auth)
            .env("MEOWSE_DEMO", "1")
            .stdin(Stdio::null())
            .stdout(Stdio::from(log_file))
            .stderr(Stdio::from(log_err));
            #[cfg(unix)]
            {
                use std::os::unix::process::CommandExt;
                cmd.process_group(0);
            }
            let mut child = cmd.spawn().expect("spawn meowse binary 失敗");
            let deadline = Instant::now() + Duration::from_secs(20);
            loop {
                if http_probe(port, "/api/health") {
                    return Server {
                        child: Some(child),
                        port,
                        home,
                        auth,
                        keep_home: false,
                        log,
                    };
                }
                if let Ok(Some(status)) = child.try_wait() {
                    eprintln!(
                        "server 提前退出（{}），log：\n{}",
                        status,
                        std::fs::read_to_string(&log).unwrap_or_default()
                    );
                    break;
                }
                if Instant::now() > deadline {
                    kill_tree(&mut child);
                    eprintln!(
                        "server 啟動逾時，log：\n{}",
                        std::fs::read_to_string(&log).unwrap_or_default()
                    );
                    break;
                }
                std::thread::sleep(Duration::from_millis(120));
            }
        }
        panic!("meowse server 連續 3 次啟動失敗（home={}）", home.display());
    }

    pub fn endpoint(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    /// 帶正確 auth 的 JSON 請求。
    pub fn call(&self, method: &str, path: &str, body: Option<Value>) -> (u16, Value) {
        http_json(self.port, method, path, Some(&self.auth), body)
    }

    pub fn get(&self, path: &str) -> (u16, Value) {
        self.call("GET", path, None)
    }

    pub fn post(&self, path: &str, body: Value) -> (u16, Value) {
        self.call("POST", path, Some(body))
    }

    /// 建對話並送一則訊息，等 DEMO 回覆落盤後回 (chat_id, chat_json)。
    pub fn chat_with_reply(&self, text: &str) -> (String, Value) {
        let (status, chat) = self.post("/api/chats", json!({ "title": "e2e" }));
        assert_eq!(status, 200, "建對話失敗：{}", chat);
        let id = chat["id"].as_str().unwrap().to_string();
        let (status, v) = self.post(
            &format!("/api/chats/{}/messages", id),
            json!({ "text": text, "mode": "auto" }),
        );
        assert_eq!(status, 200, "送訊息失敗：{}", v);
        let mut out = json!({});
        wait_for("DEMO 回覆落盤", 20, || {
            let (_s, c) = self.get(&format!("/api/chats/{}", id));
            let done = c["messages"]
                .as_array()
                .map(|ms| {
                    ms.iter()
                        .any(|m| m["role"] == "assistant" && m["text"].as_str().unwrap_or("").contains("DEMO"))
                })
                .unwrap_or(false);
            if done {
                out = c;
            }
            done
        });
        (id, out)
    }

    /// 主動停止（殺 process group），home 保留供重啟測試；Drop 不再刪。
    pub fn stop_keep_home(&mut self) {
        self.keep_home = true;
        if let Some(mut child) = self.child.take() {
            kill_tree(&mut child);
        }
    }

    pub fn log_tail(&self) -> String {
        std::fs::read_to_string(&self.log).unwrap_or_default()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            kill_tree(&mut child);
        }
        if !self.keep_home {
            let _ = std::fs::remove_dir_all(&self.home);
        }
    }
}

/// 健康探測：連得上且 /api/health 回 200（不 panic 版）。
#[allow(dead_code)]
pub fn http_probe(port: u16, path: &str) -> bool {
    let Ok(mut stream) = TcpStream::connect(("127.0.0.1", port)) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let req = format!(
        "GET {} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
        path
    );
    if stream.write_all(req.as_bytes()).is_err() {
        return false;
    }
    let mut raw = String::new();
    let _ = stream.read_to_string(&mut raw);
    raw.starts_with("HTTP/1.1 200") || raw.starts_with("HTTP/1.0 200")
}

/// 殺整個 process group（supervisor 的子程序也要一起死，不留孤兒占埠）。
#[allow(dead_code)]
pub fn kill_tree(child: &mut Child) {
    #[cfg(unix)]
    {
        let pid = child.id();
        // 注意：`kill -KILL -<pid>` 在部分 kill 實作會誤解析負號參數；
        // 必須用 `-s KILL -- -<pid>` 才正確殺 process group。
        let _ = Command::new("kill")
            .args(["-s", "KILL", "--", &format!("-{}", pid)])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// 跑 CLI 子指令（帶逾時），回 (exit_code, stdout, stderr)。
#[allow(dead_code)]
pub fn run_cli(home: &PathBuf, args: &[&str], envs: &[(&str, &str)]) -> (i32, String, String) {
    let mut cmd = Command::new(bin());
    cmd.args(args)
        .env("MEOWSE_HOME", home)
        .env("MEOWSE_DEMO", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (k, v) in envs {
        cmd.env(k, v);
    }
    let mut child = cmd.spawn().expect("spawn meowse CLI 失敗");
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) => {
                if Instant::now() > deadline {
                    kill_tree(&mut child);
                    panic!("CLI {:?} 逾時 60 秒未結束", args);
                }
                std::thread::sleep(Duration::from_millis(80));
            }
            Err(e) => panic!("CLI {:?} wait 失敗：{}", args, e),
        }
    }
    let out = child.wait_with_output().unwrap();
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}
