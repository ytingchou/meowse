# Meowse 七層驗證清單（v0.23.0）

原則：每次糾正 agent，先問能不能變成一個可以重跑的檢查；寫不成，才加進 AGENTS.md。
本文件逐項勾選：✅ 已落地並實跑、◐ 部分落地/替代證據、⬜ 誠實缺口（未做或未跑）。

## 第 1 層 Codebase 形狀
- ✅ 型別讓非法狀態寫不出來：`src/http.rs` 新增 `BindAddr` enum（只有 AllInterfaces/Loopback 兩種合法狀態）與 `Port` newtype（NonZeroU16）；doctor 改用型別判讀不再比對字串。測試 `tests/v23_types.rs` 4 項。
- ◐ Deep module：盤點 19 模組約 45,035 行，app.rs 14,381 行（32%）為耦合中心；本版只盤點+邊界白名單鎖定現況，未做大拆分（避免大重構風險）。
- ◐ AST codemod：`tools/codemod_example.py` 為 regex codemod（無 TS AST parser、不加外部依賴），--check/--dry-run/--apply 冪等、--self-test 實跑 PASS。字串/註解內可能誤改，apply 前先 dry-run。
- ✅ 刪 dead code：未用常數 2、未讀欄位 1、多餘 mut 2；cargo check 警告 5→0。

## 第 2 層 靜態分析
- ✅ Type check：cargo check --all-targets 0 警告。
- ◐ 自訂 lint：repo 根 `clippy.toml`（disallowed macros/methods 只放 grep 實測零命中項）＋ lib/main `#![deny(...)]`。⬜ clippy 本體本機未安裝、未實測；CI 會裝並強制，門檻警告量待 CI 首跑確認。
- ✅ Import 邊界/依賴規則：`tools/check_boundaries.py` R1 模組邊白名單、R2 外部依賴根只准 std/serde/serde_json、R3 extensions env 白名單、R4 assets 禁 alert/prompt/eval、R5 src 禁 dbg/todo/unimplemented；--self-test 證明全抓得到，實跑 PASS。
- ✅ 密鑰形狀掃描：既有 secret_scan 持續零命中（含本版新檔）。

## 第 3 層 測試
- ✅ 整合/E2E 優先：既有 299 測試為主，本版新增皆整合層級。
- ✅ Property-based：`tests/v23_property.rs` 11 條（手寫 seeded RNG，無新依賴）。
- ◐ Fuzzing：`tests/v23_fuzz.rs` 6 target seeded 語料變異（含 HTTP 黑箱 socket）；⬜ 非 coverage-guided、無 shrinker、非長時間 soak。
- ◐ Mutation：`tools/mutation_spotcheck.py` 抽查 4 變異，首輪 3 caught/1 survived→補測後 4/4 caught；⬜ 非全域 mutation score。
- ◐ Contract：`tests/v23_contract.rs` 7 條（工具名不撞保留名、dispatch 對齊、extension 版本=Cargo 版本、Pi RPC 形狀、Network payload 兩端一致）；⬜ 多為字串層、Pi 真機 RPC 未驗。真發現：88 工具僅 11 個有 meowse_ 前綴，契約是「不撞保留名」。
- ✅ Differential：`tests/v23_differential.rs` 9 條（兩份 SHA-256、cron vs 暴力掃描、整批 vs 增量切塊等）。
- 真發現記錄：cron_next 只往後找 366 天，閏日排程在窗外回 None（測試明文斷言）。

## 第 4 層 形式化方法
- ◐ TLA+：`formal/NetworkShare.tla`、`formal/TurnLifecycle.tla`＋.cfg 已寫；⬜ TLC 未跑（本機無 Java/tla2tools）。替代證據：`formal/check_models.py` Python BFS 鏡像（58+12 狀態、各 6 不變量全成立），但不解析 .tla 文字，改規格須同步改檢查器。
- ⬜ Lean：未使用、未跑。
- ⬜ Z3：未使用、未跑。
- ✅ Design by contract：`tests/v23_invariants.rs` 7 條合約（Config 預設安全、Store roundtrip、fingerprint、safe_path、goal 循環、retention 等）。

## 第 5 層 Runtime
- ✅ Assertion/invariant：同上 v23_invariants＋既有 soak/continuity 檢查。
- ✅ Deterministic simulation：`tools/sim_replay.py` 固定 seed、1000 事件。
- ✅ Record & replay：JSONL 錄製、replay digest 比對、重錄 byte-identical、竄改偵測實跑通過。
- ◐ Canary：`docs/canary.zh-TW.md`＋`tools/canary_check.py` 本機四階段清單；⬜ 無 server 端 canary，MEOWSE_CANARY_STAGE app 不讀，只是清單慣例。

## 第 6 層 回饋迴路
- ◐ CI gate：`.github/workflows/verify.yml` 已寫（fmt/clippy -D warnings/test/secret_scan/boundaries/formal/sim/hermetic/canary，唯讀、無發版）；⬜ 未觸發、尚未生效，需 Yuting 手動貼上（Muse GitHub App 無 workflows 權限）。
- ✅ Hermetic build 檢查：`tools/check_hermetic.py`（Cargo.lock checksum、直接依賴 allowlist、offline metadata 實跑）。
- ◐ Sandbox：既有本機隔離（token/vault/邊界）＋檢查腳本；⬜ 無容器級 sandbox。
- ✅ 快速測試迴圈：`tools/verify_fast.sh` 實跑 ALL OK；`verify_fast.ps1` ASCII-only，⬜ 無 pwsh 本機驗證，Windows 待實機。

## 第 7 層 Rules/skills/prompt/review
- ✅ AGENTS.md 瘦身：根目錄新建精簡版，原則「糾正先變檢查」＋改哪裡跑哪條索引表，不寫長規則。
- ✅ Review 證據優先：本報告＋各工具輸出即證據，不看 diff 猜。

## 勾選統計
共 26 項：✅ 14、◐ 9、⬜ 3（Lean、Z3、容器 sandbox；另 TLC/clippy/CI 生效屬 ◐ 內的未跑子項）。
剩什麼：TLC 真跑、Lean/Z3、clippy 首跑、CI 貼上生效、coverage-guided fuzz、全域 mutation、app.rs 拆分、Windows verify_fast 實機。
