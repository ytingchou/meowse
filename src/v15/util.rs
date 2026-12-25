// Phase3 拆分：自 src/v15.rs 機械搬移，行為不變。
#[allow(unused_imports)]
use super::*;


/// kill_tree / cleanup_orphans 未指定寬限時的預設值。
pub(super) const DEFAULT_KILL_GRACE: Duration = Duration::from_secs(3);


pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}


// ============================================================ 共用小工具

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);


/// 原子寫入（暫存名含 pid + 序號，同程序多執行緒不互撞，修 S-9 形狀）：
/// 同目錄暫存檔寫滿 + sync 後 rename 蓋過去，讀者只會看到舊的或新的完整檔。
pub(super) fn atomic_write_unique(path: &Path, data: &[u8]) -> io::Result<()> {
    let parent = path.parent().filter(|p| !p.as_os_str().is_empty());
    if let Some(parent) = parent {
        effects::ensure_dir_all(parent)?;
    }
    let file_name = path
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "path has no file name"))?
        .to_string_lossy()
        .into_owned();
    let n = TMP_COUNTER.fetch_add(1, Ordering::SeqCst);
    let tmp_name = format!(".{}.tmp{}-{}", file_name, effects::process_id(), n);
    let tmp = match parent {
        Some(parent) => parent.join(tmp_name),
        None => PathBuf::from(tmp_name),
    };
    let write_tmp = (|| -> io::Result<()> {
        let mut f = effects::create_file(&tmp)?;
        f.write_all(data)?;
        f.sync_all()?;
        Ok(())
    })();
    if let Err(e) = write_tmp {
        let _ = effects::delete_file(&tmp);
        return Err(e);
    }
    let renamed = effects::move_path(&tmp, path).or_else(|_| {
        // 部分 Windows 情境 rename 蓋不過去（目標被開啟中）：移除再 rename。
        // 這有短暫缺檔窗，heartbeat 讀者會判 Missing 一次，下一拍即恢復。
        let _ = effects::delete_file(path);
        effects::move_path(&tmp, path)
    });
    if renamed.is_err() {
        let _ = effects::delete_file(&tmp);
    }
    renamed
}


/// key=value 每行一組的寬鬆解析（未知欄位忽略，缺欄位由呼叫端給預設）。
pub(super) fn parse_kv(content: &str) -> Vec<(String, String)> {
    content
        .lines()
        .filter_map(|line| {
            let (k, v) = line.split_once('=')?;
            Some((k.trim().to_string(), v.trim().to_string()))
        })
        .collect()
}


fn kv_get<'a>(kv: &'a [(String, String)], key: &str) -> Option<&'a str> {
    kv.iter()
        .rev()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.as_str())
}


pub(super) fn kv_u64(kv: &[(String, String)], key: &str) -> u64 {
    kv_get(kv, key).and_then(|v| v.parse().ok()).unwrap_or(0)
}


pub(super) fn kv_i64(kv: &[(String, String)], key: &str) -> i64 {
    kv_get(kv, key).and_then(|v| v.parse().ok()).unwrap_or(0)
}
