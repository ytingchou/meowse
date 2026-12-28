// Phase3 拆分：自 src/v11.rs 機械搬移，行為不變。
#[allow(unused_imports)]
use super::*;


// ============================ 語音轉錄（whisper 偵測） ============================
// 路徑優先序：whisper.cpp（離線、真轉錄）> 瀏覽器聽寫（錄音同時 SpeechRecognition，
// 準確度/離線依瀏覽器）> 誠實標示未轉錄 + 安裝指引。Pi provider 目前無標準
// STT 介面，不假裝能用。

fn find_in_path(names: &[&str]) -> Option<PathBuf> {
    let path_var = effects::env_var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        for name in names {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
            #[cfg(windows)]
            {
                let exe = dir.join(format!("{}.exe", name));
                if exe.is_file() {
                    return Some(exe);
                }
            }
        }
    }
    None
}


fn run_with_timeout(
    cmd: &mut std::process::Command,
    timeout_secs: u64,
) -> Result<(bool, String, String), String> {
    util::hide_console_window(cmd);
    let mut child = effects::spawn_child(cmd
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped()))
        .map_err(|e| format!("啟動程序失敗：{}", e))?;
    let started = std::time::Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) => {
                if started.elapsed() > Duration::from_secs(timeout_secs) {
                    let _ = child.kill();
                    return Err(format!("程序執行超過 {} 秒，已中止", timeout_secs));
                }
                effects::pause(Duration::from_millis(50));
            }
            Err(e) => return Err(format!("等待程序失敗：{}", e)),
        }
    }
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    Ok((
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).to_string(),
        String::from_utf8_lossy(&out.stderr).to_string(),
    ))
}


#[derive(Clone, Debug, Default)]
pub struct VoiceStatus {
    pub whisper_path: String,
    pub whisper_flavor: String, // cpp | python | ""
    pub model_path: String,
    pub(crate) ffmpeg_path: String,
    pub ready: bool,
    pub missing: Vec<String>,
    pub(crate) guide: Vec<String>,
}


/// v0.23.1 B1：whisper 類型探測快取（路徑+mtime+size 失效，比照
/// browser detected()）。設定頁每次渲染都打 voice_status，不可每次
/// spawn `whisper --help`（同「點設定開 Chrome」同類副作用）。
fn detect_whisper_flavor(path: &Path) -> String {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    static CACHE: OnceLock<Mutex<HashMap<String, (u64, i64, String)>>> = OnceLock::new();
    let (size, mtime_ms) = effects::metadata(path)
        .map(|m| {
            let ms = m.modified().ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_millis() as i64).unwrap_or(0);
            (m.len(), ms)
        })
        .unwrap_or((0, 0));
    let key = path.display().to_string();
    if let Some(hit) = CACHE.get_or_init(|| Mutex::new(HashMap::new()))
        .lock_recover().get(&key).cloned()
    {
        if hit.0 == size && hit.1 == mtime_ms {
            return hit.2;
        }
    }
    let flavor = detect_whisper_flavor_uncached(path);
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
        .lock_recover()
        .insert(key, (size, mtime_ms, flavor.clone()));
    flavor
}


fn detect_whisper_flavor_uncached(path: &Path) -> String {
    let mut cmd = effects::command(path);
    cmd.arg("--help");
    match run_with_timeout(&mut cmd, 5) {
        Ok((_, stdout, stderr)) => {
            let text = format!("{}{}", stdout, stderr);
            if text.contains("-otxt") || text.contains("whisper.cpp") || text.contains("--output-txt") {
                "cpp".into()
            } else if text.contains("--output_format") || text.contains("--model") {
                "python".into()
            } else if path.file_name().map(|n| n.to_string_lossy().contains("whisper-cli")).unwrap_or(false) {
                "cpp".into()
            } else {
                String::new()
            }
        }
        Err(_) => String::new(),
    }
}


fn find_whisper_model(home: &Path, configured: &str) -> String {
    if !configured.trim().is_empty() {
        return configured.trim().to_string();
    }
    let mut dirs = vec![home.join("models"), PathBuf::from("models")];
    if let Ok(h) = effects::env_var("HOME").or_else(|_| effects::env_var("USERPROFILE")) {
        dirs.push(PathBuf::from(&h).join(".cache/whisper"));
        dirs.push(PathBuf::from(&h).join("whisper.cpp/models"));
    }
    let mut candidates: Vec<PathBuf> = Vec::new();
    for dir in dirs {
        if let Ok(rd) = effects::read_dir(&dir) {
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().to_lowercase();
                if name.starts_with("ggml") && name.ends_with(".bin") {
                    candidates.push(e.path());
                }
            }
        }
    }
    // 偏好 base > small > tiny > 其他（品質/速度平衡）
    let rank = |p: &PathBuf| {
        let n = p.file_name().map(|x| x.to_string_lossy().to_lowercase()).unwrap_or_default();
        if n.contains("base") { 0 } else if n.contains("small") { 1 }
        else if n.contains("tiny") { 2 } else { 3 }
    };
    candidates.sort_by_key(rank);
    candidates
        .first()
        .map(|p| p.display().to_string())
        .unwrap_or_default()
}


pub fn voice_status(home: &Path, settings: &VoiceSettings) -> VoiceStatus {
    let whisper_path = if !settings.whisper_path.trim().is_empty() {
        settings.whisper_path.trim().to_string()
    } else {
        find_in_path(&["whisper-cli", "whisper-cpp", "whisper"])
            .map(|p| p.display().to_string())
            .unwrap_or_default()
    };
    let flavor = if whisper_path.is_empty() {
        String::new()
    } else {
        detect_whisper_flavor(Path::new(&whisper_path))
    };
    let model_path = find_whisper_model(home, &settings.model_path);
    let ffmpeg_path = if !settings.ffmpeg_path.trim().is_empty() {
        settings.ffmpeg_path.trim().to_string()
    } else {
        find_in_path(&["ffmpeg"]).map(|p| p.display().to_string()).unwrap_or_default()
    };
    let mut missing = Vec::new();
    if whisper_path.is_empty() {
        missing.push("whisper 執行檔（whisper-cli）".into());
    } else if flavor.is_empty() {
        missing.push("whisper 執行檔類型無法辨識（--help 無 whisper.cpp/python 特徵）".into());
    }
    if flavor == "cpp" && (model_path.is_empty() || !Path::new(&model_path).is_file()) {
        missing.push("ggml 模型檔（ggml-base.bin 等）".into());
    }
    if ffmpeg_path.is_empty() {
        missing.push("ffmpeg（webm/opus 轉 wav 需要；wav 上傳可免）".into());
    }
    let ready = !whisper_path.is_empty()
        && !flavor.is_empty()
        && (flavor == "python" || Path::new(&model_path).is_file());
    VoiceStatus {
        whisper_path,
        whisper_flavor: flavor,
        model_path,
        ffmpeg_path,
        ready,
        missing,
        guide: vec![
            "離線轉錄安裝（whisper.cpp）：1) 下載/編譯 whisper.cpp 取得 whisper-cli，放到 PATH 或在 Settings 填路徑；2) 下載 ggml 模型（如 ggml-base.bin，約 140MB）放到 Meowse 資料目錄 models/ 或在 Settings 填路徑；3) 安裝 ffmpeg 並確認在 PATH（瀏覽器錄的 webm 需轉 wav）。".into(),
            "沒有 whisper 時：錄音同時瀏覽器聽寫（Chrome/Edge SpeechRecognition）會把文字附上；都沒有就誠實標示未轉錄，音檔仍存 Library 可下載。".into(),
            "公司離線環境：whisper.cpp + 模型 + ffmpeg 都可離線攜帶（免安裝執行檔 + 模型檔），不需要網路。".into(),
        ],
    }
}


pub(crate) fn voice_status_json(home: &Path, settings: &VoiceSettings) -> Value {
    let st = voice_status(home, settings);
    json!({
        "ready": st.ready,
        "whisperPath": st.whisper_path,
        "whisperFlavor": st.whisper_flavor,
        "modelPath": st.model_path,
        "ffmpegPath": st.ffmpeg_path,
        "missing": st.missing,
        "guide": st.guide,
        "browserDictation": "錄音時若瀏覽器支援 SpeechRecognition 會同步聽寫附上（準確度依瀏覽器，Edge/Chrome 可能需網路語音服務）",
        "piProviderStt": "Pi provider 目前無標準語音轉錄介面，未接入（不假裝）",
    })
}


/// 真轉錄一個音檔。失敗回 Err 說明缺什麼/哪一步失敗。
pub fn transcribe_file(
    home: &Path,
    settings: &VoiceSettings,
    audio_path: &Path,
) -> Result<String, String> {
    let st = voice_status(home, settings);
    if st.whisper_path.is_empty() {
        return Err("未偵測到 whisper 執行檔，無法離線轉錄（見安裝指引）".into());
    }
    if st.whisper_flavor.is_empty() {
        return Err(format!(
            "whisper 執行檔 {} 類型無法辨識（--help 無 whisper.cpp/python 特徵）",
            st.whisper_path
        ));
    }
    let lang = if settings.language.trim().is_empty() {
        "zh".to_string()
    } else {
        settings.language.trim().to_string()
    };
    let tmp_dir = home.join("tmp-transcribe");
    effects::ensure_dir_all(&tmp_dir).map_err(|e| e.to_string())?;
    let stamp = format!("{}-{}", util::now_ms(), effects::process_id());
    let ext = audio_path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let wav_path = if ext == "wav" {
        audio_path.to_path_buf()
    } else {
        if st.ffmpeg_path.is_empty() {
            return Err(format!(
                "音檔是 {} 格式需 ffmpeg 轉 wav，但未偵測到 ffmpeg",
                if ext.is_empty() { "未知" } else { &ext }
            ));
        }
        let out = tmp_dir.join(format!("{}.wav", stamp));
        let mut cmd = effects::command(&st.ffmpeg_path);
        cmd.args(["-y", "-i"])
            .arg(audio_path)
            .args(["-ar", "16000", "-ac", "1"])
            .arg(&out);
        let (ok, _, stderr) = run_with_timeout(&mut cmd, 120)?;
        if !ok || !out.is_file() {
            let tail: String = stderr.chars().rev().take(300).collect::<String>().chars().rev().collect();
            return Err(format!("ffmpeg 轉檔失敗：{}", tail));
        }
        out
    };
    let transcript = if st.whisper_flavor == "cpp" {
        if !Path::new(&st.model_path).is_file() {
            return Err("whisper.cpp 缺 ggml 模型檔（放到 models/ 或 Settings 填路徑）".into());
        }
        let out_base = tmp_dir.join(&stamp);
        let mut cmd = effects::command(&st.whisper_path);
        cmd.args(["-m", &st.model_path, "-f"])
            .arg(&wav_path)
            .args(["-otxt", "-of"])
            .arg(&out_base)
            .args(["-l", &lang, "--no-timestamps"]);
        let (ok, stdout, stderr) = run_with_timeout(&mut cmd, 300)?;
        let txt_path = tmp_dir.join(format!("{}.txt", stamp));
        if txt_path.is_file() {
            effects::read_string(&txt_path).map_err(|e| e.to_string())?
        } else if ok && !stdout.trim().is_empty() {
            stdout
        } else {
            let tail: String = stderr.chars().rev().take(300).collect::<String>().chars().rev().collect();
            return Err(format!("whisper.cpp 轉錄失敗：{}", tail));
        }
    } else {
        // OpenAI whisper (python)：--model 用模型名稱或路徑
        let model = if settings.model_path.trim().is_empty() {
            "base".to_string()
        } else {
            settings.model_path.trim().to_string()
        };
        let mut cmd = effects::command(&st.whisper_path);
        cmd.arg(&wav_path).args([
            "--model", &model,
            "--language", &lang,
            "--output_format", "txt",
            "--output_dir",
        ]).arg(&tmp_dir).args(["--fp16", "False"]);
        let (ok, _, stderr) = run_with_timeout(&mut cmd, 300)?;
        let stem = wav_path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        let txt_path = tmp_dir.join(format!("{}.txt", stem));
        if txt_path.is_file() {
            effects::read_string(&txt_path).map_err(|e| e.to_string())?
        } else {
            let tail: String = stderr.chars().rev().take(300).collect::<String>().chars().rev().collect();
            return Err(format!("whisper (python) 轉錄失敗（ok={}）：{}", ok, tail));
        }
    };
    // 清理暫存（wav 是轉出來的才刪；原始音檔保留在 Library）
    if wav_path.starts_with(&tmp_dir) {
        let _ = effects::delete_file(&wav_path);
    }
    let _ = effects::delete_file(tmp_dir.join(format!("{}.txt", stamp)));
    let text = transcript.trim().to_string();
    if text.is_empty() {
        return Err("轉錄結果為空（音檔可能無語音或模型不支援此語言）".into());
    }
    Ok(text)
}


// ============================ v0.11 結構化卡片（widget/letter/map） ============================

pub fn validate_card_v11(kind: &str, args: &Value) -> Result<Value, String> {
    let title = args["title"].as_str().unwrap_or("").trim().to_string();
    match kind {
        "widget" => {
            let html = args["html"].as_str().unwrap_or("");
            if html.trim().is_empty() {
                return Err("meowse_card_widget 需要 html（完整互動片段，sandbox iframe 渲染）".into());
            }
            if html.chars().count() > 65_536 {
                return Err("meowse_card_widget html 上限 64K 字元".into());
            }
            let height = args["height"].as_i64().unwrap_or(320).clamp(80, 1200);
            let state = if args["state"].is_object() {
                args["state"].clone()
            } else {
                json!({})
            };
            Ok(json!({
                "type": "widget",
                "title": if title.is_empty() { "互動小工具".into() } else { title },
                "html": html,
                "height": height,
                "state": state,
            }))
        }
        "letter" => {
            let body = args["body"].as_str().unwrap_or("").trim().to_string();
            let mut sections = Vec::new();
            if let Some(list) = args["sections"].as_array() {
                if list.len() > 20 {
                    return Err("meowse_card_letter sections 上限 20 段".into());
                }
                for s in list {
                    let heading = s["heading"].as_str().unwrap_or("").trim();
                    let text = s["body"].as_str().unwrap_or("").trim();
                    if heading.is_empty() && text.is_empty() {
                        continue;
                    }
                    sections.push(json!({"heading": heading, "body": text}));
                }
            }
            if body.is_empty() && sections.is_empty() {
                return Err("meowse_card_letter 需要 body 或 sections".into());
            }
            if body.chars().count() > 20_000 {
                return Err("meowse_card_letter body 上限 20000 字元".into());
            }
            Ok(json!({
                "type": "letter",
                "title": if title.is_empty() { "簡報".into() } else { title },
                "subtitle": args["subtitle"].as_str().unwrap_or(""),
                "date": args["date"].as_str().unwrap_or(""),
                "body": body,
                "sections": sections,
            }))
        }
        "map" => {
            let lat = args["lat"].as_f64().ok_or("meowse_card_map 需要 lat（緯度 -90..90）")?;
            let lon = args["lon"].as_f64().ok_or("meowse_card_map 需要 lon（經度 -180..180）")?;
            if !(-90.0..=90.0).contains(&lat) || !(-180.0..=180.0).contains(&lon) {
                return Err("meowse_card_map lat/lon 超出範圍".into());
            }
            let zoom = args["zoom"].as_i64().unwrap_or(14).clamp(1, 18);
            let mut markers = Vec::new();
            if let Some(list) = args["markers"].as_array() {
                if list.len() > 20 {
                    return Err("meowse_card_map markers 上限 20 個".into());
                }
                for m in list {
                    let mlat = m["lat"].as_f64().ok_or("meowse_card_map marker 需要 lat")?;
                    let mlon = m["lon"].as_f64().ok_or("meowse_card_map marker 需要 lon")?;
                    if !(-90.0..=90.0).contains(&mlat) || !(-180.0..=180.0).contains(&mlon) {
                        return Err("meowse_card_map marker lat/lon 超出範圍".into());
                    }
                    markers.push(json!({
                        "lat": mlat, "lon": mlon,
                        "label": m["label"].as_str().unwrap_or(""),
                    }));
                }
            }
            if markers.is_empty() {
                markers.push(json!({"lat": lat, "lon": lon, "label": title.clone()}));
            }
            Ok(json!({
                "type": "map",
                "title": if title.is_empty() { "地圖".into() } else { title },
                "lat": lat, "lon": lon, "zoom": zoom,
                "markers": markers,
                "note": args["note"].as_str().unwrap_or(""),
                "osmUrl": format!(
                    "https://www.openstreetmap.org/?mlat={}&mlon={}#map={}/{}/{}",
                    lat, lon, zoom, lat, lon
                ),
                "googleUrl": format!("https://www.google.com/maps/search/?api=1&query={},{}", lat, lon),
            }))
        }
        other => Err(format!("未知卡片類型「{}」（widget/letter/map）", other)),
    }
}


// ============================ 品味主題彙整 + 語意摘要驗證 ============================

fn topic_tokens(title: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    // 英文詞
    let stop = ["the", "and", "for", "with", "from", "this", "that", "your", "you", "are", "how", "what", "why"];
    for word in title.to_lowercase().split(|c: char| !c.is_ascii_alphanumeric()) {
        if word.len() >= 3 && !stop.contains(&word) && !out.iter().any(|x| x == word) {
            out.push(word.to_string());
        }
    }
    // CJK bigram
    let cjk: Vec<char> = title
        .chars()
        .filter(|c| ('\u{4e00}'..='\u{9fff}').contains(c))
        .collect();
    for pair in cjk.windows(2) {
        let tok: String = pair.iter().collect();
        if !out.contains(&tok) {
            out.push(tok);
        }
    }
    out
}


/// 主題分數彙整（訊號權重 × 30 天半衰期衰減）：回傳 (偏好主題, 反感主題)
/// 每項 (主題, 分數, 證據標題)
pub fn taste_topics(
    taste: &[Value],
    now_ms: i64,
) -> (Vec<(String, f64, Vec<String>)>, Vec<(String, f64, Vec<String>)>) {
    let weight = |kind: &str| -> f64 {
        match kind {
            "love" => 2.0,
            "discuss" => 1.5,
            "idea-run" => 1.0,
            "unlove" => -1.0,
            "delete" => -1.5,
            "idea-skip" => -1.0,
            _ => 0.0,
        }
    };
    let mut scores: HashMap<String, (f64, Vec<String>)> = HashMap::new();
    for t in taste {
        let kind = t["kind"].as_str().unwrap_or("");
        let w = weight(kind);
        if w == 0.0 {
            continue;
        }
        let title = t["title"].as_str().unwrap_or("").trim();
        if title.is_empty() {
            continue;
        }
        let ts = t["ts"].as_i64().unwrap_or(now_ms);
        let age_days = ((now_ms - ts).max(0) as f64) / 86_400_000.0;
        let decay = 0.5f64.powf(age_days / 30.0);
        for tok in topic_tokens(title) {
            let entry = scores.entry(tok).or_insert((0.0, Vec::new()));
            entry.0 += w * decay;
            if entry.1.len() < 3 && !entry.1.iter().any(|x| x == title) {
                entry.1.push(title.to_string());
            }
        }
    }
    let mut liked: Vec<(String, f64, Vec<String>)> = Vec::new();
    let mut disliked: Vec<(String, f64, Vec<String>)> = Vec::new();
    for (tok, (score, evidence)) in scores {
        if score >= 1.0 {
            liked.push((tok, score, evidence));
        } else if score <= -1.0 {
            disliked.push((tok, score, evidence));
        }
    }
    liked.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    disliked.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
    liked.truncate(10);
    disliked.truncate(10);
    (liked, disliked)
}


/// TASTE.md v2：主題分數 + 證據 +（可選）語意摘要段
pub(crate) fn taste_profile_md_v2(
    taste: &[Value],
    date: &str,
    now_ms: i64,
    semantic: Option<&str>,
) -> String {
    let base = crate::v09::taste_profile_md(taste, date);
    let (liked, disliked) = taste_topics(taste, now_ms);
    let mut out = base;
    out.push_str("\n## 主題彙整（訊號權重 × 30 天半衰期，規則式）\n");
    if liked.is_empty() && disliked.is_empty() {
        out.push_str("- （訊號不足，尚無主題達到門檻）\n");
    }
    for (tok, score, evidence) in &liked {
        out.push_str(&format!(
            "- 偏好主題「{}」（分數 {:.1}；證據：{}）\n",
            tok,
            score,
            evidence.join("、")
        ));
    }
    for (tok, score, evidence) in &disliked {
        out.push_str(&format!(
            "- 反感主題「{}」（分數 {:.1}；證據：{}）\n",
            tok,
            score,
            evidence.join("、")
        ));
    }
    out.push_str("\n## 語意品味摘要（fast 模型，證據逐字驗證）\n");
    match semantic {
        Some(text) if !text.trim().is_empty() => {
            out.push_str(text.trim());
            out.push('\n');
        }
        _ => {
            out.push_str("- （尚無語意摘要：無 Pi 或自我改進尚未產生；上方規則式彙整照常注入 Feed prompt）\n");
        }
    }
    out
}


pub(crate) fn build_semantic_taste_prompt(taste: &[Value]) -> String {
    let mut lines = Vec::new();
    for t in taste.iter().take(60) {
        lines.push(format!(
            "- {}: {}",
            t["kind"].as_str().unwrap_or(""),
            t["title"].as_str().unwrap_or("")
        ));
    }
    format!(
        "[MEOWSE_TASTE] 依以下使用者對 Feed/Ideas 的回饋訊號，歸納品味主題。\n\
         只輸出以下格式，每行一條，最多 8 行，不要其他文字：\n\
         偏好：<主題>｜證據：<上方出現過的標題原文>\n\
         反感：<主題>｜證據：<上方出現過的標題原文>\n\
         證據標題必須逐字複製上方標題；沒有足夠訊號就輸出「無」一行。\n\n訊號：\n{}",
        lines.join("\n")
    )
}


/// 驗證語意品味輸出：證據標題必須真的出現在 taste 訊號中，否則丟棄該行。
/// 回傳 (接受的行, 丟棄數)
pub fn validate_semantic_taste(text: &str, taste: &[Value]) -> (Vec<String>, usize) {
    let titles: Vec<String> = taste
        .iter()
        .map(|t| t["title"].as_str().unwrap_or("").trim().to_string())
        .filter(|t| !t.is_empty())
        .collect();
    let mut accepted = Vec::new();
    let mut rejected = 0usize;
    for line in text.lines() {
        let line = line.trim().trim_start_matches(['-', '*', ' ']);
        if line.is_empty() || line == "無" {
            continue;
        }
        if !(line.starts_with("偏好：") || line.starts_with("反感：")) {
            rejected += 1;
            continue;
        }
        let evidence = line
            .split("證據：")
            .nth(1)
            .map(|s| s.trim().trim_matches(['「', '」', '"']))
            .unwrap_or("");
        if !evidence.is_empty() && titles.iter().any(|t| t == evidence) {
            accepted.push(format!("- {}", line));
        } else {
            rejected += 1;
        }
    }
    (accepted, rejected)
}


// ============================ claim 出處回填 ============================

/// 從記憶檔內容回填舊事實 claim（原始出處未知，誠實標記，不捏造來源）。
/// files: (相對路徑, 內容)；existing: 現有 claims（去重用）。
/// 回傳新建 claims（呼叫端併入 db.claims 並存檔）。
pub(crate) fn backfill_claims_from_files(
    files: &[(String, String)],
    existing: &[Value],
    date: &str,
) -> Vec<Value> {
    let norm = |t: &str| t.trim().trim_start_matches(['-', '*', ' ']).to_lowercase();
    let mut known: Vec<String> = existing
        .iter()
        .map(|c| format!("{}|{}", c["path"].as_str().unwrap_or(""), norm(c["text"].as_str().unwrap_or(""))))
        .collect();
    let mut out = Vec::new();
    for (path, content) in files {
        for (i, line) in content.lines().enumerate() {
            let trimmed = line.trim();
            if !trimmed.starts_with("- ") && !trimmed.starts_with("* ") {
                continue;
            }
            if trimmed.contains("claim:") {
                continue; // 已有出處標記
            }
            let text = trimmed[2..].trim();
            if text.chars().count() < 4 {
                continue;
            }
            // 跳過範本/說明行
            if text.starts_with("（") || text.starts_with("(") || text.contains("Meowse 依") {
                continue;
            }
            let key = format!("{}|{}", path, norm(text));
            if known.contains(&key) {
                continue;
            }
            known.push(key);
            out.push(json!({
                "id": util::new_id("claim"),
                "text": text,
                "path": path,
                "source": "舊記憶回填（原始出處未知，v0.11 補建出處標記）",
                "sourceChatId": "",
                "date": date,
                "createdAt": util::now_ms(),
                "status": "active",
                "supersedes": "",
                "supersededBy": "",
                "backfilled": true,
                "line": i + 1,
            }));
        }
    }
    out
}
