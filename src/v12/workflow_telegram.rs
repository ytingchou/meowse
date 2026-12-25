// Phase3 拆分：自 src/v12.rs 機械搬移，行為不變。
#[allow(unused_imports)]
use super::*;


// ============================ Workflow 編排 ============================
// 多步驟工作流：步驟依賴（DAG）、條件（依前步輸出）、重試、人工核准點。
// 定義與執行狀態存 workflows.json（本機）；執行由 app 驅動（prompt 步驟
// 走 oneshot、tool 步驟走 agent_tool），本模組只做純狀態機，可完整測試。

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct WorkflowStep {
    pub id: String,
    pub name: String,
    pub kind: String, // prompt | tool | approval
    pub prompt: String,
    pub tool: String,
    pub arguments: Value,
    pub depends_on: Vec<String>,
    /// 條件："" | contains:<text> | notContains:<text> | equals:<text>（對依賴步驟輸出）
    pub condition: String,
    pub retries: u32,
    pub mode: String, // auto | deep | fast
}


#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct WorkflowDef {
    pub id: String,
    pub name: String,
    pub description: String,
    pub steps: Vec<WorkflowStep>,
    pub created_at: i64,
    pub updated_at: i64,
}


#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct WorkflowRun {
    pub id: String,
    pub workflow_id: String,
    pub name: String,
    pub status: String, // running | waiting-approval | done | failed | stopped
    pub chat_id: String,
    pub started_at: i64,
    pub finished_at: Option<i64>,
    pub step_states: BTreeMap<String, Value>, // stepId -> {status,attempts,output,error,startedAt,finishedAt}
}


#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct WorkflowStore {
    pub defs: Vec<WorkflowDef>,
    pub runs: Vec<WorkflowRun>,
}

fn workflows_path(home: &Path) -> PathBuf {
    home.join("workflows.json")
}


/// v0.15 (S-8)：workflows.json 全域鎖。workflow 平行步驟（上限 4）
/// 各自 load-modify-write，舊版無鎖＋plain fs::write 會互覆/寫一半
/// 整檔損壞。load/save 各自持鎖＋atomic_write；但 load→改→save
/// 跨呼叫仍有競態，呼叫端應改用 update_workflows /
/// workflow_set_step_state（鎖涵蓋整個 read-modify-write）。
static WORKFLOWS_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());


fn workflows_guard() -> std::sync::MutexGuard<'static, ()> {
    WORKFLOWS_LOCK.lock_recover()
}


fn load_workflows_locked(home: &Path) -> WorkflowStore {
    // S-10：損壞先備份壞檔（.bak-<時間>）再回預設，不靜默重置
    util::load_json_sidecar_or_default(&workflows_path(home))
}


fn save_workflows_locked(home: &Path, store: &WorkflowStore) -> Result<(), String> {
    let text = serde_json::to_string_pretty(store).map_err(|e| e.to_string())?;
    util::atomic_write(&workflows_path(home), text.as_bytes()).map_err(|e| e.to_string())
}


pub fn load_workflows(home: &Path) -> WorkflowStore {
    let _g = workflows_guard();
    load_workflows_locked(home)
}


pub fn save_workflows(home: &Path, store: &WorkflowStore) -> Result<(), String> {
    let _g = workflows_guard();
    save_workflows_locked(home, store)
}


/// 原子 read-modify-write：全程持鎖，平行步驟互不覆寫。
/// closure 回 Err 時不寫檔。回傳 closure 的值。
pub fn update_workflows<T>(
    home: &Path,
    f: impl FnOnce(&mut WorkflowStore) -> Result<T, String>,
) -> Result<T, String> {
    let _g = workflows_guard();
    let mut store = load_workflows_locked(home);
    let out = f(&mut store)?;
    save_workflows_locked(home, &store)?;
    Ok(out)
}


/// 原子更新單一步驟狀態（app 平行步驟 set_state 的專用入口）：
/// 找到 run 才寫入並回 Ok(true)，run 不存在回 Ok(false) 不寫檔。
pub fn workflow_set_step_state(
    home: &Path,
    run_id: &str,
    step_id: &str,
    value: Value,
) -> Result<bool, String> {
    update_workflows(home, |store| {
        match store.runs.iter_mut().find(|r| r.id == run_id) {
            Some(run) => {
                run.step_states.insert(step_id.to_string(), value);
                Ok(true)
            }
            None => Ok(false),
        }
    })
}

pub fn validate_workflow(def: &WorkflowDef) -> Result<(), String> {
    if def.name.trim().is_empty() {
        return Err("workflow 需要名稱".into());
    }
    if def.steps.is_empty() {
        return Err("workflow 至少一個步驟".into());
    }
    if def.steps.len() > 50 {
        return Err("workflow 步驟上限 50".into());
    }
    let mut ids: HashSet<&str> = HashSet::new();
    for s in &def.steps {
        if s.id.trim().is_empty() || !ids.insert(s.id.as_str()) {
            return Err(format!("步驟 id 重複或為空：{}", s.id));
        }
        match s.kind.as_str() {
            "prompt" if s.prompt.trim().is_empty() => return Err(format!("步驟 {} 是 prompt 但沒寫 prompt", s.id)),
            "tool" if s.tool.trim().is_empty() => return Err(format!("步驟 {} 是 tool 但沒寫 tool", s.id)),
            "prompt" | "tool" | "approval" => {}
            other => return Err(format!("步驟 {} kind 不支援：{}（prompt/tool/approval）", s.id, other)),
        }
    }
    for s in &def.steps {
        for dep in &s.depends_on {
            if !ids.contains(dep.as_str()) {
                return Err(format!("步驟 {} 依賴不存在的步驟 {}", s.id, dep));
            }
            if dep == &s.id {
                return Err(format!("步驟 {} 不能依賴自己", s.id));
            }
        }
    }
    // 環偵測（DFS）
    let by_id: HashMap<&str, &WorkflowStep> = def.steps.iter().map(|s| (s.id.as_str(), s)).collect();
    fn visit<'a>(id: &'a str, by_id: &HashMap<&'a str, &'a WorkflowStep>, state: &mut HashMap<&'a str, u8>) -> Result<(), String> {
        match state.get(id).copied().unwrap_or(0) {
            1 => return Err(format!("workflow 依賴成環（經過 {}）", id)),
            2 => return Ok(()),
            _ => {}
        }
        state.insert(id, 1);
        if let Some(step) = by_id.get(id) {
            for dep in &step.depends_on {
                visit(dep, by_id, state)?;
            }
        }
        state.insert(id, 2);
        Ok(())
    }
    let mut state = HashMap::new();
    for s in &def.steps {
        visit(&s.id, &by_id, &mut state)?;
    }
    Ok(())
}

pub fn condition_met(condition: &str, dep_outputs: &str) -> bool {
    let c = condition.trim();
    if c.is_empty() {
        return true;
    }
    if let Some(t) = c.strip_prefix("contains:") {
        return dep_outputs.contains(t.trim());
    }
    if let Some(t) = c.strip_prefix("notContains:") {
        return !dep_outputs.contains(t.trim());
    }
    if let Some(t) = c.strip_prefix("equals:") {
        return dep_outputs.trim() == t.trim();
    }
    true
}

/// 依目前 run 狀態算下一步可執行步驟（依賴完成/跳過、條件成立）；
/// 條件不成立的步驟標 skipped。回傳 (可執行 step ids, 新跳過 step ids)
pub fn workflow_ready_steps(def: &WorkflowDef, run: &WorkflowRun) -> (Vec<String>, Vec<String>) {
    let status_of = |id: &str| -> String {
        run.step_states.get(id).map(|v| v["status"].as_str().unwrap_or("pending").to_string()).unwrap_or_else(|| "pending".into())
    };
    let mut ready = Vec::new();
    let mut skipped = Vec::new();
    for step in &def.steps {
        if status_of(&step.id) != "pending" {
            continue;
        }
        // v0.21.2 soak：依賴 failed 的下游標 skipped，否則永遠 pending 卡死執行緒
        if step.depends_on.iter().any(|d| status_of(d) == "failed") {
            skipped.push(step.id.clone());
            continue;
        }
        let deps_done = step.depends_on.iter().all(|d| matches!(status_of(d).as_str(), "done" | "skipped"));
        if !deps_done {
            continue;
        }
        let dep_outputs = step.depends_on.iter()
            .filter_map(|d| run.step_states.get(d).and_then(|v| v["output"].as_str()))
            .collect::<Vec<_>>().join("\n");
        if condition_met(&step.condition, &dep_outputs) {
            ready.push(step.id.clone());
        } else {
            skipped.push(step.id.clone());
        }
    }
    (ready, skipped)
}

pub fn workflow_run_terminal(def: &WorkflowDef, run: &WorkflowRun) -> Option<&'static str> {
    let mut any_failed = false;
    for step in &def.steps {
        let st = run.step_states.get(&step.id).map(|v| v["status"].as_str().unwrap_or("pending")).unwrap_or("pending");
        match st {
            "done" | "skipped" => {}
            "failed" => any_failed = true,
            _ => return None,
        }
    }
    Some(if any_failed { "failed" } else { "done" })
}

/// 把前步輸出注入 prompt（{{stepId}} 佔位與附錄）
pub fn workflow_render_prompt(step: &WorkflowStep, run: &WorkflowRun) -> String {
    let mut text = step.prompt.clone();
    for dep in &step.depends_on {
        let output = run.step_states.get(dep).and_then(|v| v["output"].as_str()).unwrap_or("");
        text = text.replace(&format!("{{{{{}}}}}", dep), output);
    }
    text
}


// ============================ Telegram 自架通道 ============================
// 使用者自備 bot（@BotFather 建立），憑證存加密庫；long-poll getUpdates，
// 只處理 allowedChatIds 白名單；訊息進主對話、回覆送回；核准卡以
// inline keyboard 送出、callback 回覆。無憑證/無白名單誠實停用。

pub fn telegram_api_url(api_base: &str, credential: &str, method: &str) -> String {
    format!("{}/bot{}/{}", api_base.trim_end_matches('/'), credential, method)
}

#[derive(Clone, Default, Debug, PartialEq)]
pub struct TelegramMessage {
    pub(crate) update_id: i64,
    pub chat_id: String,
    pub(crate) text: String,
    pub(crate) from_name: String,
    pub(crate) callback_data: String,
    pub(crate) callback_id: String,
}

pub fn parse_telegram_updates(v: &Value) -> Vec<TelegramMessage> {
    let mut out = Vec::new();
    let Some(results) = v["result"].as_array() else { return out };
    for u in results {
        let update_id = u["update_id"].as_i64().unwrap_or(0);
        if let Some(cb) = u.get("callback_query") {
            out.push(TelegramMessage {
                update_id,
                chat_id: cb["message"]["chat"]["id"].as_i64().map(|n| n.to_string()).unwrap_or_default(),
                text: String::new(),
                from_name: cb["from"]["first_name"].as_str().unwrap_or("").into(),
                callback_data: cb["data"].as_str().unwrap_or("").into(),
                callback_id: cb["id"].as_str().unwrap_or("").into(),
            });
        } else if let Some(m) = u.get("message") {
            out.push(TelegramMessage {
                update_id,
                chat_id: m["chat"]["id"].as_i64().map(|n| n.to_string()).unwrap_or_default(),
                text: m["text"].as_str().unwrap_or("").into(),
                from_name: m["from"]["first_name"].as_str().unwrap_or("").into(),
                callback_data: String::new(),
                callback_id: String::new(),
            });
        }
    }
    out
}

#[derive(Debug, PartialEq)]
pub enum TelegramCommand {
    Chat(String),
    Allow(String),
    Deny(String),
    Status,
    Help,
    Ignore,
}

pub fn parse_telegram_command(msg: &TelegramMessage) -> TelegramCommand {
    if !msg.callback_data.is_empty() {
        if let Some(id) = msg.callback_data.strip_prefix("allow:") {
            return TelegramCommand::Allow(id.to_string());
        }
        if let Some(id) = msg.callback_data.strip_prefix("deny:") {
            return TelegramCommand::Deny(id.to_string());
        }
        return TelegramCommand::Ignore;
    }
    let text = msg.text.trim();
    if text.is_empty() {
        return TelegramCommand::Ignore;
    }
    if let Some(rest) = text.strip_prefix("/allow") {
        return TelegramCommand::Allow(rest.trim().to_string());
    }
    if let Some(rest) = text.strip_prefix("/deny") {
        return TelegramCommand::Deny(rest.trim().to_string());
    }
    if text == "/status" {
        return TelegramCommand::Status;
    }
    if text == "/help" || text == "/start" {
        return TelegramCommand::Help;
    }
    TelegramCommand::Chat(text.to_string())
}

pub fn telegram_send_body(chat_id: &str, text: &str) -> Value {
    // Telegram 單則上限 4096 字
    let clipped: String = text.chars().take(4000).collect();
    json!({"chat_id": chat_id, "text": clipped})
}

pub(crate) fn telegram_approval_body(chat_id: &str, help_id: &str, title: &str, message: &str) -> Value {
    json!({
        "chat_id": chat_id,
        "text": format!("🙋 需要你幫忙：{}\n{}", title, message.chars().take(1500).collect::<String>()),
        "reply_markup": {"inline_keyboard": [[
            {"text": "✅ 允許", "callback_data": format!("allow:{}", help_id)},
            {"text": "⛔ 拒絕", "callback_data": format!("deny:{}", help_id)},
        ]]},
    })
}

pub(crate) fn telegram_call(
    settings: &TelegramSettings,
    credential: &str,
    method: &str,
    body: &Value,
    timeout_secs: u64,
) -> Result<Value, String> {
    let url = telegram_api_url(&settings.api_base, credential, method);
    let (status, _, resp) = http_request_raw(
        "POST",
        &url,
        &[("Content-Type".into(), "application/json".into())],
        body.to_string().as_bytes(),
        timeout_secs,
    )
    .map_err(|e| format!("Telegram 連線失敗：{}", e))?;
    let v: Value = serde_json::from_slice(&resp)
        .map_err(|_| format!("Telegram 回應不是 JSON（HTTP {}）", status))?;
    if v["ok"].as_bool() == Some(true) {
        Ok(v)
    } else {
        Err(format!(
            "Telegram API 錯誤（HTTP {}）：{}",
            status,
            v["description"].as_str().unwrap_or("未知")
        ))
    }
}


// ============================ 媒體：圖片生成 / 本地 TTS / Podcast / 影片抽幀 ============================

/// 從 Pi 模型清單偵測圖片生成能力（provider 支援才啟用入口）
pub fn image_capable_models(models: &[Value]) -> Vec<String> {
    let hints = ["image", "dall", "flux", "imagen", "gpt-image", "stable-diffusion", "sdxl"];
    models
        .iter()
        .filter_map(|m| {
            let id = m["id"].as_str().or_else(|| m["model"].as_str()).unwrap_or("");
            let name = m["name"].as_str().unwrap_or("");
            let caps = m["capabilities"].to_string().to_lowercase();
            let hay = format!("{} {} {}", id, name, caps).to_lowercase();
            if hints.iter().any(|h| hay.contains(h)) {
                Some(id.to_string())
            } else {
                None
            }
        })
        .collect()
}

pub fn image_request_body(model: &str, prompt: &str, size: &str) -> Value {
    json!({"model": model, "prompt": prompt, "n": 1, "size": if size.is_empty() { "1024x1024" } else { size },
           "response_format": "b64_json"})
}

/// 解析 OpenAI 相容圖片回應 → (base64 或 url)
pub fn parse_image_response(v: &Value) -> Result<(Option<String>, Option<String>), String> {
    let first = v["data"].as_array().and_then(|a| a.first())
        .ok_or_else(|| format!("圖片 provider 回應缺 data：{}", v.to_string().chars().take(200).collect::<String>()))?;
    let b64 = first["b64_json"].as_str().map(|s| s.to_string());
    let url = first["url"].as_str().map(|s| s.to_string());
    if b64.is_none() && url.is_none() {
        return Err("圖片 provider 回應沒有 b64_json 也沒有 url".into());
    }
    Ok((b64, url))
}

pub(crate) fn generate_image(
    settings: &MediaSettings,
    credential: &str,
    prompt: &str,
    size: &str,
    timeout_secs: u64,
) -> Result<Vec<u8>, String> {
    if settings.image_endpoint.trim().is_empty() {
        return Err("圖片生成未設定 endpoint（設定＞一般 > 媒體生成填 provider 的 OpenAI 相容 endpoint；Pi provider 本身無標準圖片生成 API，不假裝可用）".into());
    }
    let auth = ["Bear", "er "].concat();
    let headers = vec![
        ("Content-Type".to_string(), "application/json".to_string()),
        ("Authorization".to_string(), format!("{}{}", auth, credential)),
    ];
    let body = image_request_body(&settings.image_model, prompt, size).to_string();
    let (status, _, resp) = http_request_raw("POST", settings.image_endpoint.trim(), &headers, body.as_bytes(), timeout_secs)?;
    let v: Value = serde_json::from_slice(&resp)
        .map_err(|_| format!("圖片 provider 回應不是 JSON（HTTP {}）", status))?;
    if !(200..300).contains(&(status as i32)) {
        return Err(format!("圖片 provider 回 HTTP {}：{}", status, String::from_utf8_lossy(&resp).chars().take(200).collect::<String>()));
    }
    let (b64, url) = parse_image_response(&v)?;
    if let Some(b64) = b64 {
        return crate::browser::base64_decode(&b64).map_err(|e| format!("圖片 base64 解碼失敗：{}", e));
    }
    let url = url.unwrap();
    let (status, _, bytes) = http_get_raw(&url, &[], timeout_secs)?;
    if !(200..300).contains(&(status as i32)) {
        return Err(format!("下載生成圖片失敗 HTTP {}", status));
    }
    Ok(bytes)
}
