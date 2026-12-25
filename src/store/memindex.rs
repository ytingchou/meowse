// v0.24.1 自 index.rs 拆出：記憶 TF-IDF 索引 + 分詞（行為不變，
// path interning 與借用分詞見各函式註解）。
#[allow(unused_imports)]
use super::*;


#[derive(Default)]
pub(super) struct MemDoc {
    /// v0.24.1 path interning：每行文件不再複製路徑字串
    pub(super) path_idx: u32,
    pub(super) line: usize,
    pub(super) text: String,
    pub(super) alive: bool,
    pub(super) has_cased: bool,
}


#[derive(Default)]
pub(crate) struct MemIndex {
    pub(super) docs: Vec<MemDoc>,
    pub(super) postings: HashMap<String, Vec<(u32, u32)>>, // token -> [(doc, tf)]
    pub(super) paths: Vec<String>,
    path_map: HashMap<String, u32>,
    file_docs: HashMap<String, Vec<u32>>,
    file_sigs: HashMap<String, (i64, u64)>, // path -> (mtime_ms, size)
    pub(super) dead: usize,
}


impl MemIndex {
    fn intern_path(&mut self, path: &str) -> u32 {
        if let Some(&i) = self.path_map.get(path) {
            return i;
        }
        let i = self.paths.len() as u32;
        self.paths.push(path.to_string());
        self.path_map.insert(path.to_string(), i);
        i
    }

    pub(super) fn doc_path(&self, doc: &MemDoc) -> &str {
        self.paths.get(doc.path_idx as usize).map(|s| s.as_str()).unwrap_or("")
    }

    /// 一行文件進索引：借用分詞（CJK bigram 是原文切片、英數詞
    /// 已小寫時借用），tf 以排序 run-length 計，不再每 token 配置
    /// String + HashMap。postings key 只在首次出現時配置。
    fn add_line(&mut self, path_idx: u32, line: usize, text: &str) {
        let doc_id = self.docs.len() as u32;
        let mut toks = tokenize_tf_borrowed(text);
        toks.sort();
        let mut i = 0;
        while i < toks.len() {
            let mut j = i + 1;
            while j < toks.len() && toks[j] == toks[i] {
                j += 1;
            }
            let tf = (j - i) as u32;
            match self.postings.get_mut(toks[i].as_ref()) {
                Some(list) => list.push((doc_id, tf)),
                None => {
                    self.postings.insert(toks[i].clone().into_owned(), vec![(doc_id, tf)]);
                }
            }
            i = j;
        }
        self.docs.push(MemDoc {
            path_idx,
            line,
            text: text.trim().to_string(),
            alive: true,
            has_cased: has_cased_nonascii(text),
        });
    }

    fn tombstone_file(&mut self, path: &str) {
        if let Some(old) = self.file_docs.remove(path) {
            for id in old {
                if self.docs[id as usize].alive {
                    self.docs[id as usize].alive = false;
                    // v0.21.2 soak：tombstone 立即釋放內文，增刪/改訊息不累積
                    self.docs[id as usize].text.clear();
                    self.docs[id as usize].text.shrink_to_fit();
                    self.dead += 1;
                }
            }
        }
        self.file_sigs.remove(path);
    }

    pub(super) fn sync(&mut self, store: &Store) { self.sync_home(&store.home) }

    /// v0.20.1：只靠 home 路徑同步（預熱不需握 store 鎖）＋500ms 節流
    pub(crate) fn sync_home(&mut self, home: &Path) {
        // v0.20.1 節流靠下方 per-file (mtime,size) 簽章跳過未變檔案；
        // 不用時間節流，forget/save 後立刻搜尋必須反映最新內容。
        let mut seen: HashSet<String> = HashSet::new();
        for f in memory_files_in(home) {
            let rel = f["path"].as_str().unwrap_or("").to_string();
            if rel.ends_with("INDEX.md") {
                continue;
            }
            seen.insert(rel.clone());
            let meta = effects::metadata(home.join(&rel)).ok();
            let sig = (
                meta.as_ref()
                    .and_then(|m| m.modified().ok())
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_millis() as i64)
                    .unwrap_or(0),
                meta.map(|m| m.len()).unwrap_or(0),
            );
            if self.file_sigs.get(&rel) == Some(&sig) {
                continue;
            }
            self.tombstone_file(&rel);
            self.file_sigs.insert(rel.clone(), sig);
            if let Ok(content) = effects::read_string(home.join(&rel)) {
                let path_idx = self.intern_path(&rel);
                for (i, line) in content.lines().enumerate() {
                    if line.trim().is_empty() {
                        continue;
                    }
                    let doc_id = self.docs.len() as u32;
                    self.add_line(path_idx, i + 1, line);
                    self.file_docs.entry(rel.clone()).or_default().push(doc_id);
                }
            }
        }
        let removed: Vec<String> = self
            .file_sigs
            .keys()
            .filter(|p| !seen.contains(*p))
            .cloned()
            .collect();
        for p in removed {
            self.tombstone_file(&p);
        }
        let alive = self.docs.len() - self.dead;
        if self.dead > alive && self.dead > 128 {
            // 重建：只保留 alive 文件與其 postings（重新分詞）
            let old = std::mem::take(&mut self.docs);
            self.postings.clear();
            self.file_docs.clear();
            self.dead = 0;
            for doc in old {
                if !doc.alive {
                    continue;
                }
                let doc_id = self.docs.len() as u32;
                let path = self.paths[doc.path_idx as usize].clone();
                // add_line 以 trim 後文字建 doc；重建時 text 已 trim，
                // 分詞結果與原文件相同（tf 不受首尾空白影響）。
                self.add_line(doc.path_idx, doc.line, &doc.text);
                self.file_docs.entry(path).or_default().push(doc_id);
            }
        }
    }
}


/// 分詞：中文（CJK）連續段切 bigram（單字段保留單字），英數連續段整詞小寫
pub fn tokenize(text: &str) -> Vec<String> {
    fn is_cjk(c: char) -> bool {
        ('\u{3400}'..='\u{9fff}').contains(&c) || ('\u{f900}'..='\u{faff}').contains(&c)
    }
    let mut out: Vec<String> = Vec::new();
    let mut cjk: Vec<char> = Vec::new();
    let mut word = String::new();
    let flush_cjk = |cjk: &mut Vec<char>, out: &mut Vec<String>| {
        if cjk.len() == 1 { out.push(cjk[0].to_string()); }
        for w in cjk.windows(2) { out.push(w.iter().collect()); }
        cjk.clear();
    };
    let flush_word = |word: &mut String, out: &mut Vec<String>| {
        if !word.is_empty() { out.push(std::mem::take(word)); }
    };
    for c in text.chars() {
        if is_cjk(c) {
            flush_word(&mut word, &mut out);
            cjk.push(c);
        } else if c.is_alphanumeric() {
            flush_cjk(&mut cjk, &mut out);
            word.extend(c.to_lowercase());
        } else {
            flush_cjk(&mut cjk, &mut out);
            flush_word(&mut word, &mut out);
        }
    }
    flush_cjk(&mut cjk, &mut out);
    flush_word(&mut word, &mut out);
    out.sort();
    out.dedup();
    // 注意：文件端 tf 需要重複詞——tokenize 去重會低估 tf；改由 tokenize_tf 處理文件
    out
}

/// 文件端分詞（保留重複，供 tf 計數）。v0.24.1 起索引同步改用
/// tokenize_tf_borrowed；此版保留為 differential 對照 oracle。
#[allow(dead_code)]
pub fn tokenize_tf(text: &str) -> Vec<String> {
    fn is_cjk(c: char) -> bool {
        ('\u{3400}'..='\u{9fff}').contains(&c) || ('\u{f900}'..='\u{faff}').contains(&c)
    }
    let mut out: Vec<String> = Vec::new();
    let mut cjk: Vec<char> = Vec::new();
    let mut word = String::new();
    for c in text.chars() {
        if is_cjk(c) {
            if !word.is_empty() { out.push(std::mem::take(&mut word)); }
            cjk.push(c);
        } else if c.is_alphanumeric() {
            if cjk.len() == 1 { out.push(cjk[0].to_string()); }
            for w in cjk.windows(2) { out.push(w.iter().collect()); }
            cjk.clear();
            word.extend(c.to_lowercase());
        } else {
            if cjk.len() == 1 { out.push(cjk[0].to_string()); }
            for w in cjk.windows(2) { out.push(w.iter().collect()); }
            cjk.clear();
            if !word.is_empty() { out.push(std::mem::take(&mut word)); }
        }
    }
    if cjk.len() == 1 { out.push(cjk[0].to_string()); }
    for w in cjk.windows(2) { out.push(w.iter().collect()); }
    if !word.is_empty() { out.push(word); }
    out
}


/// 文件端借用分詞（v0.24.1）：與 tokenize_tf 逐 token 相同，
/// 但 CJK bigram/單字是原文切片、英數詞已小寫時借用，
/// 只有含大寫的英數詞配置小寫字串。索引同步不再每 token 配置。
pub(super) fn tokenize_tf_borrowed<'a>(text: &'a str) -> Vec<std::borrow::Cow<'a, str>> {
    fn is_cjk(c: char) -> bool {
        ('\u{3400}'..='\u{9fff}').contains(&c) || ('\u{f900}'..='\u{faff}').contains(&c)
    }
    let mut out: Vec<std::borrow::Cow<'a, str>> = Vec::new();
    let mut cjk: Vec<(usize, usize)> = Vec::new(); // (byte_start, byte_end)
    let mut word: Option<(usize, usize)> = None;
    let flush_cjk = |cjk: &mut Vec<(usize, usize)>,
                     out: &mut Vec<std::borrow::Cow<'a, str>>| {
        if cjk.len() == 1 {
            out.push(std::borrow::Cow::Borrowed(&text[cjk[0].0..cjk[0].1]));
        }
        for w in cjk.windows(2) {
            out.push(std::borrow::Cow::Borrowed(&text[w[0].0..w[1].1]));
        }
        cjk.clear();
    };
    let flush_word = |word: &mut Option<(usize, usize)>,
                      out: &mut Vec<std::borrow::Cow<'a, str>>| {
        if let Some((a, b)) = word.take() {
            let w = &text[a..b];
            if w.chars().any(|c| { let mut l = c.to_lowercase(); l.next() != Some(c) || l.next().is_some() }) {
                out.push(std::borrow::Cow::Owned(
                    w.chars().flat_map(|c| c.to_lowercase()).collect()));
            } else {
                out.push(std::borrow::Cow::Borrowed(w));
            }
        }
    };
    for (i, c) in text.char_indices() {
        let end = i + c.len_utf8();
        if is_cjk(c) {
            flush_word(&mut word, &mut out);
            cjk.push((i, end));
        } else if c.is_alphanumeric() {
            flush_cjk(&mut cjk, &mut out);
            match &mut word {
                Some((_, b)) => *b = end,
                None => word = Some((i, end)),
            }
        } else {
            flush_cjk(&mut cjk, &mut out);
            flush_word(&mut word, &mut out);
        }
    }
    flush_cjk(&mut cjk, &mut out);
    flush_word(&mut word, &mut out);
    out
}

/// 免打擾判斷：quiet_hours 形如 "22:00-08:00"（可跨夜）；空/格式錯視為不免打擾
pub fn in_quiet_hours(quiet: &str, now_ms: i64, offset_min: i64) -> bool {
    let parse = |t: &str| -> Option<i64> {
        let (h, m) = t.trim().split_once(':')?;
        Some(h.parse::<i64>().ok()? * 60 + m.parse::<i64>().ok()?)
    };
    let Some((a, b)) = quiet.split_once('-') else { return false };
    let (Some(start), Some(end)) = (parse(a), parse(b)) else { return false };
    if start == end { return false; }
    let civil = util::civil_from_ms(now_ms, offset_min);
    let cur = civil.hour as i64 * 60 + civil.min as i64;
    if start < end { cur >= start && cur < end } else { cur >= start || cur < end }
}


#[cfg(test)]
mod borrowed_tokenize_tests {
    use super::*;

    #[test]
    fn borrowed_matches_owned_tokenize_tf() {
        for text in [
            "Hello WORLD commonterm 烏龍茶訂單",
            "茶", "a B c123 45.6 結尾說明",
            "İSTANBUL Ǆeněk ΚΑΛΗΜΈΡΑ",
            "混合 MixedCASE 文字 with-dashes_and_underscores",
            "", "   ", "123 456",
        ] {
            let borrowed: Vec<String> = tokenize_tf_borrowed(text)
                .into_iter().map(|c| c.into_owned()).collect();
            assert_eq!(borrowed, tokenize_tf(text), "分詞不一致：{text}");
        }
    }
}
