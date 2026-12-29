//! 主對話 ⋯ menu 只留適用項目：主對話不需釘選/封存/刪除，
//! menu 只顯示「重新命名」；side chat 保留完整項目。
//! 驗證方式：chatMenuItems 純函式自 assets/js/03-nav-chat.js 標記區段
//! 抽出，用 node 真跑（無 node 時跳過並明示，同 v247 先例）；
//! 清單釘選圖示不顯示在主對話以原始碼守衛斷言。
use std::path::PathBuf;
use std::process::Command;

fn read(rel: &str) -> String {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(rel);
    std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("讀不到 {rel}：{e}"))
}

#[test]
fn main_chat_menu_only_applicable_items() {
    let src = read("assets/js/03-nav-chat.js");
    let func = src
        .split("/*chat-menu-start*/")
        .nth(1)
        .and_then(|s| s.split("/*chat-menu-end*/").next())
        .expect("03-nav-chat.js 應有 chat-menu 純函式區段（可抽出真跑）");
    let harness = format!(
        r#"{func}
const assert=(c,m)=>{{if(!c)throw new Error(m)}};
const labels=c=>chatMenuItems(c).map(it=>it==="---"?"---":it.label);
// 主對話：只剩重新命名，不出現釘選/封存/刪除/設為主對話
const main=labels({{id:"m",title:"主對話",isMain:true,pinned:true,archived:false}});
assert(JSON.stringify(main)===JSON.stringify(["重新命名"]),
  "主對話 menu 應只有重新命名，實際："+JSON.stringify(main));
// side chat：完整項目保留
const side=labels({{id:"s",title:"side",isMain:false,pinned:false,archived:false}});
assert(JSON.stringify(side)===JSON.stringify(
  ["釘選","重新命名","設為主對話","封存","---","刪除"]),
  "side chat menu 應保留完整項目，實際："+JSON.stringify(side));
// 已釘選/已封存的 side chat：切換文案正確
const side2=labels({{id:"s2",title:"side2",isMain:false,pinned:true,archived:true}});
assert(side2[0]==="取消釘選"&&side2[3]==="取消封存",
  "side chat 切換文案錯誤："+JSON.stringify(side2));
console.log("main-chat-menu ok");
"#
    );
    match Command::new("node").arg("-e").arg(&harness).output() {
        Ok(out) => {
            assert!(
                out.status.success(),
                "node 情境失敗：{}",
                String::from_utf8_lossy(&out.stderr)
            );
            assert!(String::from_utf8_lossy(&out.stdout).contains("main-chat-menu ok"));
        }
        Err(e) => eprintln!("略過 node 情境（無 node）：{e}"),
    }
    // 舊資料主對話即使 pinned=true，清單也不顯示釘選圖示（主對話固定在最上區）
    assert!(
        src.contains("c.pinned&&!c.isMain?icon(\"pin\",12)"),
        "主對話不應顯示釘選圖示"
    );
}
