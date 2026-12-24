# formal/ — 狀態機規格與模型檢查（v0.23 驗證層 4）

兩個 TLA+ 規格，抽象自實際實作（不是另發明一套行為）：

| 規格 | 對應實作 | 守的不變量（節錄） |
|---|---|---|
| `NetworkShare.tla` | `src/app.rs` 邀請建立/hello/接受、分享 `rule=ask` 閘門 | ask 未核准永不送出；pending 分享必在已連線；已連線必消耗過邀請碼；封鎖後無 pending |
| `TurnLifecycle.tla` | `src/store.rs` `Chat.turn_state`、`src/app.rs` 冪等送出/中斷回復 | 重送同 `client_id` 不新增訊息；running/interrupted 必有訊息；佇列只存在於 running |

## 怎麼檢查

### A. 本機替代證據（已實跑，免安裝）

```sh
python3 formal/check_models.py
```

純 stdlib BFS：探索全部可達狀態、逐狀態驗與 `.cfg` 相同的不變量，
並交叉核對 `.tla`/`.cfg` 的不變量名稱一致（防規格與檢查器漂移）。
**誠實邊界：它檢查的是 Python 鏡像模型，不解析 `.tla` 文字本身；
改 `.tla` 必須同步改 `check_models.py`，反之亦然。**

### B. 權威檢查：TLC（需 Java + tla2tools.jar，本機未跑）

本機（公司/開發 VM）沒有 Java/TLC，**TLC 尚未實際執行過**，不要把 A
講成 TLC 已通過。有 Java 的機器上：

```sh
# 下載 tla2tools.jar（TLA+ 官方 release），放 formal/ 或任意路徑
java -jar tla2tools.jar -config formal/NetworkShare.cfg formal/NetworkShare.tla
java -jar tla2tools.jar -config formal/TurnLifecycle.cfg formal/TurnLifecycle.tla
```

兩份 `.cfg` 都關閉 deadlock 檢查（模型有意允許停在 idle/none 等靜止態），
只驗 safety 不變量；liveness（例如「pending 最終被處理」）未建模，
因為實作上那是主人決策、不是系統保證。

## 沒涵蓋的（誠實缺口）

- Lean / Z3 / Coq：未使用、未跑。本層只有 TLA+ 規格 + Python BFS 鏡像。
- 密鑰簽章、vault 加密、hello 限流、邀請碼雜湊比對：不在狀態機抽象內，
  靠既有整合測試（`tests/v19.rs`、`tests/v224_network.rs` 等）守。
- 多 peer、多對話併發交錯：模型是單 peer/單對話；併發競態（例如兩個
  hello 同時消耗同一邀請碼）靠實作的兩階段握鎖 + 整合測試，未形式化。
- 規格與 Rust 實作之間沒有自動精化（refinement）證明；對應關係靠上表
  與 code review 維護，改實作狀態機時要回來改規格（見根目錄 `AGENTS.md`）。
