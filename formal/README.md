# formal/ — 狀態機規格與形式化檢查（v0.23 驗證層 4，v0.23.1 補齊工具）

四條互相獨立的檢查路線，守同一組核心性質（先問後分享、封鎖優先、
邀請碼一次性、turn 佇列/冪等、排程不重疊）：

| 路線 | 檔案 | 守什麼 | 2026-12-24 實跑 |
|---|---|---|---|
| TLA+ / TLC | `NetworkShare.tla`、`TurnLifecycle.tla`＋.cfg | 全部可達狀態的 safety 不變量（各 6 條） | ✅ TLC 真跑通過（見下） |
| Python BFS 鏡像 | `check_models.py` | 同上（免安裝替代證據） | ✅ 58＋12 狀態全成立 |
| Lean 4 證明 | `lean/QueueFairness.lean`、`lean/StateMachineSafety.lean`、`lean/VirtualWindow.lean` | FIFO 公平/有界等待、turn 可達狀態不變量（歸納證明）、分享閘門、邀請一次性、虛擬化窗口不重疊/不閃爍 | ✅ lean 4.37.1 全過、無 sorry |
| Z3 約束 | `z3/check_constraints.py`、`z3/share_gate.smt2` | 先問/封鎖/權限優先/邀請/排程不重疊/速率上限＋兩狀態機單步不變量保持 | ✅ z3 5.5.0，17/17 符合預期 |

一鍵全跑（缺工具的層標 SKIP＋安裝指令，不假裝通過；`--strict`
時 SKIP 算失敗）：

```sh
python3 tools/formal_check.py            # 有什麼跑什麼
python3 tools/formal_check.py --strict   # 工具齊全的機器用
```

## 各路線細節

### TLA+ / TLC（權威檢查，2026-12-24 已真跑）

規格抽象自實際實作（`src/app.rs` 邀請/hello/接受、分享 `rule=ask`
閘門；`src/store.rs` `Chat.turn_state`、冪等送出/中斷回復），不是
另發明一套行為。兩份 `.cfg` 都關閉 deadlock 檢查（模型有意允許停在
idle/none 等靜止態），只驗 safety；liveness（例如「pending 最終被
處理」）未建模，因為實作上那是主人決策、不是系統保證。

2026-12-24 實跑結果（Temurin JRE 21.0.13.1＋tla2tools
2.0 2026-12-24，裝在 `/tmp/formal-tools/`，不進 repo）：

- `NetworkShare`：`Model checking completed. No error has been found.`
  254 states generated、**58 distinct states**、depth 12。
- `TurnLifecycle`：同上無錯誤，41 generated、**12 distinct states**、
  depth 6。
- distinct 狀態數與 Python BFS 鏡像完全一致（58/12），鏡像沒有漂移。

重跑（任何有 Java 的機器）：

```sh
# tla2tools.jar：TLA+ 官方 release 下載，放任意路徑
java -jar tla2tools.jar -config formal/NetworkShare.cfg formal/NetworkShare.tla
java -jar tla2tools.jar -config formal/TurnLifecycle.cfg formal/TurnLifecycle.tla
# 沒 Java 時（Linux x86_64）：Temurin JRE tarball 解到 /tmp/formal-tools/jre
#   https://api.adoptium.net/v3/binary/latest/21/ga/linux/x64/jre/hotspot/normal/eclipse
```

公司/離線機器沒有 Java 時，TLC 跑不了是事實，不要把 BFS 鏡像講成
TLC 已通過；`tools/formal_check.py` 會誠實標 SKIP。

### Python BFS 鏡像（免安裝）

```sh
python3 formal/check_models.py
```

純 stdlib BFS：探索全部可達狀態、逐狀態驗與 `.cfg` 相同的不變量，
並交叉核對 `.tla`/`.cfg` 的不變量名稱一致（防規格與檢查器漂移）。
**誠實邊界：它檢查的是 Python 鏡像模型，不解析 `.tla` 文字本身；
改 `.tla` 必須同步改 `check_models.py`，反之亦然。**

### Lean 4 證明（2026-12-24 已真跑）

純 Lean core、無 Mathlib、無 `sorry`/`admit`（`#print axioms` 只剩
`propext`/`Classical.choice` 標準公理，無 `sorryAx`）：

- `lean/QueueFairness.lean`：enqueue 不插隊（head 不變）、FIFO 順序、
  位置 i 的元素 i 次 dequeue 後到 head（有界等待/不餓死）、
  dequeue 嚴格縮小佇列。
- `lean/StateMachineSafety.lean`：turn 轉移關係鏡像
  `TurnLifecycle.tla`，歸納證明每個可達狀態滿足不變量
  （queued→running、running/interrupted 必有訊息、idle 無佇列）；
  重送是 identity 轉移、訊息數不增。分享閘門 `canSend` 窮舉證明：
  ask 未核准永不送、封鎖永不送、能送必是 connected＋pending＋
  （非 ask 或已核准）；邀請碼只有 issued 能接受。
- `lean/VirtualWindow.lean`：窗口不越界、相鄰窗口不重疊、
  clamp 冪等（同捲動位置重繪窗口不動＝不閃爍）、合法 start 不被
  移動、clamp 後窗口完整落在清單內。**這是窗口算術的模型證明，
  不是對某份渲染程式碼的證明。**

```sh
lean formal/lean/QueueFairness.lean
lean formal/lean/StateMachineSafety.lean
lean formal/lean/VirtualWindow.lean
# 沒 lean 時：elan 安裝器（裝到 ~/.elan，不進 repo）
#   curl -sSf https://raw.githubusercontent.com/leanprover/elan/master/elan-init.sh | sh -s -- -y --default-toolchain leanprover/lean4:stable
```

### Z3 約束檢查（2026-12-24 已真跑）

定理型檢查一律斷言性質的否定、預期 `unsat`（無反例）；另有 sanity
檢查預期 `sat`，確保 unsat 不是假設自相矛盾造成的空真。含兩狀態機
的單步不變量保持 `Inv(s) ∧ Next(s,s') → Inv(s')`（與 TLC 全探索、
Lean 歸納三路互證）。其中 NetworkShare 單步歸納需要加強不變量
`pending → sent < 2`（RequestShare 的前置條件；TLC 靠可達性排除
`sent=2` 又 pending 的狀態，單步歸納必須明寫）——這是 Z3 第一次
跑就抓到的真建模缺口，已寫進檢查與註解。

2026-12-24 實跑：z3-solver 5.5.0，**17/17 符合預期**
（13 unsat＋4 sat sanity）。`z3/share_gate.smt2` 是閘門檢查的
SMT-LIB 版（`z3 formal/z3/share_gate.smt2` 預期 `unsat`，已用
z3-solver 的 parser 驗證為 unsat；權威清單是 Python 版）。

```sh
python3 -m venv /tmp/formal-tools/venv
/tmp/formal-tools/venv/bin/pip install z3-solver
/tmp/formal-tools/venv/bin/python formal/z3/check_constraints.py
```

z3-solver 只是驗證工具，**不是 Meowse 的執行期依賴**，不進 binary、
不進 Cargo.lock；沒裝時腳本 exit 2 明說 SKIP，不算通過。

## 沒涵蓋的（誠實缺口）

- 規格/證明與 Rust 實作之間沒有自動精化（refinement）證明；對應
  關係靠本表與 code review 維護，改實作狀態機時要同步改
  `.tla`＋`check_models.py`＋Lean/Z3 模型（見根目錄 `AGENTS.md`）。
- 密鑰簽章、vault 加密、hello 限流實作、邀請碼雜湊比對：不在
  狀態機抽象內（Z3 的速率上限只是計數器算術模型），靠既有整合
  測試守。
- 多 peer、多對話併發交錯：模型是單 peer/單對話；併發競態（例如
  兩個 hello 同時消耗同一邀請碼）靠實作的兩階段握鎖＋整合測試，
  未形式化。
- 工具不在 CI 內：CI workflow 尚未生效（需 repo 擁有者手動貼上），
  且公司離線環境裝不了 Java/Lean/Z3；形式化層目前是「有工具的
  機器上 `tools/formal_check.py --strict` 全跑」的證據，不是
  每次 commit 的 gate。
- Coq 未使用（Lean 已覆蓋證明路線，不重複投資）。
