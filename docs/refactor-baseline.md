# Meowse 重構基線（Phase 1 量測）

- commit：`6e72b8e`
- 工具：`python3 tools/complexity.py`（公式與權重見該檔 docstring）
- 範圍：`src/**/*.rs`、`assets/index.html <script>`、`extensions/*.ts`
- 重跑：`python3 tools/complexity.py --json > docs/refactor-baseline.json`

## 總覽

| 指標 | 值 |
|---|---|
| 結構複雜度分數（0-100，越低越好） | **46.84** |
| 檔案 / scoped 行 / code 行 | 37 / 52650 / 46768 |
| 函式（非測試，含 body） | 1647（>50 行 192、>100 行 73、>300 行 6） |
| 函式長 max / p95 / p50 | 2603 / 91 / 13 |
| 最大 brace 深度 | 12 |
| 跨模組引用 / 邊總數 | 921 / 163 |
| 副作用呼叫點 | 1488 |
| 公開介面 | 2037 |
| 重複行占比（6 行窗口） | 4.36% |

## 分數分項

| 分項 | 得分 | 權重 | 飽和占比 |
|---|---|---|---|
| function_size | 14.59 | 30 | 0.486 |
| file_size | 11.46 | 20 | 0.573 |
| nesting | 4.64 | 10 | 0.464 |
| coupling | 6.90 | 15 | 0.460 |
| duplication | 1.49 | 10 | 0.148 |
| side_effects | 5.15 | 10 | 0.515 |
| public_surface | 2.61 | 5 | 0.521 |

原始輸入：`{"fn_p95_length": 91, "fn_max_length": 2603, "lines_in_gt100_fn_share_of_code": 0.3398, "max_file_code_lines": 4882, "big_file_gt1500_code_share": 0.607, "max_brace_depth": 12, "fn_max_rel_depth_p95": 6, "avg_cross_module_edges_per_file": 4.41, "cross_module_refs_per_kloc": 19.69, "duplicated_line_ratio": 0.0436, "side_effects_per_kloc": 31.82, "public_surface_per_kloc": 43.56}`

## 最大函式 top10

| 行數 | 位置 | 函式 | 深度 |
|---|---|---|---|
| 2603 | `src/app/api.rs:139` | `handle_api` | 11 |
| 772 | `src/app/agent_tools.rs:12` | `agent_tool` | 7 |
| 451 | `assets/index.html:4651` | `setGeneral` | 5 |
| 405 | `src/app/integrations.rs:634` | `handle_v12_api` | 9 |
| 393 | `src/browser.rs:1719` | `action_inner` | 5 |
| 337 | `src/app/chat.rs:300` | `on_agent_event` | 10 |
| 295 | `src/app/approvals.rs:327` | `browser_action_gated` | 8 |
| 293 | `assets/index.html:4358` | `setShare` | 6 |
| 288 | `src/main.rs:47` | `main` | 11 |
| 276 | `src/v11.rs:1701` | `accept` | 9 |

## 最大檔案 top10

| code 行 | 檔案 | 函式 | 深度 | 副作用 | 邊 | 介面 |
|---|---|---|---|---|---|---|
| 4882 | `assets/index.html` | 279 | 7 | 362 | 43 | 245 |
| 3352 | `src/v11.rs` | 153 | 10 | 44 | 4 | 153 |
| 3084 | `src/store.rs` | 118 | 10 | 96 | 3 | 277 |
| 3018 | `src/mcp.rs` | 120 | 10 | 36 | 3 | 103 |
| 2620 | `src/app/api.rs` | 2 | 12 | 39 | 8 | 2 |
| 2509 | `src/v12.rs` | 134 | 10 | 28 | 4 | 238 |
| 2134 | `src/desktop.rs` | 132 | 10 | 54 | 2 | 114 |
| 1997 | `src/browser.rs` | 82 | 8 | 52 | 2 | 56 |
| 1739 | `src/v15.rs` | 99 | 8 | 48 | 0 | 186 |
| 1553 | `src/v10.rs` | 54 | 7 | 29 | 3 | 60 |

## 副作用分類

| 分類 | 呼叫點 |
|---|---|
| stdio_log | 263 |
| dom | 235 |
| fs_read | 212 |
| env_process | 160 |
| fs_mutate | 149 |
| timer_sleep | 106 |
| network | 60 |
| process_spawn | 54 |
| thread_spawn | 52 |
| event | 49 |
| fs_write | 47 |
| tool_registration | 29 |
| timer | 23 |
| browser_storage | 22 |
| browser_api | 15 |
| navigation | 12 |

## 公開介面分類

| 分類 | 數 |
|---|---|
| pub fn | 831 |
| pub field | 557 |
| top-level function | 201 |
| pub(super) fn | 181 |
| pub struct | 98 |
| pub const | 58 |
| top-level binding | 44 |
| pub mod | 17 |
| pub(crate) use | 14 |
| pub enum | 13 |
| pub type | 8 |
| pub use | 4 |
| pub(crate) fn | 4 |
| export function | 4 |
| pub(crate) struct | 2 |
| pub(super) struct | 1 |

## 方法註記

- 字串/註解遮罩後 regex+括號配對近似，非語意分析
- 函式含具名 fn/function 與指派箭頭函式；閉包與物件方法不計
- 巢狀函式各自計，父函式長度含子函式
- trait 宣告與表達式箭頭（無 brace body）計入 count 但不進長度分布
- 重複 = 正規化連續 6 行 code 窗口雜湊，涵蓋行聯集占比
- 副作用 = 分類 regex 呼叫點出現次數，同一行多處各計
- JS 跨模組引用以 backend endpoint 呼叫近似、邊以 /api/<區段> 分組；TS 另加 env 名數、邊含 import 目標
