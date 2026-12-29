//! v0.24.9 修復：Library「在對話中討論」送出後對話頂部殘留
//! 「上次送出未確認」。
//! 根因：sendText 樂觀訊息只有 id=tmpId、缺 clientId，renderMessages
//! 當下 resumeInfo 以 clientId 比對 pending 落空，誤判未確認畫出卡片；
//! POST 成功只刪 pending 不重繪、SSE done 只 append 回覆，卡片殘留。
//! 驗證：pending 判定純邏輯抽出 node 真跑（無 node 跳過並明示）；
//! 送出/清除接線以原始碼守衛斷言；真瀏覽器手感待實機驗證。
use std::path::PathBuf;

use meowse::util;

fn read(rel: &str) -> String {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(root.join(rel)).unwrap_or_else(|e| panic!("讀不到 {rel}：{e}"))
}

#[test]
fn v249_pending_send_state_node() {
    let src = read("assets/js/04-chat.js");
    let logic = src
        .split("/*pending-send-start*/")
        .nth(1)
        .and_then(|s| s.split("/*pending-send-end*/").next())
        .expect("04-chat.js 應有 pending-send 純邏輯區段（可抽出真跑）");
    let harness = format!(
        r#"let storeData={{}};
const store={{get:k=>storeData[k]??null,set:(k,v)=>{{storeData[k]=v}},
  remove:k=>{{delete storeData[k]}}}};
{logic}
const assert=(c,m)=>{{if(!c)throw new Error(m)}};
const pending={{chatId:"c1",text:"我們來討論這個檔案：x.md",clientMsgId:"tmp1",ts:1}};
// 1. Library 討論送出中：樂觀訊息已在對話（id+clientId=tmpId）-> 已確認，不跳卡
assert(pendingSendState(pending,"c1",
  [{{id:"tmp1",clientId:"tmp1",role:"user"}}])==="confirmed",
  "樂觀訊息在場應判 confirmed");
// 2. 重整後伺服器訊息帶 clientId -> 已確認（pending 可自癒清除）
assert(pendingSendState(pending,"c1",
  [{{id:"m9",clientId:"tmp1",role:"user"}}])==="confirmed",
  "伺服器訊息 clientId 命中應判 confirmed");
// 3. 真斷線：訊息不在對話 -> 未確認，卡片照跳（不可把提示藏掉）
assert(pendingSendState(pending,"c1",[])==="unconfirmed",
  "訊息不在場應判 unconfirmed");
assert(pendingSendState(pending,"c1",
  [{{id:"m1",clientId:"other",role:"user"}}])==="unconfirmed",
  "別的訊息不可誤判 confirmed");
// 4. pending 屬於別的對話 / 無 pending -> 不干擾目前對話
assert(pendingSendState(pending,"c2",[])==="none","別對話 pending 應判 none");
assert(pendingSendState(null,"c1",[])==="none","無 pending 應判 none");
// 5. clearPendingSend 只清自己的鍵：並行送出不可互刪對方 pending
store.set("meowse-pending-send",JSON.stringify(pending));
clearPendingSend("tmp-other");
assert(readPendingSend()&&readPendingSend().clientMsgId==="tmp1",
  "清別人的鍵不可刪掉目前 pending");
clearPendingSend("tmp1");
assert(readPendingSend()===null,"清自己的鍵應移除 pending");
console.log("v249 pending-send state OK");
"#
    );
    let dir = std::env::temp_dir().join(format!("meowse-v249-{}", util::new_id("t")));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("pending-send-check.js");
    std::fs::write(&file, harness).unwrap();
    match std::process::Command::new("node").arg(&file).output() {
        Ok(out) => {
            let stdout = String::from_utf8_lossy(&out.stdout);
            let stderr = String::from_utf8_lossy(&out.stderr);
            assert!(
                out.status.success() && stdout.contains("v249 pending-send state OK"),
                "node 情境失敗：stdout={stdout} stderr={stderr}"
            );
        }
        Err(e) => eprintln!("node 不可用，跳過 pending 判定真跑驗證：{e}"),
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn v249_send_wiring_guards() {
    let composer = read("assets/js/05-composer.js");
    // 樂觀訊息必須帶 clientId，否則 renderMessages 當下誤判未確認
    assert!(
        composer.contains("clientId:tmpId"),
        "sendText 樂觀訊息應帶 clientId:tmpId"
    );
    // 送出確認/確定失敗只清自己的 pending 鍵，不無條件刪
    assert!(
        composer.contains("clearPendingSend(tmpId)"),
        "sendText 應以 clearPendingSend(tmpId) 清自己的 pending"
    );
    assert!(
        !composer.contains("store.remove(\"meowse-pending-send\")"),
        "composer 不可無條件刪 pending（並行送出會互刪）"
    );
    let chat = read("assets/js/04-chat.js");
    // resumeInfo 走共用判定；已確認的 stale pending 自癒清除
    assert!(chat.contains("pendingSendState(pending,state.chatId,state.chat.messages)"));
    assert!(chat.contains("clearPendingSend(pending.clientMsgId)"));
    // 略過卡片只清屬於目前對話的 pending，不刪別對話的
    assert!(
        chat.contains("pending.chatId===state.chatId"),
        "略過 resume 卡只應清目前對話的 pending"
    );
    // Library 三個「在對話中討論」入口都走 newChat -> sendText 共用路徑
    let lib = read("assets/js/07-library.js");
    assert_eq!(lib.matches("newChat(\"討論檔案\"").count(), 3);
}
