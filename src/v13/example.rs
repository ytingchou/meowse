// Phase3 拆分：自 src/v13.rs 機械搬移，行為不變。
#[allow(unused_imports)]
use super::*;


pub(crate) fn example_manifest() -> Value {
    json!({
        "version": 1,
        "tables": [{
            "name": "expenses",
            "columns": [
                {"name": "id", "type": "integer", "primaryKey": true, "autoIncrement": true},
                {"name": "item", "type": "text", "required": true, "maxLength": 80},
                {"name": "amount", "type": "real", "required": true, "min": 0},
                {"name": "category", "type": "text", "required": false, "maxLength": 40, "default": "一般"},
                {"name": "created_at", "type": "text", "required": false}
            ]
        }],
        "actions": [
            {"name": "add_expense", "kind": "insert", "table": "expenses",
             "params": [
                {"name": "item", "type": "text", "required": true, "maxLength": 80},
                {"name": "amount", "type": "real", "required": true, "min": 0},
                {"name": "category", "type": "text", "required": false, "maxLength": 40}
             ]},
            {"name": "list_expenses", "kind": "query", "table": "expenses",
             "orderBy": "id desc", "limit": 100, "params": []},
            {"name": "expense_total", "kind": "query",
             "sql": "SELECT COUNT(*) AS count, COALESCE(SUM(amount), 0) AS total FROM expenses",
             "params": []},
            {"name": "delete_expense", "kind": "delete", "table": "expenses",
             "params": [{"name": "id", "type": "integer", "required": true}]}
        ]
    })
}


pub(crate) fn example_space_html() -> &'static str {
    r#"<!DOCTYPE html>
<html lang="zh-Hant"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>記帳範例</title>
<style>
body{font-family:system-ui,-apple-system,"Segoe UI",sans-serif;margin:0;padding:20px;background:#fafafa;color:#1a1a1a}
h1{font-size:20px;margin:0 0 4px}.sub{color:#666;font-size:13px;margin-bottom:16px}
.card{background:#fff;border:1px solid #e5e5e5;border-radius:12px;padding:16px;margin-bottom:14px}
.row{display:flex;gap:8px;flex-wrap:wrap}input{padding:8px 10px;border:1px solid #ccc;border-radius:8px;font-size:14px}
button{padding:8px 16px;border:0;border-radius:8px;background:#1a1a1a;color:#fff;cursor:pointer;font-size:14px}
table{width:100%;border-collapse:collapse;font-size:14px}td,th{text-align:left;padding:7px 4px;border-bottom:1px solid #eee}
.total{font-size:22px;font-weight:650}.err{color:#b3261e;font-size:13px;min-height:18px}
</style></head><body>
<h1>記帳範例</h1>
<div class="sub">Space 資料層範例：資料存在這個 space 專屬的 SQLite（data.db），agent 也能用 meowse_space_records_query 讀寫同一份資料。</div>
<div class="card"><div class="total" id="total">—</div><div class="sub" id="count"></div></div>
<div class="card"><div class="row">
<input id="item" placeholder="項目（如 午餐）" maxlength="80">
<input id="amount" placeholder="金額" type="number" min="0" step="any" style="width:110px">
<input id="category" placeholder="分類" maxlength="40" style="width:110px">
<button id="add">新增</button></div><div class="err" id="err"></div></div>
<div class="card"><table><thead><tr><th>項目</th><th>分類</th><th>金額</th><th></th></tr></thead>
<tbody id="rows"></tbody></table></div>
<script>
let seq = 0; const pending = {};
function call(action, params) {
  return new Promise((resolve, reject) => {
    const id = "req-" + (++seq);
    pending[id] = { resolve, reject };
    try {
      parent.postMessage({ meowse: "space-action", id, action, params: params || {} }, "*");
    } catch (e) {
      delete pending[id];
      reject(new Error("無法連到 Meowse，請回 Meowse 的 Library 裡開啟這個 Space"));
      return;
    }
    setTimeout(() => { if (pending[id]) { delete pending[id]; reject(new Error("無法連到 Meowse，請回 Meowse 的 Library 裡開啟這個 Space")); } }, 15000);
  });
}
addEventListener("message", (e) => {
  const d = e.data || {};
  if (d.meowse !== "space-action-result" || !pending[d.id]) return;
  const p = pending[d.id]; delete pending[d.id];
  if (d.ok) p.resolve(d.result); else p.reject(new Error(d.error || "失敗"));
});
const esc = (s) => String(s == null ? "" : s).replace(/[&<>"']/g, (c) => ({"&":"&amp;","<":"&lt;",">":"&gt;",'"':"&quot;","'":"&#39;"}[c]));
async function refresh() {
  try {
    const list = await call("list_expenses", {});
    const total = await call("expense_total", {});
    const t = (total.rows && total.rows[0]) || { count: 0, total: 0 };
    document.getElementById("total").textContent = "NT$ " + Number(t.total).toLocaleString();
    document.getElementById("count").textContent = "共 " + t.count + " 筆";
    document.getElementById("rows").innerHTML = (list.rows || []).map((r) =>
      "<tr><td>" + esc(r.item) + "</td><td>" + esc(r.category || "") + "</td><td>" +
      Number(r.amount).toLocaleString() + "</td>" +
      '<td><button data-del="' + r.id + '" style="background:#eee;color:#333;padding:4px 10px">刪除</button></td></tr>'
    ).join("") || '<tr><td colspan="4" style="color:#888">尚無紀錄，新增第一筆吧</td></tr>';
    document.querySelectorAll("[data-del]").forEach((b) => b.onclick = async () => {
      await call("delete_expense", { id: Number(b.dataset.del) }); refresh();
    });
    document.getElementById("err").textContent = "";
  } catch (err) {
    document.getElementById("err").textContent = parent === window
      ? "目前是新分頁開啟，沒有 Meowse bridge，資料無法讀寫、變更不會保存。請回 Meowse 的 Library 裡開啟這個 Space。"
      : "讀取失敗：" + err.message;
  }
}
document.getElementById("add").onclick = async () => {
  const item = document.getElementById("item").value.trim();
  const amount = Number(document.getElementById("amount").value);
  const category = document.getElementById("category").value.trim();
  if (!item || !(amount >= 0)) {
    document.getElementById("err").textContent = "請填項目與金額";
    return;
  }
  try {
    await call("add_expense", { item, amount, category: category || "一般" });
    document.getElementById("item").value = "";
    document.getElementById("amount").value = "";
    refresh();
  } catch (err) {
    document.getElementById("err").textContent = "新增失敗：" + err.message;
  }
};
refresh();
</script></body></html>
"#
}


/// 種子範例 space（已存在不覆寫；SQLite 不可用時誠實跳過不擋啟動）
pub fn ensure_example_space(home: &Path) -> Result<bool, String> {
    let html_path = home.join(EXAMPLE_SPACE_PATH);
    if effects::path_exists(&(html_path)) {
        return Ok(false);
    }
    // 先確認 SQLite 可用，不可用就不種半套（doctor 會報修法）
    sqlite_version()?;
    if let Some(parent) = html_path.parent() {
        effects::ensure_dir_all(parent).map_err(|e| e.to_string())?;
    }
    util::atomic_write(&html_path, example_space_html().as_bytes())
        .map_err(|e| e.to_string())?;
    apply_space_data(home, EXAMPLE_SPACE_PATH, &example_manifest())?;
    // 種子兩筆，讓使用者一打開就看到資料與統計
    let _ = records_create(home, EXAMPLE_SPACE_PATH, "expenses",
        &json!({"item": "範例：午餐", "amount": 120, "category": "飲食"}));
    let _ = records_create(home, EXAMPLE_SPACE_PATH, "expenses",
        &json!({"item": "範例：捷運", "amount": 30, "category": "交通"}));
    Ok(true)
}


/// 備份前 checkpoint 所有已知 .db（databases + space sidecars），
/// 讓單檔備份一致；回傳處理數量。
pub(crate) fn checkpoint_all(home: &Path) -> usize {
    let mut n = 0;
    let mut stack = vec![databases_dir(home), home.join("workspace/spaces")];
    while let Some(dir) = stack.pop() {
        if let Ok(rd) = effects::read_dir(&dir) {
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() {
                    stack.push(p);
                } else if p.extension().map(|x| x == "db").unwrap_or(false) {
                    checkpoint_file(&p);
                    n += 1;
                }
            }
        }
    }
    n
}
