// v0.24.1 P1：增量持久化 diff（自 model.rs 拆出並改寫）。
//
// 舊版每 save：重建全部 baseline HashMap/order Vec（每 entity 一次
// id 字串 clone）、對話變更整段 upsert（長對話改標題 = 數 MB journal
// + 可能連鎖 compaction）、新增 entity 附帶全量 order op。
// 新版：
// 1. baseline 增量維護——compute_diff 只算 ops + PendingBaseline delta，
//    journal append 成功才套用 delta；append 失敗 baseline 不動、
//    下次 save 重試同一批（與舊版失敗語意相同，不冒漏落盤風險）。
// 2. 訊息級 journal op——對話 meta 變更走 chat-meta、訊息 append/編輯
//    走 msg-upsert；刪除/重排訊息等複雜形狀退回整段 upsert（正確優先）。
// 3. order op 抑制——新 entity 依序 append、刪除 retain 後重播順序
//    與目標一致時不寫全量 order op。
// 4. 序列化重用 scratch 緩衝；order 未變不配置 Vec<String>。
//
// 誠實邊界：呼叫端直接改 db 後 save()（168+ 處），沒有攔截點可做
// 真 dirty-marking 而不冒漏標=資料遺失；故指紋掃描仍是安全網
// （每 save hash 全部訊息文字），省下的是配置/序列化/寫入量。
// 掃描成本量測見 docs/perf-memory-v0241.zh-TW.md。
#[allow(unused_imports)]
use super::*;

/// 待套用的 baseline delta（append 成功後 apply；失敗直接丟棄）。
#[derive(Default)]
pub(super) struct PendingBaseline {
    coll: Vec<(&'static str, String, Option<u64>)>,
    order: Vec<(&'static str, Vec<String>)>,
    fields: Vec<(&'static str, u64)>,
    chat_detail: Vec<(String, Option<ChatDetailPending>)>,
}

enum ChatDetailPending {
    Meta(u64),
    Full(ChatDetail),
}

impl PendingBaseline {
    pub(super) fn apply(self, baseline: &mut Baseline) {
        for (name, id, hash) in self.coll {
            let map = baseline.coll.entry(name).or_default();
            match hash {
                Some(h) => { map.insert(id, h); }
                None => { map.remove(&id); }
            }
        }
        for (name, order) in self.order {
            baseline.order.insert(name, order);
        }
        for (name, hash) in self.fields {
            baseline.fields.insert(name, hash);
        }
        for (id, detail) in self.chat_detail {
            match detail {
                Some(ChatDetailPending::Meta(fp)) => {
                    if let Some(d) = baseline.chat_detail.get_mut(&id) {
                        d.meta_fp = fp;
                    }
                }
                Some(ChatDetailPending::Full(d)) => {
                    baseline.chat_detail.insert(id, d);
                }
                None => { baseline.chat_detail.remove(&id); }
            }
        }
    }
}

/// 序列化進 scratch 並 hash（不配置新 Vec；op 需要 bytes 時用 scratch）。
fn entity_hash<T: Serialize>(v: &T, scratch: &mut Vec<u8>) -> u64 {
    scratch.clear();
    let _ = serde_json::to_writer(&mut *scratch, v);
    fast_hash(scratch, 0xcbf2_9ce4_8422_2325)
}

fn upsert_op(name: &str, id: &str, raw: &[u8]) -> String {
    format!(
        "{{\"op\":\"upsert\",\"coll\":\"{}\",\"id\":{},\"v\":{}}}",
        name,
        serde_json::to_string(id).unwrap_or_else(|_| "\"\"".into()),
        String::from_utf8_lossy(raw)
    )
}

/// 刪除 + order op 處理（共用）：只在可能有刪除或 order 改變時才
/// 配置 id 集合；order 重播等價時抑制全量 order op。
#[allow(clippy::too_many_arguments)]
fn diff_deletes_order(
    name: &'static str,
    id_strs: &[String],
    new_ids: &[String],
    order_changed: bool,
    baseline: &Baseline,
    ops: &mut Vec<String>,
    pending: &mut PendingBaseline,
    changed_ids: &mut Vec<String>,
    build_ops: bool,
) {
    let old_map = baseline.coll.get(name);
    let delete_possible = old_map
        .map(|m| m.len() != id_strs.len() || !new_ids.is_empty())
        .unwrap_or(false);
    if delete_possible {
        let present: HashSet<&str> = id_strs.iter().map(|s| s.as_str()).collect();
        if let Some(old) = old_map {
            for id in old.keys() {
                if !present.contains(id.as_str()) {
                    if build_ops {
                        ops.push(format!(
                            "{{\"op\":\"delete\",\"coll\":\"{}\",\"id\":{}}}",
                            name,
                            serde_json::to_string(id).unwrap_or_else(|_| "\"\"".into())
                        ));
                    }
                    pending.coll.push((name, id.clone(), None));
                    if name == "chats" {
                        pending.chat_detail.push((id.clone(), None));
                    }
                    changed_ids.push(id.clone());
                }
            }
        }
    }
    if order_changed {
        // 重播順序 = 舊 order 去掉已刪 + 新 id（依目標順序 append）。
        // 與目標一致就不寫 order op（baseline order 仍更新）。
        let present: HashSet<&str> = id_strs.iter().map(|s| s.as_str()).collect();
        let replay_eq = baseline.order.get(name).map(|old| {
            let kept = old.iter().filter(|id| present.contains(id.as_str()));
            kept.chain(new_ids.iter()).eq(id_strs.iter())
        }).unwrap_or(false);
        if build_ops && !replay_eq {
            ops.push(format!(
                "{{\"op\":\"order\",\"coll\":\"{}\",\"ids\":{}}}",
                name,
                serde_json::to_string(id_strs).unwrap_or_else(|_| "[]".into())
            ));
        }
        pending.order.push((name, id_strs.to_vec()));
    }
}

fn order_changed<'a>(baseline: &Baseline, name: &str, ids: impl Iterator<Item = &'a str>) -> bool {
    match baseline.order.get(name) {
        None => true,
        Some(old) => !old.iter().map(|s| s.as_str()).eq(ids),
    }
}

#[allow(clippy::too_many_arguments)]
fn diff_coll<T: Serialize>(
    name: &'static str,
    items: &[T],
    id_of: impl Fn(&T) -> &str,
    baseline: &Baseline,
    ops: &mut Vec<String>,
    pending: &mut PendingBaseline,
    changed_ids: &mut Vec<String>,
    build_ops: bool,
    scratch: &mut Vec<u8>,
) {
    let old = baseline.coll.get(name);
    let mut new_ids: Vec<String> = Vec::new();
    for item in items {
        let id = id_of(item);
        let hash = entity_hash(item, scratch);
        let old_hash = old.and_then(|m| m.get(id));
        if old_hash.is_none() {
            new_ids.push(id.to_string());
        }
        if old_hash != Some(&hash) {
            if build_ops {
                ops.push(upsert_op(name, id, scratch));
            }
            pending.coll.push((name, id.to_string(), Some(hash)));
            changed_ids.push(id.to_string());
        }
    }
    let changed_order = order_changed(baseline, name, items.iter().map(|x| id_of(x)));
    let delete_possible = old
        .map(|m| m.len() != items.len() || !new_ids.is_empty())
        .unwrap_or(false);
    if changed_order || delete_possible {
        let id_strs: Vec<String> = items.iter().map(|x| id_of(x).to_string()).collect();
        diff_deletes_order(name, &id_strs, &new_ids, changed_order,
            baseline, ops, pending, changed_ids, build_ops);
    }
}

/// chat-meta op 的序列化形狀（messages 空陣列；欄位與 Chat 同步，
/// tests/v241_perf_p1.rs 以重播 differential 守門，漏欄位會 fail）。
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ChatMeta<'a> {
    id: &'a str,
    title: &'a str,
    archived: bool,
    created_at: i64,
    updated_at: i64,
    messages: &'a [Msg],
    context_percent: f64,
    draft: &'a str,
    pinned: bool,
    is_main: bool,
    last_read_at: i64,
    turn_state: &'a str,
    turn_started_at: i64,
}

fn chat_meta_op(c: &Chat, scratch: &mut Vec<u8>) -> String {
    let meta = ChatMeta {
        id: &c.id, title: &c.title, archived: c.archived,
        created_at: c.created_at, updated_at: c.updated_at,
        messages: &[], context_percent: c.context_percent,
        draft: &c.draft, pinned: c.pinned, is_main: c.is_main,
        last_read_at: c.last_read_at, turn_state: &c.turn_state,
        turn_started_at: c.turn_started_at,
    };
    scratch.clear();
    let _ = serde_json::to_writer(&mut *scratch, &meta);
    format!(
        "{{\"op\":\"chat-meta\",\"id\":{},\"v\":{}}}",
        serde_json::to_string(&c.id).unwrap_or_else(|_| "\"\"".into()),
        String::from_utf8_lossy(scratch)
    )
}

/// 對話 diff：meta/msg 增量 op；形狀複雜（刪訊息/重排）退回整段 upsert。
#[allow(clippy::too_many_arguments)]
fn diff_chats(
    chats: &[Chat],
    baseline: &Baseline,
    ops: &mut Vec<String>,
    pending: &mut PendingBaseline,
    changed_chats: &mut Vec<String>,
    build_ops: bool,
    scratch: &mut Vec<u8>,
    scratch_fps: &mut Vec<u64>,
    scratch_ids: &mut Vec<u64>,
) {
    let old = baseline.coll.get("chats");
    let mut new_ids: Vec<String> = Vec::new();
    for chat in chats {
        let meta_fp = chat_meta_fingerprint(chat);
        scratch_fps.clear();
        scratch_ids.clear();
        for m in &chat.messages {
            scratch_ids.push(hash_str(&m.id, 0xcbf2_9ce4_8422_2325));
            scratch_fps.push(msg_fingerprint(m));
        }
        let mut combined = hash_i64(meta_fp as i64, 0xcbf2_9ce4_8422_2325);
        combined = hash_i64(chat.messages.len() as i64, combined);
        for fp in scratch_fps.iter() {
            combined = hash_i64(*fp as i64, combined);
        }
        let detail = baseline.chat_detail.get(&chat.id);
        if old.and_then(|m| m.get(&chat.id)).is_none() {
            new_ids.push(chat.id.clone());
        }
        let unchanged = detail.map(|d| {
            d.meta_fp == meta_fp
                && d.msg_fps == *scratch_fps
                && d.msg_id_hashes == *scratch_ids
        }).unwrap_or(false);
        if unchanged {
            continue;
        }
        changed_chats.push(chat.id.clone());
        pending.coll.push(("chats", chat.id.clone(), Some(combined)));
        // 增量形狀：舊訊息 id 序列是新序列的前綴（append/原地編輯）
        let prefix_ok = detail.map(|d| {
            scratch_ids.len() >= d.msg_id_hashes.len()
                && scratch_ids[..d.msg_id_hashes.len()] == d.msg_id_hashes[..]
        }).unwrap_or(false);
        if build_ops && prefix_ok {
            let d = detail.unwrap();
            if d.meta_fp != meta_fp {
                ops.push(chat_meta_op(chat, scratch));
            }
            for (i, m) in chat.messages.iter().enumerate() {
                if i >= d.msg_fps.len() || d.msg_fps[i] != scratch_fps[i] {
                    scratch.clear();
                    let _ = serde_json::to_writer(&mut *scratch, m);
                    ops.push(format!(
                        "{{\"op\":\"msg-upsert\",\"chatId\":{},\"v\":{}}}",
                        serde_json::to_string(&chat.id).unwrap_or_else(|_| "\"\"".into()),
                        String::from_utf8_lossy(scratch)
                    ));
                }
            }
        } else if build_ops {
            scratch.clear();
            let _ = serde_json::to_writer(&mut *scratch, chat);
            ops.push(upsert_op("chats", &chat.id, scratch));
        }
        let msgs_same = detail.map(|d| {
            d.msg_fps == *scratch_fps && d.msg_id_hashes == *scratch_ids
        }).unwrap_or(false);
        if msgs_same {
            pending.chat_detail.push((chat.id.clone(),
                Some(ChatDetailPending::Meta(meta_fp))));
        } else {
            pending.chat_detail.push((chat.id.clone(),
                Some(ChatDetailPending::Full(ChatDetail {
                    meta_fp,
                    msg_id_hashes: scratch_ids.clone(),
                    msg_fps: scratch_fps.clone(),
                }))));
        }
    }
    let changed_order = order_changed(baseline, "chats", chats.iter().map(|c| c.id.as_str()));
    let delete_possible = old
        .map(|m| m.len() != chats.len() || !new_ids.is_empty())
        .unwrap_or(false);
    if changed_order || delete_possible {
        let id_strs: Vec<String> = chats.iter().map(|c| c.id.clone()).collect();
        diff_deletes_order("chats", &id_strs, &new_ids, changed_order,
            baseline, ops, pending, changed_chats, build_ops);
    }
}

fn diff_field<T: Serialize>(
    name: &'static str,
    value: &T,
    baseline: &Baseline,
    ops: &mut Vec<String>,
    pending: &mut PendingBaseline,
    build_ops: bool,
    scratch: &mut Vec<u8>,
) {
    let hash = entity_hash(value, scratch);
    if baseline.fields.get(name) != Some(&hash) {
        if build_ops {
            ops.push(format!(
                "{{\"op\":\"field\",\"name\":\"{}\",\"v\":{}}}",
                name,
                String::from_utf8_lossy(scratch)
            ));
        }
        pending.fields.push((name, hash));
    }
}

/// 計算 db 相對 baseline 的 ops 與待套用 delta。
/// 回傳 (ops, 變更的 chat id, pending)；pending 必須在落盤成功後
/// 才 apply（build_ops=false 的 baseline 建立路徑直接 apply）。
pub(super) fn compute_diff(
    db: &Db,
    baseline: &mut Baseline,
    build_ops: bool,
) -> (Vec<String>, Vec<String>, PendingBaseline) {
    let mut ops: Vec<String> = Vec::new();
    let mut pending = PendingBaseline::default();
    let mut changed_chats: Vec<String> = Vec::new();
    let mut sink: Vec<String> = Vec::new();
    let mut scratch = std::mem::take(&mut baseline.scratch);
    let mut scratch_fps = std::mem::take(&mut baseline.scratch_fps);
    let mut scratch_ids = std::mem::take(&mut baseline.scratch_ids);
    diff_chats(&db.chats, baseline, &mut ops, &mut pending, &mut changed_chats,
        build_ops, &mut scratch, &mut scratch_fps, &mut scratch_ids);
    macro_rules! coll {
        ($name:literal, $items:expr) => {
            diff_coll($name, $items, |x| x.id.as_str(), baseline, &mut ops,
                &mut pending, &mut sink, build_ops, &mut scratch)
        };
    }
    coll!("goals", &db.goals);
    coll!("tracking", &db.tracking);
    coll!("schedules", &db.schedules);
    coll!("feed", &db.feed);
    coll!("ideas", &db.ideas);
    coll!("inbox", &db.inbox);
    coll!("subagents", &db.subagents);
    macro_rules! field {
        ($name:literal, $value:expr) => {
            diff_field($name, $value, baseline, &mut ops, &mut pending,
                build_ops, &mut scratch)
        };
    }
    field!("config", &db.config);
    field!("usageDays", &db.usage_days);
    field!("routes", &db.routes);
    field!("connectors", &db.connectors);
    field!("pinnedFiles", &db.pinned_files);
    field!("trash", &db.trash);
    field!("permissions", &db.permissions);
    field!("taste", &db.taste);
    field!("activity", &db.activity);
    field!("patrolSnapshot", &db.patrol_snapshot);
    field!("patrolDay", &db.patrol_day);
    field!("patrolCount", &db.patrol_count);
    field!("quietReviewDay", &db.quiet_review_day);
    field!("quietReviewCount", &db.quiet_review_count);
    field!("lastQuietReviewAt", &db.last_quiet_review_at);
    field!("proactiveDay", &db.proactive_day);
    field!("proactiveCounts", &db.proactive_counts);
    field!("reminders", &db.reminders);
    field!("reminderLastScanAt", &db.reminder_last_scan_at);
    field!("approvalHistory", &db.approval_history);
    field!("alwaysAllow", &db.always_allow);
    field!("claims", &db.claims);
    // v0.20.1 Network 連線/邀請必須進 journal，否則重啟遺失
    field!("connections", &db.connections);
    field!("networkInvites", &db.network_invites);
    baseline.scratch = scratch;
    baseline.scratch_fps = scratch_fps;
    baseline.scratch_ids = scratch_ids;
    (ops, changed_chats, pending)
}
