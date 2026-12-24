# formal v0.23.1 草稿（子任務 B，供 coordinator 整合，勿直接當定版）

2026-12-24 實跑證據：三個原本缺的工具全部取得並真跑通過，
工具都裝在 repo 外（`/tmp/formal-tools/`、`~/.elan/`），不進 repo、
不進 binary、不新增執行期依賴。整合入口：`python3 tools/formal_check.py --strict`
（7 層全 PASS，約 11 秒；缺工具時標 SKIP＋安裝指令，`--strict` 時
SKIP 算失敗——兩種模式都已實測）。

## 每工具實際結果

| 工具 | 版本/取得方式 | 跑了沒 | 結果 |
|---|---|---|---|
| TLC | Temurin JRE 21.0.13.1（Adoptium tarball）＋tla2tools 2.0 2026-12-24（TLA+ 官方 release jar） | ✅ 真跑兩規格 | NetworkShare：No error，58 distinct states（depth 12）；TurnLifecycle：No error，12 distinct states（depth 6）。與 Python BFS 鏡像狀態數完全一致，鏡像未漂移 |
| Lean | elan＋Lean 4.37.1 stable（`~/.elan`） | ✅ 真跑三檔 | `formal/lean/QueueFairness.lean`（FIFO 不插隊/有界等待）、`StateMachineSafety.lean`（turn 可達不變量歸納證明、分享閘門窮舉、邀請一次性）、`VirtualWindow.lean`（窗口不重疊、clamp 冪等＝不閃爍）全過；無 sorry/admit，`#print axioms` 僅 propext/Classical.choice |
| Z3 | pip z3-solver 5.5.0（venv `/tmp/formal-tools/venv`） | ✅ 真跑 | `formal/z3/check_constraints.py` 17/17 符合預期（13 unsat 定理＋4 sat sanity）：先問未核准不送、封鎖優先、deny 蓋 allow、邀請一次性、排程不重疊/最小間隔、速率上限 60、兩狀態機單步不變量保持。`share_gate.smt2` 另驗 unsat |

Z3 首跑抓到兩個真建模缺口（已修並留註解）：速率檢查需 `count ≤ 60`
不變量前提；NetworkShare 單步歸納需加強不變量 `pending → sent < 2`
（TLC 靠可達性排除的狀態，歸納法必須明寫）。這證明檢查不是空轉。

## 勾選建議（給 verification 報告整合）

- TLA+：◐ → **✅**（規格＋TLC 真跑通過；原「⬜ TLC 未跑」子項消除）
- Lean：⬜ → **✅**（證明檔存在、真跑通過、無 sorry）
- Z3：⬜ → **✅**（約束檢查存在、真跑 17/17）
- 若照此更新，總數由「26 項：✅14、◐9、⬜3」變為
  **✅17、◐8、⬜1**（剩容器 sandbox；clippy/CI 生效仍屬 ◐ 內子項）。

保留 ◐ 的唯一理由（coordinator 判斷）：形式化工具不在 CI gate 內
（workflow 未生效＋公司離線裝不了 Java/Lean/Z3），目前是「有工具的
機器一鍵全跑」的證據、不是每次 commit 自動把關。若清單的 ✅ 標準
含 CI 自動化，這三項應維持 ◐ 並註明「工具已真跑、未進 CI」；
若標準是「方法已落地且有實跑證據」，三項都可 ✅。子任務建議後者，
同時在報告留一句未進 CI 的誠實註記（formal/README 已寫）。

## 誠實邊界（整合時勿刪）

- 模型/證明與 Rust 實作無自動 refinement 證明，對應靠文件＋review；
  改狀態機須同步 `.tla`、`check_models.py`、Lean、Z3 四處。
- VirtualWindow 是窗口算術模型，不是對渲染程式碼的證明。
- 多 peer/多對話併發、密鑰簽章、vault、限流實作未形式化。
- Coq 未用（Lean 已覆蓋證明路線）。
- 公司離線機器跑不了 TLC/Lean/Z3 是事實；`formal_check.py` 在那種
  機器只跑 BFS 鏡像、其餘 SKIP，不可講成全過。
