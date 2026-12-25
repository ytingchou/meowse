// Phase3 拆分：自 src/v20.rs 機械搬移，行為不變。
#[allow(unused_imports)]
use super::*;


// ---------------------------------------------------------------------------
// 2. 連接器分享包匯出
// ---------------------------------------------------------------------------

fn sanitize_vault_name(raw: &str) -> String {
    let mut out = String::new();
    let mut last_dash = false;
    for c in raw.chars() {
        if c.is_ascii_alphanumeric() || c == '_' || c == '.' {
            out.push(c.to_ascii_lowercase());
            last_dash = false;
        } else if !last_dash && !out.is_empty() {
            out.push('-');
            last_dash = true;
        }
    }
    let out = out.trim_matches(['-', '.', '_']).to_string();
    let out: String = out.chars().take(64).collect();
    let out = out.trim_matches(['-', '.', '_']).to_string();
    if out.is_empty() {
        "credential".to_string()
    } else {
        out
    }
}


/// 把一個 MCP server 設定（mcp.json 條目或 UI masked 形狀，含 name）
/// 轉成可分享包。明文實值不進包；引用與敏感值轉 credentialFields。
/// Phase2：連接器匯出階段共用狀態。
struct ExportCtx {
    removed: Vec<String>,
    out_server: Map<String, Value>,
    credential_fields: Vec<Value>,
    ref_names: Vec<(String, String)>,
    used_names: Vec<String>,
}


pub fn connector_export_package(server: &Value) -> Result<Value, String> {

    let obj = server
        .as_object()
        .ok_or("連接器設定格式錯誤：需要物件")?;
    let name = obj
        .get("name")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or("連接器設定缺少 name，無法匯出分享包")?;
    if value_looks_secret(&name) {
        return Err("連接器名稱疑似含有密鑰，請改名後再匯出".into());
    }
    let url = obj.get("url").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    let command = obj
        .get("command")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let transport = if !url.is_empty() {
        "http"
    } else if !command.is_empty() {
        "stdio"
    } else {
        return Err("連接器設定缺少 command 或 url，無法匯出分享包".into());
    };
    let mut ctx = ExportCtx {
        removed: Vec::new(),
        out_server: Map::new(),
        credential_fields: Vec::new(),
        ref_names: Vec::new(),
        used_names: Vec::new(),
    };
    export_common_fields(obj, &mut ctx);
    export_machine_fields(obj, &mut ctx);
    export_transport_fields(obj, transport, &command, &url, &name, &mut ctx)?;
    // 白名單以外、且未在上方處理的欄位：不進包，註記移除
    const KNOWN: &[&str] = &[
        "name", "description", "transport", "command", "args", "env", "url",
        "headers", "enabled", "allowBackground", "timeoutSecs",
        "resultLimitChars", "maxResultChars", "toolPermissions", "revocationCheck",
        "caFile", "ca_file", "clientCert", "client_cert", "clientCertificate",
        "clientKey", "client_key", "clientCertCredentialRef",
        "tlsInsecureSkipVerify", "insecureSkipVerify", "crlFile", "ocspStapling",
        "oauth", "oauthClientId", "oauthScope", "tlsUnsupported",
        "tlsUnsupportedNote",
    ];
    for key in obj.keys() {
        if !KNOWN.contains(&key.as_str()) && !ctx.removed.contains(key) {
            ctx.removed.push(key.clone());
        }
    }
    ctx.removed.sort();
    ctx.removed.dedup();

    let mut package = Map::new();
    package.insert("kind".into(), json!("meowse-connector"));
    package.insert("version".into(), json!(1));
    package.insert("name".into(), json!(name));
    if let Some(desc) = obj.get("description").and_then(|v| v.as_str()) {
        let desc = desc.trim();
        if !desc.is_empty() {
            if value_looks_secret(desc) {
                return Err("description 疑似含有密鑰，請移除後再匯出".into());
            }
            package.insert("description".into(), json!(desc));
        }
    }
    package.insert("transport".into(), json!(transport));
    package.insert("server".into(), Value::Object(ctx.out_server));
    package.insert("credentialFields".into(), Value::Array(ctx.credential_fields));
    package.insert("removedFields".into(), json!(ctx.removed));
    let package = Value::Object(package);
    // 最後防線：整包掃描，命中就攔截不產包
    package_scan_gate(&package)?;
    Ok(package)
}


/// 匯出共用欄位（enabled/timeout/resultLimit/toolPermissions）（Phase2 自 connector_export_package 抽出，本體逐字搬移）
fn export_common_fields(obj: &Map<String, Value>, ctx: &mut ExportCtx) {
    ctx.out_server.insert(
        "enabled".into(),
        json!(obj.get("enabled").and_then(|v| v.as_bool()).unwrap_or(false)),
    );
    ctx.out_server.insert(
        "allowBackground".into(),
        json!(obj.get("allowBackground").and_then(|v| v.as_bool()).unwrap_or(false)),
    );
    if let Some(n) = obj.get("timeoutSecs").and_then(|v| v.as_u64()) {
        ctx.out_server.insert("timeoutSecs".into(), json!(n.clamp(1, 600)));
    }
    // 實際欄位是 resultLimitChars；相容舊稱 maxResultChars，輸出統一前者
    if let Some(n) = obj
        .get("resultLimitChars")
        .or_else(|| obj.get("maxResultChars"))
        .and_then(|v| v.as_u64())
    {
        ctx.out_server.insert("resultLimitChars".into(), json!(n.clamp(500, 200_000)));
    }
    if let Some(tp) = obj.get("toolPermissions").and_then(|v| v.as_object()) {
        let mut clean = Map::new();
        for (tool, perm) in tp {
            if let Some(p) = perm.as_str() {
                let p = p.to_ascii_lowercase();
                if ["allow", "ask", "deny"].contains(&p.as_str()) {
                    clean.insert(tool.clone(), json!(p));
                }
            }
        }
        if !clean.is_empty() {
            ctx.out_server.insert("toolPermissions".into(), Value::Object(clean));
        }
    }
}


/// 機器/帳號專屬欄位移除註記（Phase2 自 connector_export_package 抽出，本體逐字搬移）
fn export_machine_fields(obj: &Map<String, Value>, ctx: &mut ExportCtx) {
    // 機器專屬 / 帳號專屬欄位：一律移除並註記（不進包）
    for field in [
        "caFile",
        "ca_file",
        "clientCert",
        "client_cert",
        "clientCertificate",
        "clientKey",
        "client_key",
        "clientCertCredentialRef",
        "tlsInsecureSkipVerify",
        "insecureSkipVerify",
        "crlFile",
        "ocspStapling",
        "oauth",
        "oauthClientId",
        "oauthScope",
    ] {
        if let Some(v) = obj.get(field) {
            let present = match v {
                Value::String(s) => !s.trim().is_empty(),
                Value::Bool(b) => *b,
                Value::Null => false,
                _ => true,
            };
            if present {
                ctx.removed.push(field.to_string());
            }
        }
    }
}


/// stdio/http 專屬欄位與憑證欄位轉換（Phase2 自 connector_export_package 抽出，本體逐字搬移）
fn export_transport_fields(obj: &Map<String, Value>, transport: &str, command: &str, url: &str, name: &str, ctx: &mut ExportCtx) -> Result<(), String> {
    if transport == "stdio" {
        if value_looks_secret(&command) {
            return Err("command 疑似含有密鑰，請改走 env 憑證欄位後再匯出".into());
        }
        ctx.out_server.insert("command".into(), json!(command));
        let args: Vec<String> = obj
            .get("args")
            .and_then(|v| v.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(|s| s.to_string()))
                    .collect()
            })
            .unwrap_or_default();
        // args 中的明文密鑰無法轉 credentialField（scope 只有 env/header），直接攔
        let mut i = 0;
        while i < args.len() {
            let a = &args[i];
            if value_looks_secret(a) {
                return Err(format!(
                    "args[{}] 疑似含有明文密鑰，分享包不收；請改走 env 憑證欄位",
                    i
                ));
            }
            let flag = a.trim_start_matches('-');
            if a.starts_with('-') && sensitive_key(flag) {
                if let Some(next) = args.get(i + 1) {
                    let t = next.trim();
                    if !t.is_empty() && !is_reference(t) && !is_placeholder(t) {
                        return Err(format!(
                            "args[{}] 是敏感參數且後接明文值，分享包不收；請改走 env 憑證欄位",
                            i
                        ));
                    }
                }
            }
            i += 1;
        }
        if !args.is_empty() {
            ctx.out_server.insert("args".into(), json!(args));
        }
        let env = export_kv_map(
            obj.get("env"),
            "env",
            &name,
            &mut ctx.credential_fields,
            &mut ctx.ref_names,
            &mut ctx.used_names,
        )?;
        if !env.is_empty() {
            ctx.out_server.insert("env".into(), Value::Object(env));
        }
    } else {
        let clean_url = clean_export_url(&url, &mut ctx.removed)?;
        ctx.out_server.insert("url".into(), json!(clean_url));
        if let Some(b) = obj.get("revocationCheck").and_then(|v| v.as_bool()) {
            if b {
                ctx.out_server.insert("revocationCheck".into(), json!(true));
            }
        }
        let headers = export_kv_map(
            obj.get("headers"),
            "header",
            &name,
            &mut ctx.credential_fields,
            &mut ctx.ref_names,
            &mut ctx.used_names,
        )?;
        if !headers.is_empty() {
            ctx.out_server.insert("headers".into(), Value::Object(headers));
        }
    }

    Ok(())
}



fn clean_export_url(url: &str, removed: &mut Vec<String>) -> Result<String, String> {
    let t = url.trim();
    if !(t.starts_with("http://") || t.starts_with("https://")) {
        return Err("url 必須是 http:// 或 https:// 開頭".into());
    }
    if value_looks_secret(t) && t.contains('@') {
        return Err("url 疑似內嵌帳密，分享包不收；請改走 header 憑證欄位".into());
    }
    // 移除 fragment 與敏感 query 參數，其餘保留
    let no_frag = t.split('#').next().unwrap_or(t);
    if no_frag.len() != t.len() {
        removed.push("url.fragment".into());
    }
    if let Some(qpos) = no_frag.find('?') {
        let (base, query) = no_frag.split_at(qpos);
        let mut kept: Vec<String> = Vec::new();
        for pair in query[1..].split('&').filter(|p| !p.is_empty()) {
            let (k, v) = match pair.split_once('=') {
                Some((k, v)) => (k, v),
                None => (pair, ""),
            };
            if sensitive_key(k) || value_looks_secret(v) {
                removed.push(format!("url.query.{}", k));
            } else {
                kept.push(pair.to_string());
            }
        }
        if kept.is_empty() {
            return Ok(base.to_string());
        }
        return Ok(format!("{}?{}", base, kept.join("&")));
    }
    Ok(no_frag.to_string())
}


#[allow(clippy::too_many_arguments)]
fn export_kv_map(
    input: Option<&Value>,
    scope: &str,
    server_name: &str,
    credential_fields: &mut Vec<Value>,
    ref_names: &mut Vec<(String, String)>,
    used_names: &mut Vec<String>,
) -> Result<Map<String, Value>, String> {
    let mut out = Map::new();
    let Some(map) = input.and_then(|v| v.as_object()) else {
        if input.is_some() && !input.unwrap().is_null() {
            return Err(format!("{} 格式錯誤：需要物件（鍵值對）", scope));
        }
        return Ok(out);
    };
    // 排序確保輸出穩定
    let mut keys: Vec<&String> = map.keys().collect();
    keys.sort();
    for key in keys {
        let raw = &map[key];
        let Some(value) = raw.as_str() else {
            return Err(format!("{} 的 {} 值必須是字串", scope, key));
        };
        let t = value.trim();
        if t.contains("vault:") && parse_reference(t).is_none() {
            return Err(format!(
                "{} 的 {} 是複雜嵌入引用，分享包只支援「前綴 + vault:名稱」形式，請先整理設定",
                scope, key
            ));
        }
        if let Some((prefix, kind, ref_name)) = parse_reference(t) {
            let suggested = suggested_name(
                server_name,
                key,
                Some(&format!("{}:{}", kind, ref_name)),
                ref_names,
                used_names,
            );
            credential_fields.push(credential_field(scope, key, true, &prefix, &suggested));
            out.insert(key.clone(), json!(format!("{}vault:{}", prefix, suggested)));
            continue;
        }
        if t.is_empty() {
            if sensitive_key(key) {
                // 空的敏感欄位：仍給憑證欄位（非必填），設定保留空字串，
                // 接收端填了才由 apply 改寫為 vault 引用
                let suggested =
                    suggested_name(server_name, key, None, ref_names, used_names);
                credential_fields.push(credential_field(scope, key, false, "", &suggested));
            }
            out.insert(key.clone(), json!(""));
            continue;
        }
        if sensitive_key(key) || value_looks_secret(t) {
            // 明文實值：不進包，轉憑證欄位；保留 Bearer/Basic/Token 前綴
            let prefix = detect_scheme_prefix(t);
            let suggested = suggested_name(server_name, key, None, ref_names, used_names);
            credential_fields.push(credential_field(scope, key, true, &prefix, &suggested));
            out.insert(key.clone(), json!(format!("{}vault:{}", prefix, suggested)));
            continue;
        }
        // 非敏感明文（如 NODE_ENV=production）：保留
        out.insert(key.clone(), json!(value));
    }
    Ok(out)
}


fn detect_scheme_prefix(t: &str) -> String {
    if let Some(idx) = t.find(' ') {
        let head = &t[..idx];
        if ["bearer", "basic", "token"]
            .contains(&head.to_ascii_lowercase().as_str())
        {
            return format!("{} ", head);
        }
    }
    String::new()
}


fn suggested_name(
    server_name: &str,
    key: &str,
    ref_key: Option<&str>,
    ref_names: &mut Vec<(String, String)>,
    used_names: &mut Vec<String>,
) -> String {
    if let Some(rk) = ref_key {
        if let Some((_, existing)) = ref_names.iter().find(|(k, _)| k == rk) {
            return existing.clone();
        }
    }
    let base = sanitize_vault_name(&format!("{}-{}", server_name, key));
    let mut candidate = base.clone();
    let mut n = 2;
    while used_names.contains(&candidate) {
        candidate = format!("{}-{}", base, n);
        n += 1;
    }
    used_names.push(candidate.clone());
    if let Some(rk) = ref_key {
        ref_names.push((rk.to_string(), candidate.clone()));
    }
    candidate
}


fn credential_field(
    scope: &str,
    key: &str,
    required: bool,
    prefix: &str,
    suggested: &str,
) -> Value {
    json!({
        "scope": scope,
        "key": key,
        "label": key,
        "required": required,
        "prefix": prefix,
        "suggestedVaultName": suggested,
    })
}


// ---------------------------------------------------------------------------
// 3. 連接器匯入預覽 / 4. 套用憑證
// ---------------------------------------------------------------------------

pub(super) struct ParsedPackage {
    pub(super) name: String,
    description: Option<String>,
    pub(super) transport: String,
    pub(super) server: Map<String, Value>,
    pub(super) credential_fields: Vec<Value>,
    removed_fields: Vec<String>,
}



/// Phase5：階段抽出（本體逐字搬移，行為不變）
fn parse_credential_fields(obj: &Map<String, Value>) -> Result<Vec<Value>, String> {
    let mut fields: Vec<Value> = Vec::new();
    let mut seen: Vec<(String, String)> = Vec::new();
    if let Some(arr) = obj.get("credentialFields") {
        let arr = arr
            .as_array()
            .ok_or("分享包 credentialFields 格式錯誤：需要陣列")?;
        for f in arr {
            let fo = f
                .as_object()
                .ok_or("分享包 credentialFields 每項必須是物件")?;
            let scope = fo.get("scope").and_then(|v| v.as_str()).unwrap_or("");
            if scope != "env" && scope != "header" {
                return Err("分享包 credentialFields 的 scope 必須是 env 或 header".into());
            }
            let key = fo
                .get("key")
                .and_then(|v| v.as_str())
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .ok_or("分享包 credentialFields 缺少 key")?;
            if seen.contains(&(scope.to_string(), key.clone())) {
                return Err(format!("分享包 credentialFields 重複：{} {}", scope, key));
            }
            seen.push((scope.to_string(), key.clone()));
            let suggested = fo
                .get("suggestedVaultName")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            if !valid_ref_name(&suggested) {
                return Err(format!(
                    "分享包 credentialFields 的 suggestedVaultName 不合法（{}）",
                    key
                ));
            }
            let prefix = fo
                .get("prefix")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            if prefix.len() > 32 || prefix.contains('\n') || value_looks_secret(&prefix) {
                return Err(format!("分享包 credentialFields 的 prefix 不合法（{}）", key));
            }
            fields.push(json!({
                "scope": scope,
                "key": key,
                "label": fo.get("label").and_then(|v| v.as_str()).unwrap_or(&key),
                "required": fo.get("required").and_then(|v| v.as_bool()).unwrap_or(true),
                "prefix": prefix,
                "suggestedVaultName": suggested,
            }));
        }
    }
    Ok(fields)
}

pub(super) fn parse_connector_package(package: &Value) -> Result<ParsedPackage, String> {
    let obj = package
        .as_object()
        .ok_or("分享包格式錯誤：需要 JSON 物件")?;
    if obj.get("kind").and_then(|v| v.as_str()) != Some("meowse-connector") {
        return Err("分享包格式錯誤：kind 必須是 meowse-connector".into());
    }
    if obj.get("version").and_then(|v| v.as_u64()) != Some(1) {
        return Err("分享包版本不支援：只支援 version 1".into());
    }
    let name = obj
        .get("name")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or("分享包缺少 name")?;
    let transport = obj
        .get("transport")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    if transport != "stdio" && transport != "http" {
        return Err("分享包 transport 必須是 stdio 或 http".into());
    }
    let server = obj
        .get("server")
        .and_then(|v| v.as_object())
        .ok_or("分享包缺少 server 設定")?
        .clone();
    if transport == "stdio" {
        let cmd = server.get("command").and_then(|v| v.as_str()).unwrap_or("");
        if cmd.trim().is_empty() {
            return Err("分享包 server 缺少 command".into());
        }
    } else {
        let url = server.get("url").and_then(|v| v.as_str()).unwrap_or("");
        if !(url.starts_with("http://") || url.starts_with("https://")) {
            return Err("分享包 server 的 url 必須是 http:// 或 https:// 開頭".into());
        }
    }
    let fields = parse_credential_fields(obj)?;
    let removed_fields: Vec<String> = obj
        .get("removedFields")
        .and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default();
    // 包內若藏明文密鑰（手改包），預覽/套用一律拒絕，只報路徑不報值
    package_scan_gate(package)?;
    Ok(ParsedPackage {
        name,
        description: obj
            .get("description")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string()),
        transport,
        server,
        credential_fields: fields,
        removed_fields,
    })
}


/// 驗證分享包並回傳預覽摘要（不含任何密鑰值；包內藏明文密鑰直接拒絕）。
pub fn connector_import_preview(package: &Value) -> Result<Value, String> {
    let p = parse_connector_package(package)?;
    let mut warnings: Vec<String> = Vec::new();
    let endpoint = if p.transport == "http" {
        p.server.get("url").and_then(|v| v.as_str()).unwrap_or("").to_string()
    } else {
        p.server.get("command").and_then(|v| v.as_str()).unwrap_or("").to_string()
    };
    if p.transport == "stdio" {
        if endpoint.chars().any(|c| matches!(c, ';' | '&' | '|' | '`' | '\n')) {
            warnings.push("command 含有 shell 特殊字元，請確認來源可信".into());
        }
        if endpoint.starts_with('/') || endpoint.contains(":\\") {
            warnings.push("command 是絕對路徑，換機器可能需要調整".into());
        }
    } else if endpoint.starts_with("http://")
        && !endpoint.contains("localhost")
        && !endpoint.contains("127.0.0.1")
    {
        warnings.push("url 使用未加密的 http，憑證可能在傳輸中被看見".into());
    }
    let allow_background = p
        .server
        .get("allowBackground")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    if allow_background {
        warnings.push("此連接器允許背景執行（allowBackground）".into());
    }
    if p.server
        .get("tlsInsecureSkipVerify")
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
    {
        warnings.push("此連接器要求跳過 TLS 憑證驗證，匯入時會移除此設定".into());
    }
    let tool_permissions = p
        .server
        .get("toolPermissions")
        .cloned()
        .unwrap_or_else(|| json!({}));
    if let Some(tp) = tool_permissions.as_object() {
        let allow_count = tp
            .values()
            .filter(|v| v.as_str() == Some("allow"))
            .count();
        if allow_count > 0 {
            warnings.push(format!(
                "有 {} 個工具在包內設為 allow，匯入時會降為 ask（由你重新決定）",
                allow_count
            ));
        }
    }
    if !p.removed_fields.is_empty() {
        warnings.push(format!(
            "匯出端移除了這些機器專屬欄位，匯入後需自行補：{}",
            p.removed_fields.join("、")
        ));
    }
    let required_count = p
        .credential_fields
        .iter()
        .filter(|f| f["required"].as_bool().unwrap_or(false))
        .count();
    if required_count > 0 {
        warnings.push(format!("需要填寫 {} 個憑證欄位才能啟用", required_count));
    }
    let keys_of = |field: &str| -> Vec<String> {
        let mut ks: Vec<String> = p
            .server
            .get(field)
            .and_then(|v| v.as_object())
            .map(|m| m.keys().cloned().collect())
            .unwrap_or_default();
        ks.sort();
        ks
    };
    let args: Vec<String> = p
        .server
        .get("args")
        .and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default();
    let mut preview = Map::new();
    preview.insert("name".into(), json!(p.name));
    if let Some(desc) = &p.description {
        preview.insert("description".into(), json!(desc));
    }
    preview.insert("transport".into(), json!(p.transport));
    preview.insert("endpoint".into(), json!(endpoint));
    preview.insert("args".into(), json!(args));
    preview.insert("envKeys".into(), json!(keys_of("env")));
    preview.insert("headerKeys".into(), json!(keys_of("headers")));
    preview.insert("credentialFields".into(), Value::Array(p.credential_fields));
    preview.insert("toolPermissions".into(), tool_permissions);
    preview.insert("allowBackground".into(), json!(allow_background));
    preview.insert("removedFields".into(), json!(p.removed_fields));
    preview.insert("warnings".into(), json!(warnings));
    Ok(Value::Object(preview))
}
