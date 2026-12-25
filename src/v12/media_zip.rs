// Phase3 拆分：自 src/v12.rs 機械搬移，行為不變。
#[allow(unused_imports)]
use super::*;


// ---- 本地 TTS（OS 語音合成，離線）----
#[derive(Clone, Debug, PartialEq)]
pub struct TtsEngine {
    pub name: String,
    pub(crate) available: bool,
    pub(crate) detail: String,
}

pub fn detect_tts_engines() -> Vec<TtsEngine> {
    let mut out = Vec::new();
    #[cfg(target_os = "linux")]
    {
        out.push(TtsEngine {
            name: "espeak-ng".into(),
            available: which("espeak-ng").is_some() || which("espeak").is_some(),
            detail: "espeak-ng/espeak 離線合成 wav".into(),
        });
        out.push(TtsEngine {
            name: "spd-say".into(),
            available: which("spd-say").is_some(),
            detail: "speech-dispatcher 直接朗讀（不產檔）".into(),
        });
    }
    #[cfg(windows)]
    {
        out.push(TtsEngine {
            name: "windows-speech".into(),
            available: true,
            detail: "System.Speech.Synthesis（Windows 內建）合成 wav".into(),
        });
    }
    out.push(TtsEngine {
        name: "browser".into(),
        available: true,
        detail: "瀏覽器 speechSynthesis（聲音/速度可在 Settings 調）".into(),
    });
    out
}

/// 合成 wav bytes。engine=auto 依平台挑可用者；不可用誠實報錯附安裝指引。
pub(crate) fn tts_synthesize_wav(text: &str, engine: &str, voice: &str, rate: f64) -> Result<Vec<u8>, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("TTS 文字不可為空".into());
    }
    let rate = if rate <= 0.0 { 1.0 } else { rate.clamp(0.5, 2.0) };
    #[cfg(target_os = "linux")]
    {
        let want_espeak = engine == "auto" || engine == "espeak-ng" || engine == "espeak";
        if want_espeak {
            if let Some(bin) = which("espeak-ng").or_else(|| which("espeak")) {
                let wpm = format!("{}", (175.0 * rate) as i32);
                let mut args: Vec<String> = vec!["--stdout".into(), "-s".into(), wpm];
                if !voice.trim().is_empty() {
                    args.push("-v".into());
                    args.push(voice.trim().into());
                }
                let mut child = effects::spawn_child(util::command_no_window(bin)
                    .args(&args)
                    .stdin(std::process::Stdio::piped())
                    .stdout(std::process::Stdio::piped())
                    .stderr(std::process::Stdio::piped()))
                    .map_err(|e| e.to_string())?;
                child.stdin.take().unwrap().write_all(text.as_bytes()).map_err(|e| e.to_string())?;
                let out = child.wait_with_output().map_err(|e| e.to_string())?;
                if out.status.success() && out.stdout.starts_with(b"RIFF") {
                    return Ok(out.stdout);
                }
                return Err(format!("espeak 合成失敗：{}", String::from_utf8_lossy(&out.stderr).trim()));
            }
            if engine != "auto" {
                return Err("找不到 espeak-ng（安裝：sudo apt install espeak-ng），或改用瀏覽器 TTS".into());
            }
        }
    }
    #[cfg(windows)]
    {
        if engine == "auto" || engine == "windows-speech" {
            let script = windows_tts_script(voice, rate);
            let mut child = effects::spawn_child(util::command_no_window("powershell.exe")
                .args(["-NoProfile", "-NonInteractive", "-Command", &script])
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped()))
                .map_err(|e| e.to_string())?;
            child.stdin.take().unwrap().write_all(text.as_bytes()).map_err(|e| e.to_string())?;
            let out = child.wait_with_output().map_err(|e| e.to_string())?;
            if out.status.success() && out.stdout.starts_with(b"RIFF") {
                return Ok(out.stdout);
            }
            return Err(format!("Windows 語音合成失敗：{}", String::from_utf8_lossy(&out.stderr).trim()));
        }
    }
    let _ = (voice, rate);
    Err("本地 TTS 引擎不可用（Linux 請安裝 espeak-ng；或用瀏覽器 TTS 朗讀）".into())
}

#[allow(dead_code)] // Phase3 窄化後顯露：保留供平台/未來呼叫，行為不變
fn windows_tts_script(voice: &str, rate: f64) -> String {
    // 文字走 stdin，腳本不含使用者文字；voice 只允許英數空白連字號
    let safe_voice: String = voice.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '-')).collect();
    let rate_i = ((rate - 1.0) * 5.0).round() as i32;
    let select = if safe_voice.trim().is_empty() {
        String::new()
    } else {
        format!("try{{$s.SelectVoice('{}')}}catch{{}};", safe_voice.trim())
    };
    format!(
        "$ErrorActionPreference='Stop';Add-Type -AssemblyName System.Speech;\
         $text=[Console]::In.ReadToEnd();$s=New-Object System.Speech.Synthesis.SpeechSynthesizer;\
         {}$s.Rate={};$ms=New-Object IO.MemoryStream;$s.SetOutputToWaveStream($ms);\
         $s.Speak($text);$s.Dispose();$bytes=$ms.ToArray();\
         [Console]::OpenStandardOutput().Write($bytes,0,$bytes.Length)",
        select,
        rate_i.clamp(-10, 10)
    )
}

/// wav 串接（同格式 PCM）：解析 data chunk 後合併，重寫 header
pub fn wav_concat(parts: &[Vec<u8>]) -> Result<Vec<u8>, String> {
    if parts.is_empty() {
        return Err("沒有音訊片段可串接".into());
    }
    let mut fmt: Option<Vec<u8>> = None;
    let mut data: Vec<u8> = Vec::new();
    for part in parts {
        let (f, d) = wav_parse(part)?;
        if let Some(existing) = &fmt {
            if *existing != f {
                return Err("音訊片段格式不一致，無法串接".into());
            }
        } else {
            fmt = Some(f);
        }
        data.extend_from_slice(&d);
    }
    let fmt = fmt.unwrap();
    let mut out: Vec<u8> = Vec::new();
    let riff_size = 4 + (8 + fmt.len()) + (8 + data.len());
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(riff_size as u32).to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&(fmt.len() as u32).to_le_bytes());
    out.extend_from_slice(&fmt);
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(&data);
    Ok(out)
}

pub fn wav_parse(wav: &[u8]) -> Result<(Vec<u8>, Vec<u8>), String> {
    if wav.len() < 44 || &wav[0..4] != b"RIFF" || &wav[8..12] != b"WAVE" {
        return Err("不是合法 WAV".into());
    }
    let mut pos = 12;
    let mut fmt = None;
    let mut data = None;
    while pos + 8 <= wav.len() {
        let id = &wav[pos..pos + 4];
        let size = u32::from_le_bytes([wav[pos + 4], wav[pos + 5], wav[pos + 6], wav[pos + 7]]) as usize;
        let start = pos + 8;
        let end = (start + size).min(wav.len());
        if id == b"fmt " {
            fmt = Some(wav[start..end].to_vec());
        } else if id == b"data" {
            data = Some(wav[start..end].to_vec());
        }
        pos = end + (size % 2);
    }
    match (fmt, data) {
        (Some(f), Some(d)) => Ok((f, d)),
        _ => Err("WAV 缺 fmt/data chunk".into()),
    }
}

/// Podcast 腳本切段（依段落/句號，單段上限字數供 TTS）
pub fn podcast_segments(script: &str, max_chars: usize) -> Vec<String> {
    let mut segments: Vec<String> = Vec::new();
    for para in script.split('\n') {
        let para = para.trim().trim_start_matches('#').trim();
        if para.is_empty() {
            continue;
        }
        let mut cur = String::new();
        for ch in para.chars() {
            cur.push(ch);
            if (matches!(ch, '。' | '！' | '？' | '.' | '!' | '?') && cur.chars().count() >= max_chars / 2)
                || cur.chars().count() >= max_chars
            {
                segments.push(cur.trim().to_string());
                cur = String::new();
            }
        }
        if !cur.trim().is_empty() {
            segments.push(cur.trim().to_string());
        }
    }
    segments.into_iter().filter(|s| !s.is_empty()).collect()
}


// ---- 影片抽幀（ffmpeg 外部程序，誠實偵測）----
pub(crate) fn ffmpeg_path(configured: &str) -> Option<PathBuf> {
    if !configured.trim().is_empty() {
        let p = PathBuf::from(configured.trim());
        if p.is_file() {
            return Some(p);
        }
    }
    which("ffmpeg")
}

pub fn video_frame_timestamps(duration_secs: f64, count: usize) -> Vec<f64> {
    if duration_secs <= 0.0 || count == 0 {
        return vec![];
    }
    (0..count)
        .map(|i| duration_secs * (i as f64 + 0.5) / count as f64)
        .collect()
}

pub(crate) fn extract_video_frames(
    ffmpeg: &Path,
    video: &Path,
    out_dir: &Path,
    count: usize,
) -> Result<Vec<PathBuf>, String> {
    effects::ensure_dir_all(out_dir).map_err(|e| e.to_string())?;
    // 先探長度（ffmpeg -i stderr 解析 Duration）
    let probe = effects::command_output(util::command_no_window(ffmpeg)
        .args(["-i", &video.to_string_lossy()]))
        .map_err(|e| e.to_string())?;
    let stderr = String::from_utf8_lossy(&probe.stderr).to_string();
    let duration = parse_ffmpeg_duration(&stderr).unwrap_or(10.0);
    let mut frames = Vec::new();
    for (i, ts) in video_frame_timestamps(duration, count.clamp(1, 12)).iter().enumerate() {
        let out = out_dir.join(format!("frame-{:02}.jpg", i + 1));
        let status = effects::command_status(util::command_no_window(ffmpeg)
            .args([
                "-y", "-ss", &format!("{:.2}", ts), "-i", &video.to_string_lossy(),
                "-frames:v", "1", "-q:v", "3", &out.to_string_lossy(),
            ])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null()))
            .map_err(|e| e.to_string())?;
        if status.success() && out.is_file() {
            frames.push(out);
        }
    }
    if frames.is_empty() {
        return Err("ffmpeg 抽幀失敗（檔案可能不是支援的影片格式）".into());
    }
    Ok(frames)
}

pub fn parse_ffmpeg_duration(stderr: &str) -> Option<f64> {
    let pos = stderr.find("Duration:")?;
    let rest = &stderr[pos + 9..];
    let time_str = rest.trim().split(',').next()?;
    let parts: Vec<&str> = time_str.split(':').collect();
    if parts.len() != 3 {
        return None;
    }
    let h: f64 = parts[0].trim().parse().ok()?;
    let m: f64 = parts[1].trim().parse().ok()?;
    let s: f64 = parts[2].trim().parse().ok()?;
    Some(h * 3600.0 + m * 60.0 + s)
}

pub fn is_video_name(name: &str) -> bool {
    let lower = name.to_lowercase();
    [".mp4", ".mov", ".webm", ".mkv", ".avi", ".m4v"].iter().any(|e| lower.ends_with(e))
}


// ============================ ZIP 讀取（手寫 inflate）+ 聊天匯出匯入 ============================

struct BitReader<'a> {
    data: &'a [u8],
    pos: usize,
    bit: u32,
}

impl<'a> BitReader<'a> {
    fn bits(&mut self, n: u32) -> Result<u32, String> {
        let mut v = 0u32;
        for i in 0..n {
            if self.pos >= self.data.len() {
                return Err("deflate 資料截斷".into());
            }
            let b = (self.data[self.pos] >> self.bit) & 1;
            v |= (b as u32) << i;
            self.bit += 1;
            if self.bit == 8 {
                self.bit = 0;
                self.pos += 1;
            }
        }
        Ok(v)
    }
    fn align_byte(&mut self) {
        if self.bit != 0 {
            self.bit = 0;
            self.pos += 1;
        }
    }
}

struct Huffman {
    // canonical: counts per length + sorted symbols
    counts: [u16; 16],
    symbols: Vec<u16>,
}

impl Huffman {
    pub(super) fn new(lengths: &[u8]) -> Huffman {
        let mut counts = [0u16; 16];
        for &l in lengths {
            if l > 0 {
                counts[l as usize] += 1;
            }
        }
        let mut offsets = [0u16; 16];
        for i in 1..16 {
            offsets[i] = offsets[i - 1] + counts[i - 1];
        }
        let mut symbols = vec![0u16; lengths.iter().filter(|&&l| l > 0).count()];
        for (sym, &l) in lengths.iter().enumerate() {
            if l > 0 {
                symbols[offsets[l as usize] as usize] = sym as u16;
                offsets[l as usize] += 1;
            }
        }
        Huffman { counts, symbols }
    }
    fn decode(&self, br: &mut BitReader) -> Result<u16, String> {
        let mut code: i32 = 0;
        let mut first: i32 = 0;
        let mut index: i32 = 0;
        for len in 1..16 {
            code |= br.bits(1)? as i32;
            let count = self.counts[len] as i32;
            if code - first < count {
                let idx = (index + (code - first)) as usize;
                return self.symbols.get(idx).copied().ok_or_else(|| "huffman 符號越界".to_string());
            }
            index += count;
            first = (first + count) << 1;
            code <<= 1;
        }
        Err("huffman 解碼失敗".into())
    }
}

const LENGTH_BASE: [u32; 29] = [3,4,5,6,7,8,9,10,11,13,15,17,19,23,27,31,35,43,51,59,67,83,99,115,131,163,195,227,258];

const LENGTH_EXTRA: [u32; 29] = [0,0,0,0,0,0,0,0,1,1,1,1,2,2,2,2,3,3,3,3,4,4,4,4,5,5,5,5,0];

const DIST_BASE: [u32; 30] = [1,2,3,4,5,7,9,13,17,25,33,49,65,97,129,193,257,385,513,769,1025,1537,2049,3073,4097,6145,8193,12289,16385,24577];

const DIST_EXTRA: [u32; 30] = [0,0,0,0,1,1,2,2,3,3,4,4,5,5,6,6,7,7,8,8,9,9,10,10,11,11,12,12,13,13];


/// Phase3 深度攤平：deflate dynamic block 的 code length 讀取。
fn read_dynamic_huffman(br: &mut BitReader) -> Result<(Huffman, Huffman), String> {
    let hlit = br.bits(5)? as usize + 257;
    let hdist = br.bits(5)? as usize + 1;
    let hclen = br.bits(4)? as usize + 4;
    const ORDER: [usize; 19] = [16,17,18,0,8,7,9,6,10,5,11,4,12,3,13,2,14,1,15];
    let mut code_lengths = [0u8; 19];
    for i in 0..hclen {
        code_lengths[ORDER[i]] = br.bits(3)? as u8;
    }
    let code_huff = Huffman::new(&code_lengths);
    let total = hlit + hdist;
    let mut lengths = vec![0u8; total];
    let mut i = 0;
    while i < total {
        let sym = code_huff.decode(br)?;
        match sym {
            0..=15 => {
                lengths[i] = sym as u8;
                i += 1;
            }
            16 => {
                if i == 0 {
                    return Err("deflate repeat 無前值".into());
                }
                let prev = lengths[i - 1];
                let repeat = 3 + br.bits(2)? as usize;
                for _ in 0..repeat {
                    if i >= total { return Err("deflate 長度溢出".into()); }
                    lengths[i] = prev;
                    i += 1;
                }
            }
            17 => {
                let repeat = 3 + br.bits(3)? as usize;
                i = (i + repeat).min(total);
            }
            18 => {
                let repeat = 11 + br.bits(7)? as usize;
                i = (i + repeat).min(total);
            }
            _ => return Err("deflate code length 符號錯誤".into()),
        }
    }
    Ok((Huffman::new(&lengths[..hlit]), Huffman::new(&lengths[hlit..])))
}

/// RFC 1951 inflate（raw deflate，zip method 8）
pub fn inflate(data: &[u8]) -> Result<Vec<u8>, String> {
    let mut br = BitReader { data, pos: 0, bit: 0 };
    let mut out: Vec<u8> = Vec::new();
    loop {
        let bfinal = br.bits(1)?;
        let btype = br.bits(2)?;
        match btype {
            0 => {
                br.align_byte();
                if br.pos + 4 > data.len() {
                    return Err("stored block 截斷".into());
                }
                let len = u16::from_le_bytes([data[br.pos], data[br.pos + 1]]) as usize;
                br.pos += 4;
                if br.pos + len > data.len() {
                    return Err("stored block 資料不足".into());
                }
                out.extend_from_slice(&data[br.pos..br.pos + len]);
                br.pos += len;
            }
            1 | 2 => {
                let (lit, dist) = if btype == 1 {
                    let mut lit_lengths = [0u8; 288];
                    for (i, l) in lit_lengths.iter_mut().enumerate() {
                        *l = match i {
                            0..=143 => 8,
                            144..=255 => 9,
                            256..=279 => 7,
                            _ => 8,
                        };
                    }
                    (Huffman::new(&lit_lengths), Huffman::new(&[5u8; 30]))
                } else {
                    read_dynamic_huffman(&mut br)?
                };
                loop {
                    let sym = lit.decode(&mut br)?;
                    match sym {
                        0..=255 => out.push(sym as u8),
                        256 => break,
                        257..=285 => {
                            let idx = (sym - 257) as usize;
                            if idx >= 29 {
                                return Err("deflate length 符號錯誤".into());
                            }
                            let length = LENGTH_BASE[idx] + br.bits(LENGTH_EXTRA[idx])?;
                            let dsym = dist.decode(&mut br)? as usize;
                            if dsym >= 30 {
                                return Err("deflate distance 符號錯誤".into());
                            }
                            let distance = (DIST_BASE[dsym] + br.bits(DIST_EXTRA[dsym])?) as usize;
                            if distance > out.len() {
                                return Err("deflate distance 超出已輸出".into());
                            }
                            let start = out.len() - distance;
                            for j in 0..length as usize {
                                let b = out[start + j];
                                out.push(b);
                            }
                        }
                        _ => return Err("deflate literal 符號錯誤".into()),
                    }
                    if out.len() > 256 * 1024 * 1024 {
                        return Err("解壓後過大（>256MB）已中止".into());
                    }
                }
            }
            _ => return Err("deflate btype 不合法".into()),
        }
        if bfinal == 1 {
            break;
        }
    }
    Ok(out)
}


#[derive(Clone, Debug)]
pub struct ZipEntry {
    pub(crate) name: String,
    pub(crate) method: u16,
    pub(crate) compressed_size: usize,
    pub(crate) size: usize,
    pub(crate) local_offset: usize,
}

pub fn zip_list(data: &[u8]) -> Result<Vec<ZipEntry>, String> {
    // 找 End of Central Directory
    if data.len() < 22 {
        return Err("不是合法 ZIP".into());
    }
    let mut eocd = None;
    let start = data.len().saturating_sub(22 + 65536);
    for i in (start..=data.len() - 22).rev() {
        if &data[i..i + 4] == b"PK\x05\x06" {
            eocd = Some(i);
            break;
        }
    }
    let eocd = eocd.ok_or("找不到 ZIP central directory（檔案可能損壞或是 ZIP64）")?;
    let count = u16::from_le_bytes([data[eocd + 10], data[eocd + 11]]) as usize;
    let cd_offset = u32::from_le_bytes([data[eocd + 16], data[eocd + 17], data[eocd + 18], data[eocd + 19]]) as usize;
    let mut entries = Vec::new();
    let mut pos = cd_offset;
    for _ in 0..count {
        if pos + 46 > data.len() || &data[pos..pos + 4] != b"PK\x01\x02" {
            return Err("ZIP central directory 損壞".into());
        }
        let method = u16::from_le_bytes([data[pos + 10], data[pos + 11]]);
        let compressed_size = u32::from_le_bytes([data[pos + 20], data[pos + 21], data[pos + 22], data[pos + 23]]) as usize;
        let size = u32::from_le_bytes([data[pos + 24], data[pos + 25], data[pos + 26], data[pos + 27]]) as usize;
        let name_len = u16::from_le_bytes([data[pos + 28], data[pos + 29]]) as usize;
        let extra_len = u16::from_le_bytes([data[pos + 30], data[pos + 31]]) as usize;
        let comment_len = u16::from_le_bytes([data[pos + 32], data[pos + 33]]) as usize;
        let local_offset = u32::from_le_bytes([data[pos + 42], data[pos + 43], data[pos + 44], data[pos + 45]]) as usize;
        let name_start = pos + 46;
        let name = String::from_utf8_lossy(&data[name_start..(name_start + name_len).min(data.len())]).to_string();
        entries.push(ZipEntry { name, method, compressed_size, size, local_offset });
        pos = name_start + name_len + extra_len + comment_len;
    }
    Ok(entries)
}

pub fn zip_read_entry(data: &[u8], entry: &ZipEntry) -> Result<Vec<u8>, String> {
    let pos = entry.local_offset;
    if pos + 30 > data.len() || &data[pos..pos + 4] != b"PK\x03\x04" {
        return Err(format!("ZIP 條目 {} local header 損壞", entry.name));
    }
    let name_len = u16::from_le_bytes([data[pos + 26], data[pos + 27]]) as usize;
    let extra_len = u16::from_le_bytes([data[pos + 28], data[pos + 29]]) as usize;
    let start = pos + 30 + name_len + extra_len;
    let end = (start + entry.compressed_size).min(data.len());
    let compressed = &data[start..end];
    match entry.method {
        0 => Ok(compressed.to_vec()),
        8 => inflate(compressed),
        other => Err(format!("ZIP 條目 {} 壓縮方法 {} 不支援（只支援 stored/deflate）", entry.name, other)),
    }
}

/// 安全解包：拒絕 zip-slip（../、絕對路徑），上限條目數/總大小
pub fn zip_extract(data: &[u8], dest_dir: &Path) -> Result<Vec<String>, String> {
    let entries = zip_list(data)?;
    if entries.len() > 2000 {
        return Err("ZIP 條目過多（>2000）拒絕解包".into());
    }
    let total: usize = entries.iter().map(|e| e.size).sum();
    if total > 512 * 1024 * 1024 {
        return Err("ZIP 解壓後過大（>512MB）拒絕解包".into());
    }
    let mut written = Vec::new();
    for entry in &entries {
        let name = entry.name.replace('\\', "/");
        if name.contains("..") || name.starts_with('/') || name.contains(':') {
            return Err(format!("ZIP 條目路徑不安全已拒絕整包：{}", entry.name));
        }
        if name.ends_with('/') {
            continue;
        }
        let content = zip_read_entry(data, entry)?;
        let dest = dest_dir.join(&name);
        if let Some(parent) = dest.parent() {
            effects::ensure_dir_all(parent).map_err(|e| e.to_string())?;
        }
        effects::write_bytes(&dest, &content).map_err(|e| e.to_string())?;
        written.push(name);
    }
    Ok(written)
}
