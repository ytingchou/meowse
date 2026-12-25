// v0.24.2 資料自動 migration：舊版資料啟動時自動升級到目前格式。
//
// 資料版本（data.meta.json 的 dataVersion；舊版無此欄，靠形狀偵測）：
//   1 = 純快照（<=v0.7：只有 data.json，無 journal/meta）
//   2 = journal entity op（v0.8-v0.24.0：upsert/delete/order/field）
//   3 = journal 訊息級 op（v0.24.1：chat-meta/msg-upsert，舊版無法重播）
//   4 = 顯式版本標記 + 遷移狀態檔（v0.24.2 起，目前版本）
//
// 流程：偵測版本 -> 遷移前自動備份（backups/migration-<ts>-v<from>-to-v4/
// 含 manifest 校驗）-> 逐步正規化 -> 寫新快照+清空 journal -> 驗證
// （筆數/可解析/版本標記）-> 成功刪狀態檔；失敗回滾還原備份並進
// 唯讀保護（不毀資料、白話錯誤浮現）。中斷（kill 於中途）下次啟動
// 依狀態檔判斷：已完成則收尾、未完成則回滾後重跑。冪等：已是目前
// 版本直接跳過、不建備份。
//
// 降版保護：meta dataVersion 高於本版、或 journal 含本版不認識的 op
// （更新版程式寫的資料被舊版開啟）-> 唯讀保護、拒絕覆寫/截斷，
// 避免舊版把新欄位/新 op 默默丟掉。已出貨的舊版（<=v0.24.1）無法
// 回頭加保護，靠 meta 標記 + DATA-VERSION.txt 警告 + 文件說明。
#[allow(unused_imports)]
use super::*;

pub const CURRENT_DATA_VERSION: u64 = 4;
pub(super) const MIGRATION_STATE_FILE: &str = "data.migration.json";
pub(super) const DATA_VERSION_FILE: &str = "DATA-VERSION.txt";
const KNOWN_OPS: &[&str] = &["upsert", "delete", "order", "field", "chat-meta", "msg-upsert"];
/// 遷移會改寫的核心檔（備份+回滾範圍）。
const CORE_FILES: &[&str] = &["data.json", JOURNAL_FILE, META_FILE, "drafts.json"];
/// 不改寫、只備份+驗證可解析的 sidecar（設定/vault/工作流等）。
/// vault.enc.json 只原樣複製加密檔，不解密、不改寫。
const SIDECAR_FILES: &[&str] = &[
    "v08-settings.json", "v11-settings.json", "v12.json", "desktop.json",
    "mcp.json", "workflows.json", "skills-state.json", "browser.json",
    "vault.enc.json",
];
const KEEP_MIGRATION_BACKUPS: usize = 3;

#[derive(Clone, Debug, PartialEq)]
pub enum MigrationStatus {
    Fresh,
    AlreadyCurrent,
    Migrated,
    RecoveredInterrupted,
    CorruptSkipped,
    ReadOnlyProtected,
}

#[derive(Clone, Debug)]
pub struct MigrationOutcome {
    pub status: MigrationStatus,
    pub from_version: u64,
    pub to_version: u64,
    pub backup_dir: Option<PathBuf>,
    /// 唯讀保護原因（白話）；Some 時 Store::open 不得寫入任何資料。
    pub read_only_reason: Option<String>,
    pub note: String,
}

impl MigrationOutcome {
    fn simple(status: MigrationStatus, from: u64, note: String) -> Self {
        MigrationOutcome {
            status,
            from_version: from,
            to_version: CURRENT_DATA_VERSION,
            backup_dir: None,
            read_only_reason: None,
            note,
        }
    }
    fn protected(from: u64, reason: String) -> Self {
        MigrationOutcome {
            status: MigrationStatus::ReadOnlyProtected,
            from_version: from,
            to_version: CURRENT_DATA_VERSION,
            backup_dir: None,
            read_only_reason: Some(reason.clone()),
            note: reason,
        }
    }
}

/// 形狀偵測結果（不寫任何檔）。
pub(super) struct Detection {
    pub version: u64,
    pub has_data: bool,
    pub corrupt_snapshot: bool,
    pub unknown_ops: Vec<String>,
    pub external_edit: bool,
}

pub(super) fn detect(home: &Path) -> Detection {
    let snap_path = home.join("data.json");
    let journal_path = home.join(JOURNAL_FILE);
    let has_snap = effects::path_exists(&snap_path);
    let has_journal = effects::path_exists(&journal_path);
    let meta: Option<Value> = effects::read_string(home.join(META_FILE))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok());
    let meta_version = meta
        .as_ref()
        .and_then(|m| m["dataVersion"].as_u64());
    let snap_bytes = if has_snap {
        effects::read_bytes(&snap_path).unwrap_or_default()
    } else {
        Vec::new()
    };
    let corrupt_snapshot = (has_snap && serde_json::from_slice::<Db>(&snap_bytes).is_err())
        || (!has_snap && has_journal);
    let external_edit = meta
        .as_ref()
        .and_then(|m| m["snapshotHash"].as_str().map(|s| s.to_string()))
        .map(|h| has_snap && h != format!("{:016x}", util::fnv1a64(&snap_bytes)))
        .unwrap_or(false);
    let mut unknown_ops: Vec<String> = Vec::new();
    let mut has_msg_ops = false;
    if has_journal {
        let data = effects::read_bytes(&journal_path).unwrap_or_default();
        let (records, _) = parse_journal(&data);
        for (_, ops) in &records {
            for op in ops {
                let kind = op["op"].as_str().unwrap_or("");
                if kind == "chat-meta" || kind == "msg-upsert" {
                    has_msg_ops = true;
                }
                if !KNOWN_OPS.contains(&kind) && !unknown_ops.iter().any(|k| k == kind) {
                    unknown_ops.push(kind.to_string());
                }
            }
        }
    }
    let version = if let Some(v) = meta_version {
        v
    } else if has_msg_ops {
        3
    } else if has_journal || meta.is_some() {
        2
    } else if has_snap {
        1
    } else {
        0
    };
    Detection {
        version,
        has_data: has_snap || has_journal,
        corrupt_snapshot,
        unknown_ops,
        external_edit,
    }
}

/// 唯讀檢視載入（快照+journal 重播，不寫檔）：遷移前筆數與
/// external-edit 語意（快照被外部改寫時以快照為準、journal 不重播）
/// 與 load_with_journal 一致。回傳 (db, seq)。
pub(super) fn load_view(home: &Path, det: &Detection) -> Option<(Db, u64)> {
    let snap = effects::read_bytes(home.join("data.json")).ok()?;
    let mut db: Db = serde_json::from_slice(&snap).ok()?;
    let snap_seq = db.seq;
    let mut seq = snap_seq;
    if !det.external_edit {
        if let Ok(journal) = effects::read_bytes(home.join(JOURNAL_FILE)) {
            let (records, _) = parse_journal(&journal);
            for (rec_seq, ops) in &records {
                seq = seq.max(*rec_seq);
                if *rec_seq > snap_seq {
                    for op in ops {
                        apply_op(&mut db, op);
                    }
                }
            }
        }
    }
    if det.version <= 1 {
        seq = 0;
        db.seq = 0;
    }
    Some((db, seq))
}

fn counts_json(db: &Db) -> Value {
    let c = db_counts(db);
    json!({"chats": c.0, "messages": c.1, "goals": c.2, "tracking": c.3,
        "schedules": c.4, "feed": c.5, "ideas": c.6, "inbox": c.7,
        "subagents": c.8, "connections": db.connections.len(),
        "claims": db.claims.len()})
}

fn file_entry(home: &Path, name: &str) -> Value {
    match effects::read_bytes(home.join(name)) {
        Ok(bytes) => json!({"name": name, "exists": true, "bytes": bytes.len(),
            "fnv": format!("{:016x}", util::fnv1a64(&bytes))}),
        Err(_) => json!({"name": name, "exists": false, "bytes": 0, "fnv": ""}),
    }
}

/// 遷移前備份：複製核心+sidecar 檔到時間戳目錄並寫 manifest，
/// 逐檔校驗複本雜湊與原檔一致才算備份成功。
fn make_backup(home: &Path, from: u64, counts: &Value) -> Result<PathBuf, String> {
    let dir = home
        .join("backups")
        .join(format!("migration-{}-v{}-to-v{}", util::now_ms(), from, CURRENT_DATA_VERSION));
    effects::ensure_dir_all(&dir).map_err(|e| format!("建立遷移備份目錄失敗：{}", e))?;
    let mut files = Vec::new();
    for name in CORE_FILES.iter().chain(SIDECAR_FILES.iter()) {
        let entry = file_entry(home, name);
        if entry["exists"].as_bool().unwrap_or(false) {
            effects::copy(home.join(name), dir.join(name))
                .map_err(|e| format!("備份 {} 失敗：{}", name, e))?;
            let copied = effects::read_bytes(dir.join(name)).unwrap_or_default();
            if format!("{:016x}", util::fnv1a64(&copied)) != entry["fnv"].as_str().unwrap_or("") {
                return Err(format!("備份 {} 校驗不一致，已中止遷移（原資料未動）", name));
            }
        }
        files.push(entry);
    }
    let manifest = json!({"kind": "meowse-migration-backup", "fromVersion": from,
        "toVersion": CURRENT_DATA_VERSION, "appVersion": env!("CARGO_PKG_VERSION"),
        "startedAt": util::now_ms(), "counts": counts, "files": files});
    util::atomic_write(&dir.join("manifest.json"), manifest.to_string().as_bytes())
        .map_err(|e| format!("寫入備份 manifest 失敗：{}", e))?;
    Ok(dir)
}

fn read_manifest(dir: &Path) -> Option<Value> {
    let text = effects::read_string(dir.join("manifest.json")).ok()?;
    serde_json::from_str(&text).ok()
}

/// 驗證備份目錄完整（manifest 在、逐檔雜湊一致）。
fn backup_valid(dir: &Path) -> bool {
    let Some(manifest) = read_manifest(dir) else { return false };
    let Some(files) = manifest["files"].as_array() else { return false };
    files.iter().all(|f| {
        if !f["exists"].as_bool().unwrap_or(false) {
            return true;
        }
        let name = f["name"].as_str().unwrap_or("");
        match effects::read_bytes(dir.join(name)) {
            Ok(bytes) => format!("{:016x}", util::fnv1a64(&bytes)) == f["fnv"].as_str().unwrap_or(""),
            Err(_) => false,
        }
    })
}

/// 回滾：依 manifest 把備份檔逐字還原；備份時不存在的檔刪除
/// （遷移途中新建的 meta/drafts 等），回到遷移前狀態。
fn rollback(home: &Path, dir: &Path) -> Result<(), String> {
    let manifest = read_manifest(dir).ok_or("備份 manifest 不存在，無法回滾")?;
    let files = manifest["files"].as_array().cloned().unwrap_or_default();
    for f in &files {
        let name = f["name"].as_str().unwrap_or("");
        if name.is_empty() || name.contains('/') || name.contains('\\') {
            continue;
        }
        if f["exists"].as_bool().unwrap_or(false) {
            let bytes = effects::read_bytes(dir.join(name))
                .map_err(|e| format!("回滾讀取備份 {} 失敗：{}", name, e))?;
            util::atomic_write(&home.join(name), &bytes)
                .map_err(|e| format!("回滾還原 {} 失敗：{}", name, e))?;
        } else if effects::path_exists(&home.join(name)) {
            let _ = effects::delete_file(home.join(name));
        }
    }
    Ok(())
}

fn write_state(home: &Path, from: u64, backup_dir: &Path, phase: &str, counts: &Value) {
    let state = json!({"fromVersion": from, "toVersion": CURRENT_DATA_VERSION,
        "backupDir": backup_dir.display().to_string(), "phase": phase,
        "startedAt": util::now_ms(), "expectedCounts": counts});
    let _ = util::atomic_write(
        &home.join(MIGRATION_STATE_FILE),
        state.to_string().as_bytes(),
    );
}

fn prune_backups(home: &Path, keep_dir: Option<&Path>) {
    let root = home.join("backups");
    let Ok(rd) = effects::read_dir(&root) else { return };
    let mut dirs: Vec<PathBuf> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .map(|n| n.to_string_lossy().starts_with("migration-"))
                .unwrap_or(false)
        })
        .collect();
    dirs.sort();
    let excess = dirs.len().saturating_sub(KEEP_MIGRATION_BACKUPS);
    for dir in dirs.into_iter().take(excess) {
        if Some(dir.as_path()) != keep_dir {
            let _ = effects::delete_dir_all(&dir);
        }
    }
}

/// 降版警告標記：給人看的版本說明（舊版程式不會讀，但使用者/
/// 支援人員一眼可見；meta 的 dataVersion 是程式可讀標記）。
fn ensure_version_marker(home: &Path) {
    let content = format!(
        "Meowse 資料版本：{}\n由 Meowse v{} 寫入。\n\
         警告：請勿用舊版 Meowse（v0.24.1 以前）開啟這份資料——舊版無法\n\
         重播新版 journal 紀錄，可能遺失最近的對話變更。要降版請先在新版\n\
         做備份/匯出，或還原 backups/ 內的 migration 備份。\n\
         詳見 docs/data-migration.zh-TW.md。\n",
        CURRENT_DATA_VERSION,
        env!("CARGO_PKG_VERSION")
    );
    let path = home.join(DATA_VERSION_FILE);
    if effects::read_string(&path).ok().as_deref() != Some(content.as_str()) {
        let _ = util::atomic_write(&path, content.as_bytes());
    }
}

/// 逐步正規化（每步冪等；欄位預設由 serde default 補齊後在
/// 快照重寫時實體化，舊版缺的欄位一次補齊）：
/// - v0.6 前主動頻率值 daily/twice-daily/weekly -> high/medium/low
/// - 草稿：快照內 draft 併入 drafts.json sidecar（sidecar 優先）
fn normalize(home: &Path, db: &mut Db) -> Result<(), String> {
    let freq = match db.config.proactive_frequency.as_str() {
        "daily" => "high",
        "twice-daily" => "medium",
        "weekly" => "low",
        other => other,
    };
    db.config.proactive_frequency = freq.to_string();
    let mut drafts: std::collections::BTreeMap<String, String> = effects::read_bytes(
        home.join("drafts.json"),
    )
    .ok()
    .and_then(|b| serde_json::from_slice(&b).ok())
    .unwrap_or_default();
    let mut changed = false;
    for chat in &mut db.chats {
        if let Some(d) = drafts.get(&chat.id) {
            // sidecar 是草稿真相來源：快照內舊草稿不得在之後的 save
            // 反過來覆蓋 sidecar，先同步進快照形狀
            chat.draft = d.clone();
        } else if !chat.draft.is_empty() {
            drafts.insert(chat.id.clone(), chat.draft.clone());
            changed = true;
        }
    }
    if changed {
        let bytes = serde_json::to_vec(&drafts).map_err(|e| e.to_string())?;
        util::atomic_write(&home.join("drafts.json"), &bytes)
            .map_err(|e| format!("草稿 sidecar 寫入失敗：{}", e))?;
    }
    Ok(())
}

#[cfg(test)]
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Failpoint {
    None,
    AfterBackup,
    VerifyMismatch,
}
#[cfg(not(test))]
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Failpoint {
    None,
}

/// 啟動時自動 migration 入口（Store::open 呼叫，load 之前）。
pub fn run_startup_migration(home: &Path) -> MigrationOutcome {
    run_migration_inner(home, Failpoint::None)
}

pub(super) fn run_migration_inner(home: &Path, fail: Failpoint) -> MigrationOutcome {
    let _ = effects::ensure_dir_all(home);
    // ---- 中斷遷移恢復：狀態檔還在 = 上次沒跑完 ----
    let state_path = home.join(MIGRATION_STATE_FILE);
    if let Ok(text) = effects::read_string(&state_path) {
        if let Ok(state) = serde_json::from_str::<Value>(&text) {
            return recover_interrupted(home, &state, fail);
        }
        // 狀態檔損壞：不猜、不動資料，唯讀保護並白話浮現
        return MigrationOutcome::protected(
            detect(home).version,
            "遷移狀態檔損壞，已進入唯讀保護（未覆寫任何資料）。請跑 meowse doctor 查看備份位置，或還原 backups/ 內的 migration 備份後刪除 data.migration.json 再啟動。".into(),
        );
    }
    migrate_fresh_check(home, fail)
}

fn recover_interrupted(home: &Path, state: &Value, fail: Failpoint) -> MigrationOutcome {
    let from = state["fromVersion"].as_u64().unwrap_or(0);
    let backup_dir = PathBuf::from(state["backupDir"].as_str().unwrap_or(""));
    let det = detect(home);
    // 已完成但來不及刪狀態檔：版本已到目前版且筆數吻合 -> 收尾
    if det.version == CURRENT_DATA_VERSION && !det.corrupt_snapshot {
        if let Some((db, _)) = load_view(home, &det) {
            if counts_json(&db) == state["expectedCounts"] {
                let _ = effects::delete_file(home.join(MIGRATION_STATE_FILE));
                ensure_version_marker(home);
                let mut out = MigrationOutcome::simple(
                    MigrationStatus::RecoveredInterrupted,
                    from,
                    format!("上次遷移已完成、僅收尾未做，已確認資料完整（備份在 {}）", backup_dir.display()),
                );
                out.backup_dir = Some(backup_dir);
                return out;
            }
        }
    }
    // 未完成：備份完整才回滾後重跑；備份不可用就唯讀保護不亂動
    if !backup_valid(&backup_dir) {
        return MigrationOutcome::protected(
            det.version,
            format!(
                "上次資料遷移中斷且備份不完整（{}），已進入唯讀保護（未覆寫任何資料）。請先手動備份整個資料目錄，再跑 meowse doctor 查看狀態。",
                backup_dir.display()
            ),
        );
    }
    if let Err(e) = rollback(home, &backup_dir) {
        return MigrationOutcome::protected(
            det.version,
            format!("上次遷移中斷、回滾失敗（{}），已進入唯讀保護。備份在 {}，請手動還原後刪除 data.migration.json 再啟動。", e, backup_dir.display()),
        );
    }
    let _ = effects::delete_file(home.join(MIGRATION_STATE_FILE));
    effects::log!("[meowse] 偵測到上次遷移中斷，已回滾至遷移前狀態並重新遷移");
    let mut out = migrate_fresh_check(home, fail);
    if out.status == MigrationStatus::Migrated {
        out.status = MigrationStatus::RecoveredInterrupted;
        out.note = format!("上次遷移中斷，已回滾後重新遷移完成。{}", out.note);
    }
    out
}

fn migrate_fresh_check(home: &Path, fail: Failpoint) -> MigrationOutcome {
    let det = detect(home);
    if !det.has_data {
        ensure_version_marker(home);
        return MigrationOutcome::simple(
            MigrationStatus::Fresh,
            0,
            "全新資料目錄，直接以目前資料版本建立".into(),
        );
    }
    if det.version > CURRENT_DATA_VERSION {
        return MigrationOutcome::protected(
            det.version,
            format!(
                "這份資料是更新版 Meowse 寫的（資料版本 {}，本版只支援到 {}），已進入唯讀保護、拒絕覆寫以免遺失新欄位。請改用新版 Meowse 開啟，或還原 backups/ 內的 migration 備份再用本版。",
                det.version, CURRENT_DATA_VERSION
            ),
        );
    }
    if !det.unknown_ops.is_empty() {
        return MigrationOutcome::protected(
            det.version,
            format!(
                "journal 含本版不認識的紀錄（{}），這份資料應是更新版 Meowse 寫的，已進入唯讀保護、拒絕覆寫/截斷以免遺失資料。請改用新版 Meowse 開啟。",
                det.unknown_ops.join(", ")
            ),
        );
    }
    if det.corrupt_snapshot {
        // 損壞快照走既有唯讀保護路徑（備份原檔、不覆寫），遷移不插手
        return MigrationOutcome::simple(
            MigrationStatus::CorruptSkipped,
            det.version,
            "data.json 損壞，跳過遷移，交由損壞唯讀保護處理（不覆寫原檔）".into(),
        );
    }
    if det.version == CURRENT_DATA_VERSION {
        ensure_version_marker(home);
        return MigrationOutcome::simple(
            MigrationStatus::AlreadyCurrent,
            det.version,
            "資料已是目前版本，不需遷移".into(),
        );
    }
    do_migrate(home, &det, fail)
}

fn do_migrate(home: &Path, det: &Detection, fail: Failpoint) -> MigrationOutcome {
    let _ = fail; // 非 test build 無注入點
    let from = det.version;
    let Some((mut db, seq)) = load_view(home, det) else {
        return MigrationOutcome::simple(
            MigrationStatus::CorruptSkipped,
            from,
            "資料無法解析，跳過遷移（不覆寫原檔）".into(),
        );
    };
    let counts_before = counts_json(&db);
    let backup_dir = match make_backup(home, from, &counts_before) {
        Ok(dir) => dir,
        Err(e) => {
            return MigrationOutcome::protected(
                from,
                format!("遷移前備份失敗（{}），已進入唯讀保護（原資料未動）。請確認磁碟空間/權限後重啟。", e),
            );
        }
    };
    write_state(home, from, &backup_dir, "backed-up", &counts_before);
    let attempt = (|| -> Result<(), String> {
        #[cfg(test)]
        if fail == Failpoint::AfterBackup {
            return Err("測試注入失敗（備份後）".into());
        }
        normalize(home, &mut db)?;
        if from == 1 && !effects::path_exists(home.join(BAK_FILE)) {
            // 相容舊版遷移備份名 data.json.bak-v07（既有使用者/腳本可能認它）
            let _ = effects::copy(backup_dir.join("data.json"), home.join(BAK_FILE));
        }
        write_snapshot(home, &db, seq).map_err(|e| format!("新快照寫入失敗：{}", e))?;
        truncate_journal(home).map_err(|e| format!("journal 清空失敗：{}", e))?;
        write_state(home, from, &backup_dir, "migrated", &counts_before);
        // 驗證：重讀筆數一致、版本標記正確、journal 可解析
        let det2 = detect(home);
        if det2.version != CURRENT_DATA_VERSION || det2.corrupt_snapshot {
            return Err("驗證失敗：遷移後版本標記或快照不正確".into());
        }
        let (db2, _) = load_view(home, &det2).ok_or("驗證失敗：遷移後資料無法重讀")?;
        #[cfg(test)]
        if fail == Failpoint::VerifyMismatch {
            return Err("測試注入失敗（驗證筆數不一致）".into());
        }
        if counts_json(&db2) != counts_before {
            return Err("驗證失敗：遷移前後筆數不一致".into());
        }
        Ok(())
    })();
    match attempt {
        Ok(()) => {
            let _ = effects::delete_file(home.join(MIGRATION_STATE_FILE));
            ensure_version_marker(home);
            prune_backups(home, Some(&backup_dir));
            let note = format!(
                "資料已自動遷移 v{} -> v{}（遷移前備份在 {}，保留最近 {} 份）",
                from,
                CURRENT_DATA_VERSION,
                backup_dir.display(),
                KEEP_MIGRATION_BACKUPS
            );
            effects::log!("[meowse] {}", note);
            let mut out = MigrationOutcome::simple(MigrationStatus::Migrated, from, note);
            out.backup_dir = Some(backup_dir);
            out
        }
        Err(e) => {
            // 回滾還原備份 + 唯讀保護：不毀資料、白話浮現，下次啟動重試
            let rolled = rollback(home, &backup_dir);
            write_state(home, from, &backup_dir, "failed", &counts_before);
            let reason = match rolled {
                Ok(()) => format!(
                    "資料遷移失敗（{}），已回滾還原遷移前備份（{}）並進入唯讀保護，未遺失資料。請確認磁碟空間/權限後重啟重試；備份保留在原處。",
                    e,
                    backup_dir.display()
                ),
                Err(re) => format!(
                    "資料遷移失敗（{}）且回滾失敗（{}），已進入唯讀保護。備份在 {}，請手動還原後刪除 data.migration.json 再啟動。",
                    e,
                    re,
                    backup_dir.display()
                ),
            };
            effects::log!("[meowse] {}", reason);
            let mut out = MigrationOutcome::protected(from, reason);
            out.backup_dir = Some(backup_dir);
            out
        }
    }
}

/// doctor / 診斷用：資料版本、遷移狀態、最近備份位置（唯讀，不寫檔）。
pub fn data_version_report(home: &Path) -> Value {
    let det = detect(home);
    let state: Option<Value> = effects::read_string(home.join(MIGRATION_STATE_FILE))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok());
    let mut backups: Vec<PathBuf> = effects::read_dir(home.join("backups"))
        .map(|rd| {
            rd.flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.file_name()
                        .map(|n| n.to_string_lossy().starts_with("migration-"))
                        .unwrap_or(false)
                })
                .collect()
        })
        .unwrap_or_default();
    backups.sort();
    json!({"dataVersion": det.version, "currentDataVersion": CURRENT_DATA_VERSION,
        "hasData": det.has_data, "corruptSnapshot": det.corrupt_snapshot,
        "unknownOps": det.unknown_ops,
        "migrationState": state,
        "latestMigrationBackup": backups.last().map(|p| p.display().to_string()),
        "migrationBackupCount": backups.len()})
}

pub fn data_version_doctor_lines(home: &Path) -> Vec<String> {
    let r = data_version_report(home);
    let mut lines = vec![format!(
        "資料版本：{}（本版支援到 {}）{}",
        r["dataVersion"],
        CURRENT_DATA_VERSION,
        if r["dataVersion"].as_u64().unwrap_or(0) > CURRENT_DATA_VERSION {
            " ⚠️ 比本版新，啟動會唯讀保護拒絕覆寫，請用新版開啟"
        } else if r["dataVersion"].as_u64().unwrap_or(0) < CURRENT_DATA_VERSION
            && r["hasData"].as_bool().unwrap_or(false)
        {
            "（舊版格式，下次啟動會自動備份並遷移）"
        } else {
            ""
        }
    )];
    if let Some(b) = r["latestMigrationBackup"].as_str() {
        lines.push(format!(
            "最近遷移備份：{}（共 {} 份，保留最近 {} 份）",
            b, r["migrationBackupCount"], KEEP_MIGRATION_BACKUPS
        ));
    } else {
        lines.push("最近遷移備份：尚無（尚未遷移過或全新安裝）".into());
    }
    if !r["migrationState"].is_null() {
        lines.push(format!(
            "⚠️ 遷移狀態檔存在（phase={}）：上次遷移未完成或失敗，下次啟動會自動回滾/收尾；備份在 {}",
            r["migrationState"]["phase"].as_str().unwrap_or("?"),
            r["migrationState"]["backupDir"].as_str().unwrap_or("?")
        ));
    }
    if r["corruptSnapshot"].as_bool().unwrap_or(false) {
        lines.push("⚠️ data.json 損壞或遺失：啟動會唯讀保護、不覆寫原檔".into());
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_home(tag: &str) -> PathBuf {
        let dir = effects::temp_dir().join(format!(
            "meowse-migrate-{}-{}-{}",
            tag,
            effects::process_id(),
            util::now_ms()
        ));
        let _ = effects::delete_dir_all(&dir);
        effects::ensure_dir_all(&dir).unwrap();
        dir
    }

    fn write_legacy(home: &Path) {
        // v0.7 形狀：只有 data.json，config 缺新欄位、頻率舊值
        let db = json!({"config": {"assistantName": "舊喵", "proactiveFrequency": "daily",
                "seededIntro": true, "seededProactive": true},
            "chats": [{"id": "c1", "title": "舊對話", "draft": "未送草稿",
                "messages": [{"id": "m1", "role": "user", "text": "你好"}]}],
            "goals": [{"id": "g1", "title": "目標"}],
            "schedules": [{"id": "s1", "name": "晨報", "kind": "cron", "expr": "0 8 * * *"}]});
        effects::write_bytes(home.join("data.json"), db.to_string()).unwrap();
    }

    #[test]
    fn rollback_on_verify_failure_restores_original_bytes() {
        let home = temp_home("rollback");
        write_legacy(&home);
        let original = effects::read_bytes(home.join("data.json")).unwrap();
        let out = run_migration_inner(&home, Failpoint::VerifyMismatch);
        assert_eq!(out.status, MigrationStatus::ReadOnlyProtected);
        assert!(out.read_only_reason.unwrap().contains("回滾"));
        // 原檔逐字還原、遷移新建的 meta/journal/drafts 被移除
        assert_eq!(effects::read_bytes(home.join("data.json")).unwrap(), original);
        assert!(!effects::path_exists(home.join(META_FILE)));
        assert!(!effects::path_exists(home.join(JOURNAL_FILE)));
        assert!(out.backup_dir.as_ref().unwrap().join("manifest.json").exists());
        let _ = effects::delete_dir_all(&home);
    }

    #[test]
    fn interrupted_after_backup_recovers_and_migrates() {
        let home = temp_home("interrupt");
        write_legacy(&home);
        // 模擬 kill 於備份後：先跑出備份+狀態，再把資料改成半遷移形狀
        let det = detect(&home);
        let (db, _) = load_view(&home, &det).unwrap();
        let counts = counts_json(&db);
        let backup = make_backup(&home, 1, &counts).unwrap();
        write_state(&home, 1, &backup, "backed-up", &counts);
        effects::write_bytes(home.join("data.json"), b"{\"chats\":[]}").unwrap();
        let out = run_startup_migration(&home);
        assert_eq!(out.status, MigrationStatus::RecoveredInterrupted);
        let det2 = detect(&home);
        assert_eq!(det2.version, CURRENT_DATA_VERSION);
        let (db2, _) = load_view(&home, &det2).unwrap();
        assert_eq!(db2.chats.len(), 1);
        assert_eq!(db2.chats[0].messages.len(), 1);
        assert_eq!(db2.config.proactive_frequency, "high");
        let _ = effects::delete_dir_all(&home);
    }

    #[test]
    fn idempotent_second_run_no_new_backup() {
        let home = temp_home("idem");
        write_legacy(&home);
        let first = run_startup_migration(&home);
        assert_eq!(first.status, MigrationStatus::Migrated);
        let report1 = data_version_report(&home);
        let second = run_startup_migration(&home);
        assert_eq!(second.status, MigrationStatus::AlreadyCurrent);
        let report2 = data_version_report(&home);
        assert_eq!(report1["migrationBackupCount"], report2["migrationBackupCount"]);
        assert_eq!(report2["dataVersion"], json!(CURRENT_DATA_VERSION));
        let _ = effects::delete_dir_all(&home);
    }
}
