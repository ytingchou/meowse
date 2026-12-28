// Phase3 拆分：自 src/v10.rs 機械搬移，行為不變。
#[allow(unused_imports)]
use super::*;


// ============================================================
// 共用：zip（stored/deflate）寫入與中央目錄解析（自檢用）
// ============================================================

/// zip 寫入：[(檔名, bytes)] -> zip bytes（deflate 壓縮，UTF-8 檔名旗標）。
/// 不支援 zip64（文件產出遠小於 4GB，超限誠實報錯）。
pub(super) fn zip_write(entries: &[(String, Vec<u8>)]) -> Result<Vec<u8>, String> {
    let mut out: Vec<u8> = Vec::new();
    let mut central: Vec<u8> = Vec::new();
    for (name, data) in entries {
        if data.len() > u32::MAX as usize {
            return Err("檔案過大，不支援 zip64".into());
        }
        let name_b = name.as_bytes();
        let crc = util::crc32(data);
        let comp = util::deflate_fixed(data);
        // 壓不動就 stored（method 0），避免膨脹
        let (method, payload): (u16, &[u8]) = if comp.len() < data.len() {
            (8, &comp)
        } else {
            (0, data)
        };
        let offset = out.len() as u32;
        let mut lh = Vec::with_capacity(30);
        lh.extend_from_slice(&0x0403_4b50u32.to_le_bytes()); // local file header
        lh.extend_from_slice(&20u16.to_le_bytes()); // version needed
        lh.extend_from_slice(&0x0800u16.to_le_bytes()); // flags: UTF-8
        lh.extend_from_slice(&method.to_le_bytes());
        lh.extend_from_slice(&0u16.to_le_bytes()); // mod time
        lh.extend_from_slice(&0x21u16.to_le_bytes()); // mod date 1980-01-01
        lh.extend_from_slice(&crc.to_le_bytes());
        lh.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        lh.extend_from_slice(&(data.len() as u32).to_le_bytes());
        lh.extend_from_slice(&(name_b.len() as u16).to_le_bytes());
        lh.extend_from_slice(&0u16.to_le_bytes()); // extra len
        out.extend_from_slice(&lh);
        out.extend_from_slice(name_b);
        out.extend_from_slice(payload);

        let mut ch = Vec::with_capacity(46);
        ch.extend_from_slice(&0x0201_4b50u32.to_le_bytes()); // central directory
        ch.extend_from_slice(&20u16.to_le_bytes()); // version made by
        ch.extend_from_slice(&20u16.to_le_bytes()); // version needed
        ch.extend_from_slice(&0x0800u16.to_le_bytes());
        ch.extend_from_slice(&method.to_le_bytes());
        ch.extend_from_slice(&0u16.to_le_bytes());
        ch.extend_from_slice(&0x21u16.to_le_bytes());
        ch.extend_from_slice(&crc.to_le_bytes());
        ch.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        ch.extend_from_slice(&(data.len() as u32).to_le_bytes());
        ch.extend_from_slice(&(name_b.len() as u16).to_le_bytes());
        ch.extend_from_slice(&0u16.to_le_bytes()); // extra
        ch.extend_from_slice(&0u16.to_le_bytes()); // comment
        ch.extend_from_slice(&0u16.to_le_bytes()); // disk
        ch.extend_from_slice(&0u16.to_le_bytes()); // internal attrs
        ch.extend_from_slice(&0u32.to_le_bytes()); // external attrs
        ch.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(&ch);
        central.extend_from_slice(name_b);
    }
    let cd_offset = out.len() as u32;
    let cd_size = central.len() as u32;
    out.extend_from_slice(&central);
    let mut end = Vec::with_capacity(22);
    end.extend_from_slice(&0x0605_4b50u32.to_le_bytes()); // end of central dir
    end.extend_from_slice(&0u16.to_le_bytes());
    end.extend_from_slice(&0u16.to_le_bytes());
    end.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    end.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    end.extend_from_slice(&cd_size.to_le_bytes());
    end.extend_from_slice(&cd_offset.to_le_bytes());
    end.extend_from_slice(&0u16.to_le_bytes()); // comment len
    out.extend_from_slice(&end);
    Ok(out)
}


/// zip 中央目錄解析（自檢）：回 [(檔名, 未壓縮大小, crc32)]。
/// 只驗結構（EOCD 找得到、筆數吻合、每筆 signature 正確），不解壓。
pub fn zip_list(data: &[u8]) -> Result<Vec<(String, u32, u32)>, String> {
    if data.len() < 22 {
        return Err("zip 太小".into());
    }
    // 從尾端找 EOCD（comment 最長 64K）
    let start = data.len().saturating_sub(22 + 65535);
    let mut eocd = None;
    for i in (start..=data.len() - 22).rev() {
        if data[i..i + 4] == 0x0605_4b50u32.to_le_bytes() {
            eocd = Some(i);
            break;
        }
    }
    let eocd = eocd.ok_or("zip 找不到 EOCD（格式損壞）")?;
    let rd16 = |o: usize| u16::from_le_bytes([data[o], data[o + 1]]) as usize;
    let rd32 = |o: usize| {
        u32::from_le_bytes([data[o], data[o + 1], data[o + 2], data[o + 3]])
    };
    let count = rd16(eocd + 10);
    let cd_size = rd32(eocd + 12) as usize;
    let cd_offset = rd32(eocd + 16) as usize;
    if cd_offset + cd_size > eocd {
        return Err("zip 中央目錄範圍超出檔案".into());
    }
    let mut out = Vec::new();
    let mut pos = cd_offset;
    for _ in 0..count {
        if pos + 46 > data.len() || data[pos..pos + 4] != 0x0201_4b50u32.to_le_bytes() {
            return Err("zip 中央目錄 signature 錯誤".into());
        }
        let crc = rd32(pos + 16);
        let usize_ = rd32(pos + 24);
        let nlen = rd16(pos + 28);
        let elen = rd16(pos + 30);
        let clen = rd16(pos + 32);
        let name = String::from_utf8_lossy(&data[pos + 46..pos + 46 + nlen]).to_string();
        out.push((name, usize_, crc));
        pos += 46 + nlen + elen + clen;
    }
    Ok(out)
}


pub(super) fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}


// ============================================================
// 文件產出：輸入模型（agent 工具 meowse_document_create 的 arguments）
// ============================================================

/// 解析文件輸入：{format, title, sections:[{heading, paragraphs:[], bullets:[]}],
/// tables:[{title, headers:[], rows:[[]]}], slides:[{title, bullets:[], notes}]}
/// 各格式取用需要的部分；缺內容誠實報錯不產空檔。
pub struct DocInput {
    pub(crate) format: String,
    pub(crate) title: String,
    pub(crate) sections: Vec<(String, Vec<String>, Vec<String>)>, // heading, paragraphs, bullets
    pub(crate) tables: Vec<(String, Vec<String>, Vec<Vec<String>>)>, // title, headers, rows
    pub(crate) slides: Vec<(String, Vec<String>, String)>,        // title, bullets, notes
}


pub(super) fn str_list(v: &Value) -> Vec<String> {
    v.as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| match x {
                    Value::String(s) => Some(s.clone()),
                    Value::Number(n) => Some(n.to_string()),
                    Value::Bool(b) => Some(b.to_string()),
                    _ => None,
                })
                .collect()
        })
        .unwrap_or_default()
}


pub fn parse_doc_input(args: &Value) -> Result<DocInput, String> {
    let format = args["format"].as_str().unwrap_or("").trim().to_lowercase();
    if !["pdf", "xlsx", "csv", "pptx", "docx", "html"].contains(&format.as_str()) {
        return Err(format!(
            "format 只能是 pdf / xlsx / csv / pptx / docx / html（收到「{}」）",
            format
        ));
    }
    let title = args["title"].as_str().unwrap_or("").trim().to_string();
    if title.is_empty() {
        return Err("meowse_document_create 需要 title".into());
    }
    let mut sections = Vec::new();
    if let Some(arr) = args["sections"].as_array() {
        for s in arr {
            let heading = s["heading"].as_str().unwrap_or("").trim().to_string();
            let mut paras = str_list(&s["paragraphs"]);
            if let Some(t) = s["text"].as_str() {
                if !t.trim().is_empty() {
                    paras.push(t.trim().to_string());
                }
            }
            sections.push((heading, paras, str_list(&s["bullets"])));
        }
    }
    // 簡寫：body 純文字 -> 一段
    if sections.is_empty() {
        if let Some(body) = args["body"].as_str() {
            if !body.trim().is_empty() {
                sections.push((
                    String::new(),
                    body.split("\n\n").map(|p| p.trim().to_string())
                        .filter(|p| !p.is_empty()).collect(),
                    Vec::new(),
                ));
            }
        }
    }
    let mut tables = Vec::new();
    if let Some(arr) = args["tables"].as_array() {
        for t in arr {
            let headers = str_list(&t["headers"]);
            let rows: Vec<Vec<String>> = t["rows"].as_array()
                .map(|rs| rs.iter().map(|r| str_list(r)).collect())
                .unwrap_or_default();
            tables.push((t["title"].as_str().unwrap_or("").trim().to_string(), headers, rows));
        }
    }
    let mut slides = Vec::new();
    if let Some(arr) = args["slides"].as_array() {
        for s in arr {
            slides.push((
                s["title"].as_str().unwrap_or("").trim().to_string(),
                str_list(&s["bullets"]),
                s["notes"].as_str().unwrap_or("").trim().to_string(),
            ));
        }
    }
    // 各格式最低內容門檻（不產空檔假裝成功）
    match format.as_str() {
        "pdf" | "docx" | "html" => {
            if sections.is_empty() && tables.is_empty() && slides.is_empty() {
                return Err(format!(
                    "{} 需要 sections（或 body）/ tables / slides 至少一項內容",
                    format
                ));
            }
        }
        "xlsx" | "csv" => {
            if tables.is_empty() || tables.iter().all(|(_, h, r)| h.is_empty() && r.is_empty()) {
                return Err(format!("{} 需要 tables（headers/rows）", format));
            }
        }
        "pptx" => {
            if slides.is_empty() && sections.is_empty() {
                return Err("pptx 需要 slides（或 sections 轉投影片）".into());
            }
        }
        _ => unreachable!(),
    }
    Ok(DocInput { format, title, sections, tables, slides })
}


/// 產出 bytes + 自檢報告。回 (bytes, ext, mime, check json)。
pub fn render_document(doc: &DocInput) -> Result<(Vec<u8>, &'static str, &'static str, Value), String> {
    match doc.format.as_str() {
        "pdf" => {
            let (bytes, pages) = render_pdf(doc);
            let check = verify_pdf(&bytes, pages)?;
            Ok((bytes, "pdf", "application/pdf", check))
        }
        "xlsx" => {
            let bytes = render_xlsx(doc)?;
            let check = verify_ooxml(&bytes, &["xl/workbook.xml", "xl/worksheets/sheet1.xml"])?;
            Ok((bytes, "xlsx",
                "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet", check))
        }
        "pptx" => {
            let bytes = render_pptx(doc)?;
            let check = verify_ooxml(&bytes, &["ppt/presentation.xml", "ppt/slides/slide1.xml"])?;
            Ok((bytes, "pptx",
                "application/vnd.openxmlformats-officedocument.presentationml.presentation", check))
        }
        "docx" => {
            let bytes = render_docx(doc)?;
            let check = verify_ooxml(&bytes, &["word/document.xml"])?;
            Ok((bytes, "docx",
                "application/vnd.openxmlformats-officedocument.wordprocessingml.document", check))
        }
        "csv" => {
            let text = render_csv(doc);
            let rows = text.lines().count();
            if rows == 0 {
                return Err("CSV 產出為空".into());
            }
            let bytes = text.into_bytes();
            let check = json!({"kind":"csv","rows":rows,"size":bytes.len(),
                "note":"UTF-8 BOM（Excel 直開不亂碼）"});
            Ok((bytes, "csv", "text/csv", check))
        }
        "html" => {
            let text = render_html_slides(doc);
            if !text.contains("<section") {
                return Err("HTML 簡報產出無投影片".into());
            }
            let slides = text.matches("<section").count();
            let bytes = text.into_bytes();
            let check = json!({"kind":"html-slides","slides":slides,"size":bytes.len(),
                "note":"單檔 HTML，方向鍵/點擊翻頁，列印自動分頁"});
            Ok((bytes, "html", "text/html", check))
        }
        other => Err(format!("未知格式 {}", other)),
    }
}


fn verify_ooxml(bytes: &[u8], required: &[&str]) -> Result<Value, String> {
    let list = zip_list(bytes)?;
    for req in required {
        if !list.iter().any(|(n, _, _)| n == req) {
            return Err(format!("OOXML 自檢失敗：缺 {}", req));
        }
    }
    Ok(json!({"kind":"ooxml-zip","entries":list.len(),"size":bytes.len(),
        "files":list.iter().map(|(n,s,_)| json!({"name":n,"size":s})).collect::<Vec<_>>()}))
}


// ---------- CSV ----------
fn csv_cell(s: &str) -> String {
    if s.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

fn render_csv(doc: &DocInput) -> String {
    let mut out = String::from("\u{feff}"); // BOM
    for (i, (title, headers, rows)) in doc.tables.iter().enumerate() {
        if i > 0 {
            out.push_str("\r\n");
        }
        if !title.is_empty() && doc.tables.len() > 1 {
            out.push_str(&csv_cell(title));
            out.push_str("\r\n");
        }
        if !headers.is_empty() {
            out.push_str(&headers.iter().map(|h| csv_cell(h)).collect::<Vec<_>>().join(","));
            out.push_str("\r\n");
        }
        for r in rows {
            out.push_str(&r.iter().map(|c| csv_cell(c)).collect::<Vec<_>>().join(","));
            out.push_str("\r\n");
        }
    }
    out
}


// ---------- HTML 簡報 ----------
fn render_html_slides(doc: &DocInput) -> String {
    let slides: Vec<(String, Vec<String>, String)> = if !doc.slides.is_empty() {
        doc.slides.clone()
    } else {
        let mut v = vec![(doc.title.clone(), Vec::new(), String::new())];
        for (h, paras, bullets) in &doc.sections {
            let mut b = bullets.clone();
            b.extend(paras.iter().cloned());
            v.push((if h.is_empty() { doc.title.clone() } else { h.clone() }, b, String::new()));
        }
        v
    };
    let mut body = String::new();
    for (i, (t, bullets, notes)) in slides.iter().enumerate() {
        body.push_str(&format!(
            "<section class=\"slide{}\" data-i=\"{}\"><h{}>{}</h{}>",
            if i == 0 { " active" } else { "" },
            i,
            if i == 0 { 1 } else { 2 },
            xml_escape(t),
            if i == 0 { 1 } else { 2 }
        ));
        if !bullets.is_empty() {
            body.push_str("<ul>");
            for b in bullets {
                body.push_str(&format!("<li>{}</li>", xml_escape(b)));
            }
            body.push_str("</ul>");
        }
        if !notes.is_empty() {
            body.push_str(&format!("<aside class=\"notes\">{}</aside>", xml_escape(notes)));
        }
        body.push_str("</section>\n");
    }
    format!(
        "<!DOCTYPE html>\n<html lang=\"zh-Hant\"><head><meta charset=\"utf-8\">\
<meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\
<title>{}</title><style>\
body{{margin:0;font-family:-apple-system,'Segoe UI','Noto Sans TC','Microsoft JhengHei',sans-serif;background:#111;color:#f5f5f2}}\
.slide{{display:none;min-height:100dvh;padding:8vh 10vw;box-sizing:border-box}}\
.slide.active{{display:block}}\
h1{{font-size:44px}}h2{{font-size:34px}}li{{font-size:22px;margin:14px 0;line-height:1.5}}\
.notes{{margin-top:32px;color:#999;font-size:15px;border-top:1px solid #333;padding-top:12px}}\
#bar{{position:fixed;bottom:14px;right:18px;color:#888;font-size:14px}}\
@media print{{.slide{{display:block;page-break-after:always;min-height:auto}}#bar{{display:none}}body{{background:#fff;color:#111}}}}\
</style></head><body>{}<div id=\"bar\"></div><script>\
const S=[...document.querySelectorAll('.slide')];let i=0;\
function show(n){{i=Math.max(0,Math.min(S.length-1,n));S.forEach((s,k)=>s.classList.toggle('active',k===i));\
document.getElementById('bar').textContent=(i+1)+' / '+S.length}}\
addEventListener('keydown',e=>{{if(['ArrowRight',' ','PageDown'].includes(e.key))show(i+1);\
if(['ArrowLeft','PageUp'].includes(e.key))show(i-1)}});\
addEventListener('click',()=>show(i+1));show(0);</script></body></html>\n",
        xml_escape(&doc.title),
        body
    )
}


// ---------- PDF（手寫物件/xref；CJK 用內建 CIDFont 不嵌字型） ----------

/// 一行排版單位：(字級, 是否粗體視覺（用較大字級+間距代替，真粗體需嵌字型）, 文字, 左縮排 pt, 行前距 pt)
struct PdfLine {
    size: f64,
    text: String,
    indent: f64,
    space_before: f64,
}


/// 字元寬度估計（pt）：CJK 全形 = 字級，ASCII 約 0.52*字級。
fn text_width(s: &str, size: f64) -> f64 {
    s.chars()
        .map(|c| {
            if (c as u32) >= 0x1100 {
                size
            } else if c == ' ' {
                size * 0.3
            } else {
                size * 0.52
            }
        })
        .sum()
}


/// 依可用寬度斷行（CJK 逐字可斷、ASCII 盡量在空白斷）。
fn wrap_line(s: &str, size: f64, avail: f64) -> Vec<String> {
    if s.is_empty() {
        return vec![String::new()];
    }
    let mut lines = Vec::new();
    let mut cur = String::new();
    let mut cur_w = 0.0;
    for c in s.chars() {
        let w = text_width(&c.to_string(), size);
        if cur_w + w > avail && !cur.is_empty() {
            // ASCII 詞中間斷行時回退到上一個空白（若不太遠）
            if (c as u32) < 0x1100 && c != ' ' {
                if let Some(pos) = cur.rfind(' ') {
                    if cur.len() - pos < 24 {
                        let tail = cur[pos + 1..].to_string();
                        lines.push(cur[..pos].to_string());
                        cur = tail;
                        cur_w = text_width(&cur, size);
                    } else {
                        lines.push(std::mem::take(&mut cur));
                        cur_w = 0.0;
                    }
                } else {
                    lines.push(std::mem::take(&mut cur));
                    cur_w = 0.0;
                }
            } else {
                lines.push(std::mem::take(&mut cur));
                cur_w = 0.0;
            }
        }
        if !(cur.is_empty() && c == ' ') {
            cur.push(c);
            cur_w += w;
        }
    }
    if !cur.is_empty() || lines.is_empty() {
        lines.push(cur);
    }
    lines
}


fn doc_to_pdf_lines(doc: &DocInput) -> Vec<PdfLine> {
    let mut lines: Vec<PdfLine> = Vec::new();
    let push = |size: f64, text: &str, indent: f64, space_before: f64, lines: &mut Vec<PdfLine>| {
        let avail = 595.28 - 96.0 - indent; // A4 寬 - 左右邊界 48*2
        for (i, part) in wrap_line(text, size, avail).into_iter().enumerate() {
            lines.push(PdfLine {
                size,
                text: part,
                indent,
                space_before: if i == 0 { space_before } else { 0.0 },
            });
        }
    };
    push(22.0, &doc.title, 0.0, 0.0, &mut lines);
    for (heading, paras, bullets) in &doc.sections {
        if !heading.is_empty() {
            push(15.0, heading, 0.0, 16.0, &mut lines);
        }
        for p in paras {
            push(11.5, p, 0.0, 6.0, &mut lines);
        }
        for b in bullets {
            push(11.5, &format!("• {}", b), 14.0, 2.0, &mut lines);
        }
    }
    for (title, headers, rows) in &doc.tables {
        if !title.is_empty() {
            push(15.0, title, 0.0, 16.0, &mut lines);
        }
        if !headers.is_empty() {
            push(11.0, &headers.join("　|　"), 0.0, 8.0, &mut lines);
        }
        for r in rows {
            push(11.0, &r.join("　|　"), 0.0, 2.0, &mut lines);
        }
    }
    for (t, bullets, notes) in &doc.slides {
        if !t.is_empty() {
            push(15.0, t, 0.0, 16.0, &mut lines);
        }
        for b in bullets {
            push(11.5, &format!("• {}", b), 14.0, 2.0, &mut lines);
        }
        if !notes.is_empty() {
            push(10.0, &format!("備註：{}", notes), 0.0, 4.0, &mut lines);
        }
    }
    lines
}


fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for &x in data {
        a = (a + x as u32) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

fn zlib_wrap(data: &[u8]) -> Vec<u8> {
    let mut out = vec![0x78u8, 0x01];
    out.extend_from_slice(&util::deflate_fixed(data));
    out.extend_from_slice(&adler32(data).to_be_bytes());
    out
}


/// UTF-16BE hex（UniGB-UCS2-H CID 編碼：CID = Unicode code point，BMP 內；
/// 超出 BMP 的字元以 � 代替並在自檢 note 誠實標示——見 verify_pdf）。
fn utf16be_hex(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 4);
    for c in s.chars() {
        let cp = if (c as u32) > 0xFFFF { 0xFFFD } else { c as u32 };
        out.push_str(&format!("{:04X}", cp));
    }
    out
}


/// 產 PDF：A4、邊界 48pt、自動分頁、頁尾頁碼、FlateDecode 內容流。
/// 字型：Type0/CIDFontType0 STSong-Light + UniGB-UCS2-H（Adobe 內建 CJK，
/// 主流閱讀器/瀏覽器內建支援，不嵌字型檔；繁中字形以宋體呈現）。
/// 回 (bytes, 頁數)。
fn render_pdf(doc: &DocInput) -> (Vec<u8>, usize) {
    let lines = doc_to_pdf_lines(doc);
    // 分頁：可用高 841.89-96=745.89，行高 = size*1.45
    let page_h = 841.89f64;
    let top = page_h - 48.0;
    let bottom = 56.0f64; // 含頁尾空間
    let mut pages: Vec<Vec<(f64, f64, f64, String)>> = Vec::new(); // (x,y,size,text)
    let mut cur: Vec<(f64, f64, f64, String)> = Vec::new();
    let mut y = top;
    for line in &lines {
        let lh = line.size * 1.45;
        if y - line.space_before - lh < bottom && !cur.is_empty() {
            pages.push(std::mem::take(&mut cur));
            y = top;
        }
        y -= line.space_before + lh;
        cur.push((48.0 + line.indent, y, line.size, line.text.clone()));
    }
    if !cur.is_empty() || pages.is_empty() {
        pages.push(cur);
    }
    let n_pages = pages.len();

    // 物件編號：1=Catalog 2=Pages 3=Font(Type0) 4=CIDFont 5=FontDescriptor
    // 每頁 i：Page=6+2i, Content=7+2i
    let mut objects: Vec<Vec<u8>> = Vec::new();
    let page_ids: Vec<String> = (0..n_pages).map(|i| format!("{} 0 R", 6 + 2 * i)).collect();
    objects.push(b"<< /Type /Catalog /Pages 2 0 R >>".to_vec());
    objects.push(format!(
        "<< /Type /Pages /Kids [{}] /Count {} >>",
        page_ids.join(" "),
        n_pages
    ).into_bytes());
    objects.push(
        b"<< /Type /Font /Subtype /Type0 /BaseFont /STSong-Light \
          /Encoding /UniGB-UCS2-H /DescendantFonts [4 0 R] >>"
            .to_vec(),
    );
    objects.push(
        b"<< /Type /Font /Subtype /CIDFontType0 /BaseFont /STSong-Light \
          /CIDSystemInfo << /Registry (Adobe) /Ordering (GB1) /Supplement 2 >> \
          /FontDescriptor 5 0 R /DW 1000 >>"
            .to_vec(),
    );
    objects.push(
        b"<< /Type /FontDescriptor /FontName /STSong-Light /Flags 6 \
          /FontBBox [0 -200 1000 900] /Ascent 800 /Descent -200 /CapHeight 700 /StemV 80 >>"
            .to_vec(),
    );
    for (i, page) in pages.iter().enumerate() {
        objects.push(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595.28 841.89] \
             /Resources << /Font << /F1 3 0 R >> >> /Contents {} 0 R >>",
            7 + 2 * i
        ).into_bytes());
        let mut content = String::new();
        for (x, y, size, text) in page {
            if text.is_empty() {
                continue;
            }
            content.push_str(&format!(
                "BT /F1 {:.1} Tf {:.1} {:.1} Td <{}> Tj ET\n",
                size, x, y, utf16be_hex(text)
            ));
        }
        // 頁尾
        let footer = format!("{} / {}", i + 1, n_pages);
        content.push_str(&format!(
            "BT /F1 9 Tf 280 32 Td <{}> Tj ET\n",
            utf16be_hex(&footer)
        ));
        let comp = zlib_wrap(content.as_bytes());
        let mut obj = format!(
            "<< /Length {} /Filter /FlateDecode >>\nstream\n",
            comp.len()
        ).into_bytes();
        obj.extend_from_slice(&comp);
        obj.extend_from_slice(b"\nendstream");
        objects.push(obj);
    }

    let mut out: Vec<u8> = b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n".to_vec();
    let mut offsets: Vec<usize> = Vec::new();
    for (i, obj) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
        out.extend_from_slice(obj);
        out.extend_from_slice(b"\nendobj\n");
    }
    let xref_at = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n", objects.len() + 1).as_bytes());
    out.extend_from_slice(b"0000000000 65535 f \n");
    for off in &offsets {
        out.extend_from_slice(format!("{:010} 00000 n \n", off).as_bytes());
    }
    out.extend_from_slice(format!(
        "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{}\n%%EOF\n",
        objects.len() + 1,
        xref_at
    ).as_bytes());
    (out, n_pages)
}


/// PDF 自檢：檔頭、EOF、startxref 指向 xref、/Count 頁數吻合。
fn verify_pdf(bytes: &[u8], expect_pages: usize) -> Result<Value, String> {
    if !bytes.starts_with(b"%PDF-") {
        return Err("PDF 自檢失敗：檔頭錯誤".into());
    }
    let tail = String::from_utf8_lossy(&bytes[bytes.len().saturating_sub(200)..]).to_string();
    if !tail.contains("%%EOF") {
        return Err("PDF 自檢失敗：缺 %%EOF".into());
    }
    let text = String::from_utf8_lossy(bytes).to_string();
    let count_ok = text.contains(&format!("/Count {}", expect_pages));
    if !count_ok {
        return Err("PDF 自檢失敗：頁數 /Count 不吻合".into());
    }
    // startxref 偏移真的指向 xref
    let sx = text.rfind("startxref").ok_or("PDF 自檢失敗：缺 startxref")?;
    let num: String = text[sx + 9..].chars()
        .skip_while(|c| c.is_whitespace())
        .take_while(|c| c.is_ascii_digit()).collect();
    let off: usize = num.parse().map_err(|_| "PDF 自檢失敗：startxref 非數字")?;
    if bytes.get(off..off + 4) != Some(b"xref") {
        return Err("PDF 自檢失敗：startxref 未指向 xref".into());
    }
    Ok(json!({"kind":"pdf","pages":expect_pages,"size":bytes.len(),
        "note":"A4 手寫 PDF；CJK 用內建 STSong-Light CIDFont（不嵌字型），BMP 外字元以 � 代替"}))
}
