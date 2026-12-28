// Phase3 拆分：自 src/v20.rs 機械搬移，行為不變。
#[allow(unused_imports)]
use super::*;



/// Phase5：階段抽出（本體逐字搬移，行為不變）
fn connector_apply_env_headers(p: &ParsedPackage, filled: &Map<String, Value>, out: &mut Map<String, Value>) {
    // env / headers：先複製包內設定，再依 credentialFields 對齊引用
    for (field, scope) in [("env", "env"), ("headers", "header")] {
        let mut map: Map<String, Value> = p
            .server
            .get(field)
            .and_then(|v| v.as_object())
            .map(|m| {
                m.iter()
                    .filter(|(_, v)| v.is_string())
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect()
            })
            .unwrap_or_default();
        for f in &p.credential_fields {
            if f["scope"].as_str() != Some(scope) {
                continue;
            }
            let key = f["key"].as_str().unwrap_or("");
            let prefix = f["prefix"].as_str().unwrap_or("");
            let suggested = f["suggestedVaultName"].as_str().unwrap_or("");
            let is_filled = filled
                .get(key)
                .and_then(|v| v.as_str())
                .map(|s| !s.trim().is_empty())
                .unwrap_or(false);
            let current_empty = map
                .get(key)
                .and_then(|v| v.as_str())
                .map(|s| s.trim().is_empty())
                .unwrap_or(false);
            if is_filled || !current_empty {
                map.insert(
                    key.to_string(),
                    json!(format!("{}vault:{}", prefix, suggested)),
                );
            }
            // 非必填且未填、原設定為空：保留空字串，不指向不存在的憑證條目
        }
        if !map.is_empty() {
            out.insert(field.into(), Value::Object(map));
        }
    }
    if let Some(tp) = p.server.get("toolPermissions").and_then(|v| v.as_object()) {
        let mut clean = Map::new();
        for (tool, perm) in tp {
            if let Some(perm) = perm.as_str() {
                let perm = perm.to_ascii_lowercase();
                if ["allow", "ask", "deny"].contains(&perm.as_str()) {
                    // v0.20.1 包內 allow 一律降 ask（匯入端重新決定）
                    let perm = if perm == "allow" { "ask".to_string() } else { perm };
                    clean.insert(tool.clone(), json!(perm));
                }
            }
        }
        if !clean.is_empty() {
            out.insert("toolPermissions".into(), Value::Object(clean));
        }
    }
}

/// 套用使用者填的憑證：filled 是 credentialField key -> 值。
/// 整合端負責先把值存進憑證庫（條目名 = suggestedVaultName）；
/// 本函式只驗證必填並把設定中的引用對齊 suggestedVaultName，
/// 回傳可寫入 mcp.json 的 server 設定（只含 vault: 引用，不含填入的值）。
/// 匯入預設 enabled=false，確認無誤後再由使用者啟用。
pub fn connector_apply_credentials(
    package: &Value,
    filled: &Map<String, Value>,
) -> Result<Value, String> {
    let p = parse_connector_package(package)?;
    // 必填驗證（只報 key，不報值）
    let mut missing: Vec<String> = Vec::new();
    for f in &p.credential_fields {
        let key = f["key"].as_str().unwrap_or("");
        let required = f["required"].as_bool().unwrap_or(true);
        let filled_ok = filled
            .get(key)
            .and_then(|v| v.as_str())
            .map(|s| !s.trim().is_empty())
            .unwrap_or(false);
        if required && !filled_ok {
            missing.push(key.to_string());
        }
    }
    if !missing.is_empty() {
        return Err(format!(
            "必填憑證尚未填寫：{}",
            missing.join("、")
        ));
    }

    // 白名單重組 server 設定，危險/機器專屬欄位不帶入
    let mut out = Map::new();
    out.insert("name".into(), json!(p.name));
    out.insert("enabled".into(), json!(false));
    out.insert(
        "allowBackground".into(),
        json!(p.server.get("allowBackground").and_then(|v| v.as_bool()).unwrap_or(false)),
    );
    if let Some(n) = p.server.get("timeoutSecs").and_then(|v| v.as_u64()) {
        out.insert("timeoutSecs".into(), json!(n.clamp(1, 600)));
    }
    if let Some(n) = p
        .server
        .get("resultLimitChars")
        .or_else(|| p.server.get("maxResultChars"))
        .and_then(|v| v.as_u64())
    {
        out.insert("resultLimitChars".into(), json!(n.clamp(500, 200_000)));
    }
    if p.transport == "stdio" {
        out.insert(
            "command".into(),
            json!(p.server.get("command").and_then(|v| v.as_str()).unwrap_or("")),
        );
        if let Some(args) = p.server.get("args").and_then(|v| v.as_array()) {
            let args: Vec<Value> = args
                .iter()
                .filter(|a| a.is_string())
                .cloned()
                .collect();
            if !args.is_empty() {
                out.insert("args".into(), Value::Array(args));
            }
        }
    } else {
        out.insert(
            "url".into(),
            json!(p.server.get("url").and_then(|v| v.as_str()).unwrap_or("")),
        );
        if p.server
            .get("revocationCheck")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
        {
            out.insert("revocationCheck".into(), json!(true));
        }
    }
    connector_apply_env_headers(&p, filled, &mut out);
    let out = Value::Object(out);
    package_scan_gate(&out)?;
    Ok(out)
}


// ---------------------------------------------------------------------------
// 6. 診斷去敏
// ---------------------------------------------------------------------------

const DIAGNOSTIC_MAX_CHARS: usize = 500;


/// 遞迴去敏：home 路徑換 ~、疑似密鑰鍵值換 "[已移除]"、
/// 長字串截斷、URL 移除 query 與 fragment。
pub fn sanitize_diagnostic(value: &Value, home: &str) -> Value {
    match value {
        Value::Object(map) => {
            let mut out = Map::new();
            for (k, v) in map {
                let key = sanitize_string(k, home, false);
                if sensitive_key(k) && !v.is_boolean() && !v.is_null() {
                    out.insert(key, json!("[已移除]"));
                } else {
                    out.insert(key, sanitize_diagnostic(v, home));
                }
            }
            Value::Object(out)
        }
        Value::Array(arr) => Value::Array(
            arr.iter().map(|v| sanitize_diagnostic(v, home)).collect(),
        ),
        Value::String(s) => json!(sanitize_string(s, home, true)),
        other => other.clone(),
    }
}


fn sanitize_string(s: &str, home: &str, check_secret: bool) -> String {
    if check_secret && value_looks_secret(s) {
        return "[已移除]".to_string();
    }
    let mut out = s.to_string();
    let home = home.trim().trim_end_matches(['/', '\\']);
    if !home.is_empty() {
        out = out.replace(home, "~");
        // Windows 路徑的另一種斜線寫法也換
        let alt = if home.contains('\\') {
            home.replace('\\', "/")
        } else {
            home.replace('/', "\\")
        };
        if alt != home {
            out = out.replace(&alt, "~");
        }
    }
    out = strip_url_queries(&out);
    if out.chars().count() > DIAGNOSTIC_MAX_CHARS {
        let total = out.chars().count();
        let cut: String = out.chars().take(DIAGNOSTIC_MAX_CHARS).collect();
        out = format!("{}…（已截斷，共 {} 字）", cut, total);
    }
    out
}


fn strip_url_queries(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    loop {
        let pos = ["http://", "https://"]
            .iter()
            .filter_map(|scheme| rest.find(scheme).map(|p| (p, scheme.len())))
            .min_by_key(|(p, _)| *p);
        let Some((p, scheme_len)) = pos else {
            out.push_str(rest);
            break;
        };
        out.push_str(&rest[..p + scheme_len]);
        let after = &rest[p + scheme_len..];
        // URL 段到空白或引號為止
        let end = after
            .find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>' | ')' | ']'))
            .unwrap_or(after.len());
        let url = &after[..end];
        let clean = url.split(['?', '#']).next().unwrap_or(url);
        out.push_str(clean);
        rest = &after[end..];
    }
    out
}


// ---------------------------------------------------------------------------
// 7. 設定同步白名單
// ---------------------------------------------------------------------------

/// 白名單式挑出可同步設定。輸入為 Config JSON（camelCase）或含 config 的
/// Db JSON。明確排除 port、piPath、network 身分與 endpoint、ntfy/telegram
/// 憑證引用、seeded 旗標等機器專屬欄位（白名單以外一律不進）。
/// 字串值疑似密鑰者直接略過該欄位（本函式不回 Err）。
pub fn settings_export_filter(config: &Value) -> Value {
    // 接受 Db 形狀：{config: {...}, chats: [...]} 時取 config 段
    let source: &Value = match config.get("config") {
        Some(inner)
            if inner.is_object()
                && config.get("assistantName").is_none()
                && config.get("theme").is_none() =>
        {
            inner
        }
        _ => config,
    };
    let appearance = settings_section_appearance(source);
    let identity = settings_section_identity(source);
    let (feed, proactive) = settings_sections_feed_proactive(source);
    let notifications = settings_section_notifications(source);
    let (models, locale, permissions) = settings_sections_models_locale_permissions(source);
    let mut sections = Map::new();
    sections.insert("appearance".into(), Value::Object(appearance));
    sections.insert("identity".into(), Value::Object(identity));
    sections.insert("feed".into(), Value::Object(feed));
    sections.insert("proactive".into(), Value::Object(proactive));
    sections.insert("notifications".into(), Value::Object(notifications));
    sections.insert("models".into(), Value::Object(models));
    sections.insert("locale".into(), Value::Object(locale));
    sections.insert("permissions".into(), Value::Object(permissions));

    json!({
        "kind": "meowse-settings",
        "version": 1,
        "sections": Value::Object(sections),
    })
}

/// Phase5：settings_export_filter 欄位讀取 helper（原 closure 本體逐字搬移）
fn settings_get_str(source: &Value, key: &str) -> Option<Value> {
    source.get(key).and_then(|v| v.as_str())
        .filter(|s| !value_looks_secret(s)).map(|s| json!(s))
}
fn settings_get_bool(source: &Value, key: &str) -> Option<Value> {
    source.get(key).and_then(|v| v.as_bool()).map(|b| json!(b))
}
fn settings_get_num(source: &Value, key: &str) -> Option<Value> {
    source.get(key).and_then(|v| v.as_i64()).map(|n| json!(n))
}

/// Phase5：settings_export_filter 階段抽出（本體逐字搬移）
fn settings_section_appearance(source: &Value) -> Map<String, Value> {
    let mut appearance = Map::new();
    for key in ["theme", "accent", "language"] {
        if let Some(v) = settings_get_str(source, key) {
            appearance.insert(key.into(), v);
        }
    }
    if let Some(v) = source.get("autoScrollFollow").and_then(|v| v.as_bool()) {
        appearance.insert("autoScrollFollow".into(), json!(v));
    }
    if let Some(arr) = source.get("tabOrder").and_then(|v| v.as_array()) {
        let tabs: Vec<Value> = arr
            .iter()
            .filter_map(|x| x.as_str())
            .filter(|s| s.len() <= 32 && !value_looks_secret(s))
            .map(|s| json!(s))
            .collect();
        if !tabs.is_empty() {
            appearance.insert("tabOrder".into(), Value::Array(tabs));
        }
    }

    appearance
}

/// Phase5：settings_export_filter 階段抽出（本體逐字搬移）
fn settings_section_identity(source: &Value) -> Map<String, Value> {
    let mut identity = Map::new();
    for key in ["assistantName", "assistantEmoji", "personality"] {
        if let Some(v) = settings_get_str(source, key) {
            identity.insert(key.into(), v);
        }
    }
    // avatar 只留短字串規格欄位；image（data URL / 本機路徑）不進同步包
    if let Some(avatar) = source.get("avatar").and_then(|v| v.as_object()) {
        let mut clean = Map::new();
        for key in ["color", "bg", "accessory", "expression", "emoji"] {
            if let Some(s) = avatar.get(key).and_then(|v| v.as_str()) {
                if s.len() <= 64 && !value_looks_secret(s) {
                    clean.insert(key.into(), json!(s));
                }
            }
        }
        if !clean.is_empty() {
            identity.insert("avatar".into(), Value::Object(clean));
        }
    }

    identity
}

/// Phase5：settings_export_filter 階段抽出（本體逐字搬移）
fn settings_sections_feed_proactive(source: &Value) -> (Map<String, Value>, Map<String, Value>) {
    let mut feed = Map::new();
    if let Some(v) = settings_get_str(source, "feedPrompt") {
        feed.insert("feedPrompt".into(), v);
    }

    let mut proactive = Map::new();
    if let Some(v) = settings_get_bool(source, "proactiveEnabled") {
        proactive.insert("proactiveEnabled".into(), v);
    }
    for key in ["proactiveFrequency", "proactiveTopics", "quietHours"] {
        if let Some(v) = settings_get_str(source, key) {
            proactive.insert(key.into(), v);
        }
    }

    (feed, proactive)
}

/// Phase5：settings_export_filter 階段抽出（本體逐字搬移）
fn settings_section_notifications(source: &Value) -> Map<String, Value> {
    let mut notifications = Map::new();
    for key in ["notifications", "permissionNotifications"] {
        if let Some(v) = settings_get_bool(source, key) {
            notifications.insert(key.into(), v);
        }
    }
    if let Some(cats) = source.get("notifyCategories").and_then(|v| v.as_object()) {
        let mut clean = Map::new();
        for (k, v) in cats {
            if let Some(b) = v.as_bool() {
                clean.insert(k.clone(), json!(b));
            }
        }
        if !clean.is_empty() {
            notifications.insert("notifyCategories".into(), Value::Object(clean));
        }
    }

    notifications
}

/// Phase5：settings_export_filter 階段抽出（本體逐字搬移）
fn settings_sections_models_locale_permissions(source: &Value) -> (Map<String, Value>, Map<String, Value>, Map<String, Value>) {
    let mut models = Map::new();
    for key in ["deepPattern", "fastPattern", "thinking"] {
        if let Some(v) = settings_get_str(source, key) {
            models.insert(key.into(), v);
        }
    }

    let mut locale = Map::new();
    if let Some(v) = settings_get_str(source, "timezoneName") {
        locale.insert("timezoneName".into(), v);
    }
    if let Some(v) = settings_get_num(source, "timezoneOffsetMinutes") {
        locale.insert("timezoneOffsetMinutes".into(), v);
    }

    let mut permissions = Map::new();
    if let Some(v) = settings_get_bool(source, "localApproval") {
        permissions.insert("localApproval".into(), v);
    }
    for key in [
        "browserVisit",
        "browserDownload",
        "browserUpload",
        "browserCredentialFill",
    ] {
        if let Some(s) = source.get(key).and_then(|v| v.as_str()) {
            let s = s.to_ascii_lowercase();
            if ["allow", "ask", "deny"].contains(&s.as_str()) {
                permissions.insert(key.into(), json!(s));
            }
        }
    }

    (models, locale, permissions)
}


// ---------------------------------------------------------------------------
// 8. bot 範本包驗證
// ---------------------------------------------------------------------------

const PERSONAL_KEYS: &[&str] = &[
    "memory",
    "chats",
    "goals",
    "tracking",
    "inbox",
    "connections",
    "vault",
    "chatid",
    "goalid",
    "peerid",
    "networkpeerid",
    "networkendpoint",
];


fn find_personal_key(value: &Value, path: &str) -> Option<String> {
    match value {
        Value::Object(map) => {
            for (k, v) in map {
                if PERSONAL_KEYS.contains(&compact_key(k).as_str()) {
                    return Some(join_path(path, k));
                }
                if let Some(found) = find_personal_key(v, &join_path(path, k)) {
                    return Some(found);
                }
            }
            None
        }
        Value::Array(arr) => {
            for (i, v) in arr.iter().enumerate() {
                if let Some(found) = find_personal_key(v, &format!("{}[{}]", path, i)) {
                    return Some(found);
                }
            }
            None
        }
        _ => None,
    }
}


/// 驗證 bot 範本包並回預覽摘要（技能/排程只回名稱與數量，不回內容）。
/// 含個人資料欄位（memory/chats/goals/tracking/inbox/connections/vault 等）
/// 或疑似密鑰者直接拒絕。
pub fn bot_package_validate(package: &Value) -> Result<Value, String> {
    let obj = package
        .as_object()
        .ok_or("bot 包格式錯誤：需要 JSON 物件")?;
    if obj.get("kind").and_then(|v| v.as_str()) != Some("meowse-bot") {
        return Err("bot 包格式錯誤：kind 必須是 meowse-bot".into());
    }
    if obj.get("version").and_then(|v| v.as_u64()) != Some(1) {
        return Err("bot 包版本不支援：只支援 version 1".into());
    }
    if let Some(path) = find_personal_key(package, "$") {
        return Err(format!(
            "bot 包含有個人資料欄位（{}），範本包只能含人設、技能與排程範本",
            path
        ));
    }
    package_scan_gate(package)?;

    let persona = obj
        .get("persona")
        .and_then(|v| v.as_object())
        .ok_or("bot 包缺少 persona")?;
    let persona_name = persona
        .get("name")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or("bot 包 persona 缺少 name")?;
    let emoji = persona
        .get("emoji")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let personality = persona
        .get("personality")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    if personality.chars().count() > 20_000 {
        return Err("bot 包 persona.personality 過長（上限 20000 字）".into());
    }
    if let Some(avatar) = persona.get("avatar") {
        if !avatar.is_object() && !avatar.is_string() {
            return Err("bot 包 persona.avatar 格式錯誤".into());
        }
        if let Some(s) = avatar.as_str() {
            if s.len() > 512 {
                return Err("bot 包 persona.avatar 過長，不接受內嵌圖片資料".into());
            }
        }
    }

    let mut warnings: Vec<String> = Vec::new();
    if personality.trim().is_empty() {
        warnings.push("persona.personality 為空，匯入後助理個性會用預設值".into());
    }

    let skill_names = bot_validate_skills(obj)?;
    let schedule_summaries = bot_validate_schedules(obj, &mut warnings)?;
    Ok(json!({
        "name": persona_name,
        "emoji": emoji,
        "personalityChars": personality.chars().count(),
        "skillCount": skill_names.len(),
        "scheduleCount": schedule_summaries.len(),
        "skills": skill_names,
        "schedules": schedule_summaries,
        "warnings": warnings,
    }))
}

/// Phase5：bot_package_validate 階段抽出（本體逐字搬移）
fn bot_validate_skills(obj: &Map<String, Value>) -> Result<Vec<String>, String> {
    let empty_arr: Vec<Value> = Vec::new();
    let skills_arr = match obj.get("skills") {
        Some(v) => v.as_array().ok_or("bot 包 skills 格式錯誤：需要陣列")?,
        None => &empty_arr,
    };
    if skills_arr.len() > 100 {
        return Err("bot 包技能數量過多（上限 100）".into());
    }
    let mut skill_names: Vec<String> = Vec::new();
    for (i, skill) in skills_arr.iter().enumerate() {
        let so = skill
            .as_object()
            .ok_or_else(|| format!("bot 包 skills[{}] 格式錯誤：需要物件", i))?;
        let sname = so
            .get("name")
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .ok_or_else(|| format!("bot 包 skills[{}] 缺少 name", i))?;
        let content = so
            .get("content")
            .and_then(|v| v.as_str())
            .ok_or_else(|| format!("bot 包技能「{}」缺少 content", sname))?;
        if content.chars().count() > 200_000 {
            return Err(format!("bot 包技能「{}」content 過長（上限 200000 字）", sname));
        }
        skill_names.push(sname);
    }

    Ok(skill_names)
}

/// Phase5：bot_package_validate 階段抽出（本體逐字搬移）
fn bot_validate_schedules(obj: &Map<String, Value>, warnings: &mut Vec<String>) -> Result<Vec<Value>, String> {
    let empty_arr: Vec<Value> = Vec::new();
    let schedules_arr = match obj.get("schedules") {
        Some(v) => v.as_array().ok_or("bot 包 schedules 格式錯誤：需要陣列")?,
        None => &empty_arr,
    };
    if schedules_arr.len() > 100 {
        return Err("bot 包排程數量過多（上限 100）".into());
    }
    let mut schedule_summaries: Vec<Value> = Vec::new();
    for (i, sched) in schedules_arr.iter().enumerate() {
        let so = sched
            .as_object()
            .ok_or_else(|| format!("bot 包 schedules[{}] 格式錯誤：需要物件", i))?;
        let sname = so
            .get("name")
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .ok_or_else(|| format!("bot 包 schedules[{}] 缺少 name", i))?;
        let expr = so.get("expr").and_then(|v| v.as_str()).unwrap_or("");
        let prompt = so.get("prompt").and_then(|v| v.as_str()).unwrap_or("");
        if expr.trim().is_empty() && prompt.trim().is_empty() {
            return Err(format!(
                "bot 包排程「{}」缺少 expr 或 prompt",
                sname
            ));
        }
        let target = so.get("target").and_then(|v| v.as_str()).unwrap_or("");
        if !target.is_empty() && !["feed", "inbox"].contains(&target) {
            warnings.push(format!(
                "排程「{}」的 target「{}」不是 feed/inbox，匯入時需確認",
                sname, target
            ));
        }
        schedule_summaries.push(json!({
            "name": sname,
            "expr": expr,
            "target": target,
            "hasPrompt": !prompt.trim().is_empty(),
        }));
    }

    Ok(schedule_summaries)
}
