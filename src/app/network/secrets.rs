//! Phase5：自 network.rs 逐字搬移（行為不變）。
#[allow(unused_imports)]
use crate::app::*;

impl App {
    /// 連線密鑰在 vault 的條目名（確定性；hash 後綴防 sanitized 碰撞）
    pub(crate) fn network_vault_entry_name(conn_id: &str) -> String {
        let clean: String = conn_id.chars()
            .map(|c| if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') { c } else { '-' })
            .take(40).collect();
        let hash = crate::v09::sha256_hex(conn_id.as_bytes());
        format!("network-{}-{}", clean.trim_matches('-'), &hash[..8])
    }

    /// 把一筆連線密鑰寫入 vault（需已解鎖）。先寫克隆再落盤，落盤成功
    /// 才換記憶體——失敗時記憶體與磁碟都不變，呼叫端可安全保留明文。
    pub(crate) fn vault_store_network_secret(&self, conn_id: &str, value: &str) -> Result<String, String> {
        let name = Self::network_vault_entry_name(conn_id);
        let mut vault = self.vault.lock_recover();
        let (pass, data) = vault.as_mut().ok_or_else(|| {
            if crate::v12::vault_exists(&self.home) {
                "憑證庫未解鎖".to_string()
            } else {
                "憑證庫尚未建立".to_string()
            }
        })?;
        let mut next = data.clone();
        next.upsert(&name, "network", value, "allow")?;
        crate::v12::vault_save(&self.home, pass, &next)?;
        *data = next;
        Ok(format!("vault:{}", name))
    }

    /// 移除連線在 vault 的密鑰條目（斷線/被新連線取代時）。
    /// 回傳是否已移除（vault 未解鎖時回 false，條目留待解鎖後手動清）。
    pub(crate) fn vault_remove_network_secret(&self, conn_id: &str) -> bool {
        let name = Self::network_vault_entry_name(conn_id);
        let mut vault = self.vault.lock_recover();
        let Some((pass, data)) = vault.as_mut() else { return false };
        if data.get(&name).is_none() { return true; }
        let mut next = data.clone();
        next.remove(&name);
        match crate::v12::vault_save(&self.home, pass, &next) {
            Ok(()) => { *data = next; true }
            Err(_) => false,
        }
    }

    /// 新連線落盤前決定密鑰存放：vault 可用→只留 secretRef；
    /// 不可用→明文暫留 + 誠實標示（不假裝已加密）。
    pub(crate) fn apply_network_secret_storage(&self, conn: &mut Value, value: &str) {
        let conn_id = conn["id"].as_str().unwrap_or("").to_string();
        match self.vault_store_network_secret(&conn_id, value) {
            Ok(reference) => {
                if let Some(obj) = conn.as_object_mut() { obj.remove("secret"); }
                conn["secretRef"] = json!(reference);
                conn["secretStorage"] = json!("vault");
                if let Some(obj) = conn.as_object_mut() { obj.remove("secretStorageNote"); }
            }
            Err(e) => {
                conn["secret"] = json!(value);
                conn["secretStorage"] = json!("plaintext-pending-vault");
                conn["secretStorageNote"] = json!(format!(
                    "共享密鑰暫以明文存於本機 data.json（{}）；建立/解鎖憑證庫後自動遷移加密。請保護資料目錄權限。", e));
            }
        }
    }

    /// 簽章/驗證讀密鑰：優先 vault secretRef；舊資料明文 secret 相容；
    /// 兩者皆無或 vault 未解鎖/條目遺失→誠實 Err（不以空字串簽章）。
    pub(crate) fn network_secret_for(&self, conn: &Value) -> Result<String, String> {
        if let Some(reference) = conn["secretRef"].as_str().filter(|s| !s.is_empty()) {
            let name = reference.strip_prefix("vault:").unwrap_or(reference);
            let vault = self.vault.lock_recover();
            return match vault.as_ref() {
                Some((_, data)) => data.get(name).map(|e| e.value.clone())
                    .ok_or_else(|| format!(
                        "憑證庫缺少此連線的密鑰條目「{}」（可能已刪除或還原自其他機器），請刪除連線重新配對", name)),
                None => Err(if crate::v12::vault_exists(&self.home) {
                    "憑證庫未解鎖，無法使用連線密鑰（設定＞資料＞憑證庫解鎖後重試）".into()
                } else {
                    "憑證庫不存在但連線引用了 vault 密鑰，請刪除連線重新配對".into()
                }),
            };
        }
        match conn["secret"].as_str().filter(|s| !s.is_empty()) {
            Some(v) => Ok(v.to_string()),
            None => Err("此連線沒有可用密鑰（備份還原不含密鑰），請刪除連線重新配對".into()),
        }
    }

    /// 舊明文密鑰遷移：啟動（keychain 自動解鎖後）、vault 建立/解鎖、
    /// 備份還原後呼叫。vault 不可用→只標 pending 不動明文；
    /// 可用→整批寫 vault 成功後才清明文 + compaction 截斷 journal。
    pub(crate) fn migrate_network_secrets(&self) -> Value {
        let pending: Vec<(String, String)> = {
            let store = self.store.lock_recover();
            store.db.connections.iter().filter_map(|c| {
                let v = c["secret"].as_str().filter(|s| !s.is_empty())?;
                Some((c["id"].as_str().unwrap_or("").to_string(), v.to_string()))
            }).collect()
        };
        if pending.is_empty() {
            return json!({"migrated": 0, "pending": 0, "journalPurged": true});
        }
        // 整批寫入 vault（克隆→落盤→換記憶體；任一步失敗整批不遷移）
        let batch: Result<Vec<(String, String)>, String> = (|| {
            let mut vault = self.vault.lock_recover();
            let (pass, data) = vault.as_mut().ok_or_else(|| {
                if crate::v12::vault_exists(&self.home) {
                    "憑證庫未解鎖".to_string()
                } else {
                    "憑證庫尚未建立".to_string()
                }
            })?;
            let mut next = data.clone();
            let mut refs = Vec::new();
            for (conn_id, value) in &pending {
                let name = Self::network_vault_entry_name(conn_id);
                next.upsert(&name, "network", value, "allow")?;
                refs.push((conn_id.clone(), format!("vault:{}", name)));
            }
            crate::v12::vault_save(&self.home, pass, &next)?;
            *data = next;
            Ok(refs)
        })();
        match batch {
            Ok(refs) => {
                let mut store = self.store.lock_recover();
                for (conn_id, reference) in &refs {
                    if let Some(c) = store.db.connections.iter_mut()
                        .find(|c| c["id"].as_str() == Some(conn_id.as_str())) {
                        if let Some(obj) = c.as_object_mut() {
                            obj.remove("secret");
                            obj.remove("secretStorageNote");
                        }
                        c["secretRef"] = json!(reference);
                        c["secretStorage"] = json!("vault");
                    }
                }
                store.log_activity("network", &format!(
                    "已把 {} 條連線共享密鑰遷移進加密憑證庫，data.json 明文已清除", refs.len()));
                let save_ok = store.try_save().is_ok();
                // 強制 compaction：截斷含舊明文的 journal 歷史行
                let purged = save_ok && store.try_compact().is_ok();
                json!({"migrated": refs.len(), "pending": 0, "journalPurged": purged,
                       "note": if purged { "明文已清除（含 journal 歷史行）" }
                               else { "密鑰已進憑證庫、data.json 明文已清除，但 journal 截斷失敗，舊明文可能殘留在 data.journal.jsonl，請檢查磁碟後重啟再試" }})
            }
            Err(e) => {
                // 失敗保留明文並誠實標示（只補標記，不動密鑰本身）
                let mut store = self.store.lock_recover();
                let mut changed = false;
                for c in store.db.connections.iter_mut() {
                    if c["secret"].as_str().map(|s| !s.is_empty()).unwrap_or(false)
                        && c["secretStorage"].as_str() != Some("plaintext-pending-vault") {
                        c["secretStorage"] = json!("plaintext-pending-vault");
                        c["secretStorageNote"] = json!(format!(
                            "共享密鑰暫以明文存於本機 data.json（{}）；建立/解鎖憑證庫後自動遷移加密。請保護資料目錄權限。", e));
                        changed = true;
                    }
                }
                if changed { store.save(); }
                json!({"migrated": 0, "pending": pending.len(), "journalPurged": false,
                       "note": format!("密鑰遷移未執行（{}），明文保留並已標示", e)})
            }
        }
    }

}
