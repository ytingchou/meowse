# AGENTS.md — Meowse 工作守則（瘦身版）

## 唯一原則：糾正先變檢查

被糾正、抓到 bug、或發現「下次還會犯」時，先把它變成一條會 fail 的
自動檢查，再修本體。檢查放對層（下表），不要只寫進文件或記憶。
修完跑 `tools/verify_fast.sh`（Windows：`tools\verify_fast.ps1`）。

## 檢查清單索引（改哪裡、跑哪條）

| 改動 | 先跑 |
|---|---|
| 任何改動 | `tools/verify_fast.sh`（快速迴圈）；`--full` 加 clippy + 全測試 |
| 模組引用 / 新依賴 / extensions / assets | `python3 tools/check_boundaries.py` |
| 連線邀請、分享先問、turn 狀態機 | `python3 formal/check_models.py`，並同步 `formal/*.tla`（見 `formal/README.md`） |
| store 資料形狀 / 預設值 / 保留上限 | `cargo test --test v23_invariants`，新合約加進該檔 |
| 事件序列類 bug（重送、重啟、佇列） | `python3 tools/sim_replay.py`，用 seed 重現後再修 |
| 依賴 / Cargo.lock | `python3 tools/check_hermetic.py`（新依賴要審查 + 更新 allowlist） |
| 發版前 | `python3 tools/canary_check.py --strict` + `docs/canary.zh-TW.md` 分階段清單 |
| 任何文字檔 | `cargo test --test secret_scan`（密鑰零命中，連假值都不行） |

CI gate：`.github/workflows/verify.yml`（fmt/clippy/test/secret/boundaries
+ 上表 python 檢查，只讀、不發版）。**workflow 檔需 repo 擁有者手動貼上
才生效**（Muse GitHub App 無 workflows 權限）；貼上前 CI 不會跑。

## 硬邊界（不重述細節，細節在各檢查裡）

- 不新增外部依賴（現只有 serde/serde_json）；公司離線、單一免安裝執行檔。
- 測試與文件不含任何 credentials，連假的也不行；用 `$VAR` 或執行期組裝。
- Windows 腳本 ASCII-only；未在實機驗證的功能一律標「待驗」，不假裝完成。
- 改狀態機實作 = 同步改 `formal/` 規格與鏡像檢查器，缺一不可。
