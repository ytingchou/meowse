# Meowse 測試覆蓋矩陣與重構安全網（v0.23.1）

目的：大幅重構前後，用同一套測試證明「原本的功能跟穩定度沒被影響」。
本文件盤點每個功能對應的既有測試與 v0.23.1 新增的黑箱 E2E，並誠實標示缺口。

## 一鍵驗證（分層）

| 層 | 指令（Linux/macOS） | 指令（Windows） | 內容 | 何時跑 |
|---|---|---|---|---|
| fast | `sh tools/run_all_tests.sh fast` | `powershell -ExecutionPolicy Bypass -File tools\run_all_tests.ps1` | python 閘門（boundaries/formal/sim/hermetic/canary）+ fmt + `secret_scan` + `v23_invariants` | 重構進行中，每次改完一小步 |
| e2e | `sh tools/run_all_tests.sh e2e` | `... -Layer e2e` | 黑箱 E2E：起真 binary（DEMO）驅動 CLI + HTTP + 雙實例 + UI 資產 | 改路由/啟動/程序行為後 |
| full | `sh tools/run_all_tests.sh full` | `... -Layer full` | fast + e2e + clippy + 全部測試 | **重構前先跑出綠色基準**、重構後、commit 前 |

重構流程：`full`（基準綠）→ 小步重構、每步 `fast`（動到對外行為再加 `e2e`）→ `full` 全綠才算完成。
任一層紅燈先看失敗測試名：E2E 失敗 = 使用者可見行為變了（先確認是不是故意改的）；
單元/契約失敗 = 內部不變量變了（同步更新 `formal/` 或契約測試，見 `AGENTS.md`）。

註：`v231_e2e_binary::cli_export_encrypted_*` 因加密備份 KDF 設計，在 debug build 約 40 秒，屬預期；
`browser_e2e` 找不到 Chrome/Edge 時誠實 skip（設 `MEOWSE_BROWSER` 可真測），不假過。

## 規模

- 既有：`tests/` 48 檔 314 個測試 + `src/` 單元測試 47 個 = 361 個；另有 `formal/` 模型檢查與 `tools/` python 閘門。
- v0.23.1 新增黑箱 E2E 36 個（只驅動真 binary，不 import lib，重構拆模組不碎）：
  - `tests/v231_e2e_binary.rs`（11）：CLI、supervisor/單例、重啟持久化、備份 CLI roundtrip。
  - `tests/v231_e2e_api.rs`（18）：HTTP API 全流程（對話/目標/排程/Feed/Space/記憶/設定/skill/MCP/備份/卡片/SSE…）。
  - `tests/v231_e2e_network.rs`（3）：雙 binary 實例連線、分享規則、封鎖/斷線。
  - `tests/v231_e2e_ui.rs`（4）：UI 關鍵流程入口、核心 API 引用、單檔離線、PWA 資產。
  - `tests/v231_e2e_common.rs`：共用 harness（spawn binary、HTTP client、逾時輪詢），auth 值執行期產生。

圖例：✅ 有行為測試覆蓋　◐ 部分覆蓋（見備註）　⬜ 無自動覆蓋（待實機/待補）

## 功能覆蓋矩陣

| # | 功能 | 狀態 | 既有測試（檔：測試名節錄） | 新增 E2E |
|---|---|---|---|---|
| 1 | 對話基本：建/送/串流/持久化/DEMO 標示 | ✅ | integration：`http_api_demo_flow`、`fake_pi_integration`；v164 串流收尾 x4 | api：`chat_full_lifecycle`；binary：`cli_ask_demo_*` |
| 2 | 插話 steer / 排隊 followUp / 催進度 | ◐ | v164：`agent_end_with_stuck_queue_*`；v222：`v222_nudge_and_background_monitor_hooks` | api：`chat_idempotent_resend_steer_and_followup_prefixes`（前綴+佇列欄位）；ui：入口文案。真 Pi 執行中佇列時序未黑箱覆蓋 |
| 3 | 草稿/未讀/切換對話延續/重整補齊 | ✅ | v161：`mark_read_*`；v22：`v22_first_unread_divider_data`、`v22_frontend_gates_and_continuity_hooks`；integration 草稿 | api：`chat_full_lifecycle`（草稿存取/送出清除/標已讀） |
| 4 | 送出冪等/重啟 interrupted 一鍵繼續 | ✅ | v22：`v22_idempotent_send_no_duplicate`、`v22_restart_marks_unfinished_turn_interrupted` | api：冪等重送；binary：`server_restart_preserves_*` |
| 5 | 反應/刪自己訊息/改名/釘選/封存 | ✅ | integration：`v02_api_flow`（反應） | api：`chat_full_lifecycle` |
| 6 | 附件上傳落 Library/圖片持久化 | ✅ | v09：`v09_attachments_binary_checksum_and_image_persist` | api：`chat_attachment_lands_in_library` |
| 7 | Avatar 套用/預覽/動畫/reset | ✅ | v18：`avatar_animation_states`、`avatar_apply_reset_and_validation`、`conversational_avatar_tool_*` | api：`identity_avatar_config_and_settings_panes` |
| 8 | 身分/主題/語言 i18n | ✅ | integration：`v02_api_flow`；v10：`v10_i18n_*`；v11/v12 i18n 對齊 | api：identity 合法/非法；ui：入口 |
| 9 | Network 連線/邀請/分享規則/封鎖/斷線 | ✅ | v19：`two_instances_connect_message_and_rule_gate`；v224_network x6（過期/重用/競態/離線重送/同時傳訊） | network x3（**真 binary 雙實例**） |
| 10 | 分享包：Space/connector/Bot/排程/設定/診斷（去敏） | ✅ | v20 x18（掃描/匯出/匯入/診斷）；v201：`network_share_pending_e2e_and_replay`；v20app；v21 設定逐區段匯入；v224：`share_space_and_connector_import` | network：規則閘門；api：connectors roundtrip |
| 11 | 範本：Bot/Space/排程範本 | ✅ | v20app：`v20_templates_space_share_and_customize`；v201：`schedule_template_duplicate_suffix` | api：`schedules_crud_template_run_and_validation` |
| 12 | Skill hot reload/toggle/import/export/preview | ✅ | v10：`v10_skills_management_*`；v20app：`v20_skill_hot_reload_*` | api：`skills_hot_reload_toggle_import_export`（執行中放檔即出現） |
| 13 | Connector / MCP（stdio/HTTPS/權限/核准） | ✅ | integration：`mcp_api_approval_flow`；v07：`v07_mcp_connector_ask_*`；v08b TLS x5；v12 OAuth | api：`mcp_empty_config_and_error_paths`、connectors roundtrip |
| 14 | 瀏覽器自動化（CDP/接管/權限） | ◐ | browser_e2e：`browser_cdp_e2e`（需真 Chrome，否則 skip）；v12：`browser_lease_*`；v13 http/db 工具 | api：browser 狀態/設定/權限驗證（不起真瀏覽器） |
| 15 | 排程 CRUD/範本/立即執行/blocked/巡邏/錯過補跑 | ✅ | v06 x3（巡邏/once 補跑）；v08c：`v08c_blocked_unblock_*`；v231_perf p9 | api：`schedules_*`、`proactive_disable_all_*` |
| 16 | Space/Library/版本還原/回收桶/state/受限連結 | ✅ | v07c：`v07c_space_bridge_*`；v13 space x3；v170–v172 Library UI；v201：`trash_and_memory_limits`；v212 版本修剪 | api：`spaces_library_versions_state_trash_and_open_link` |
| 17 | 設定各 pane（一般/連接器/資料/網路/權限/分享/說明） | ✅ | v191/v192 UI 契約；v201：`settings_roundtrip_canonical_sections`；v22 進階功能開關 | api：`identity_avatar_config_and_settings_panes` |
| 18 | 搜尋：跨對話/記憶/索引 | ✅ | v08a：`chat_index_*`、`memory_index_*`；integration 搜尋 | api：`chat_full_lifecycle` 搜尋、`memory_files_search_*` |
| 19 | 記憶檔案/claims 出處/forget/萃取匯入 | ✅ | v09：`v09_memory_claim_*`；v11：`claim_backfill_idempotent`；v08c 匯入萃取 | api：`memory_files_search_claims_and_forget` |
| 20 | 目標/子目標/追蹤待辦 | ✅ | v06/v07 agent tools CRUD；v23_invariants：`i5_goal_parent_contract` | api：`goals_and_tracking_crud` |
| 21 | Feed / Ideas / Inbox | ✅ | v09：`v09_feed_taste_*`；v12：`feed_citations_*`；v192 inbox 徽章 | api：`feed_ideas_inbox_flow` |
| 22 | 備份還原：明文/加密/preview/dry-run/自動備份 | ✅ | v07c：`v07c_backup_*`；v11：`backup_encrypt_*`、`auto_backup_*`；v13 含 DB；v21 preview/dry-run 一致性 | binary：export/import + 加密 roundtrip；api：`backup_preview_dryrun_and_cross_instance_import` |
| 23 | doctor / status / health | ✅ | v162：`doctor_lines_and_uninstall`；v14：`status_aggregation_*`；settings_window_stream_residue | binary：`cli_doctor_and_status_offline_*`；api：auth/health/doctor |
| 24 | 綁定位址/LAN 裝置 token/TLS/PWA | ✅ | bind_addr x5；v11：`lan_token_lifecycle`、`pwa_shell_*`、`tls13_*`；v23_types | binary：`invalid_bind_address_*`；ui：`pwa_shell_assets_*` |
| 25 | 背景任務/子代理/stop/handoff/活動監控 | ✅ | v07：`v07_subagent_true_stop_*`；v09：`v09_subagent_handoff_*`；v222 監控 hooks | api：`subagents_background_activity_and_approvals` |
| 26 | 通知：原生/ntfy/免打擾/分類/核准提醒 | ◐ | v14：`notify_routing_*`、`notify_category_*`、`quiet_hours_*`、`approval_reminder_*`；v11：`ntfy_gating_*`；v07c fallback | api：v11 設定驗證。真 OS 通知待實機 |
| 27 | 核准卡/always-allow/逐項權限 | ✅ | v09：`v09_approval_history_*`、危險指令模式；v18：`local_operations_do_not_pop_approval_by_default`；integration MCP 核准 | api：approvals/permissions 形狀與驗證 |
| 28 | supervisor/單例鎖/heartbeat/程序樹清理 | ✅ | v14 supervisor x7；v15_proc x7（kill tree/孤兒清理/單例） | binary：`supervisor_serves_and_cli_stop_*`、`second_instance_*`、`stale_stop_request_*` |
| 29 | 更新 check/download/apply/rollback | ◐ | v10：`v10_update_check_download_apply_rollback_offline`；v14：`update_modes_*` | api：update 設定 roundtrip。真 GitHub 下載不測（離線設計） |
| 30 | CLI 子指令全集 | ◐ | v162：`cli_uninstall_extension` | binary x11 覆蓋 version/help/doctor/status/ask/export/import/mcp list/autostart status/notify 用法/stop。browser CLI 與 update 真下載未覆蓋 |
| 31 | Pi RPC/模型路由/extension 工具名契約 | ✅ | integration：`fake_pi_integration`；v163 保留名 x4；v23_contract x7；v162 錯誤浮現 | binary：`cli_ask_demo_*`（DEMO 路徑） |
| 32 | store/journal/遷移/損壞復原/保留上限 | ✅ | v08a journal x5；v15_store x9；v201：`corrupt_data_json_*`；v212 retention；v23 invariants/differential | binary：重啟持久化 |
| 33 | 安全：vault/OAuth/注入圍欄/密鑰零命中 | ✅ | v12 vault/OAuth x5；v09 注入圍欄 x2；secret_scan x2；v20 掃描閘門 | api：401/路徑穿越/偽造簽章（network） |
| 34 | 語音上傳/轉錄/聽寫 | ◐ | v07c：`v07c_voice_upload_*`；v11：`voice_fake_whisper_*`；v09 聽寫 UI | api：voice status。真 whisper 待實機 |
| 35 | 文件產生/資料庫/Space 資料層 | ✅ | v10：`v10_document_pipeline_*`；v13 sqlite x3 + space DB | api：agent tools 建排程/出卡 |
| 36 | 結構化卡片/widget state/選項一鍵回答 | ✅ | v09：`v09_structured_cards_*`；v11：`cards_validate_*` | api：`agent_tools_cards_and_options_answer` |
| 37 | UI 關鍵流程/資產完整性 | ◐ | v16–v192 大量 UI 字串契約（Library/選單/設定/對話狀態） | ui x4（真 binary 抓首頁）。真瀏覽器點擊 E2E 無 harness，屬缺口 |
| 38 | 效能/記憶預算 | ✅ | v231_perf_budget x9；v08a：`bench_pressure`；v231_side_effect_state x7 | —（fast/full 閘門含） |
| 39 | 形式化/property/fuzz/differential | ✅ | `formal/` BFS 鏡像；v23_property x11、v23_fuzz x6、v23_differential x9、v23_invariants x7、v23_types x4 | —（fast 閘門含 formal） |
| 40 | Windows 實機：系統匣/全域快捷鍵/autostart/Job Object | ⬜ | v15_proc Windows cfg 僅編譯期；v07c desktop API | 待實機驗證（見 README 未驗清單） |

## 已知殘缺口（誠實清單）

1. **真瀏覽器 UI 點擊 E2E**：目前 UI 靠字串契約 + 資產完整性；沒有 headless 瀏覽器 harness 驗證點擊流程（composer 送出、設定 pane 切換等）。`browser_e2e` 驗的是 Meowse 操作外部瀏覽器，不是操作 Meowse UI。
2. **真 Pi 執行中 steer/followUp 佇列時序**：E2E 只驗前綴落盤與佇列欄位形狀；running 中插話進 Pi 佇列的時序靠 v164 單元測試，未黑箱覆蓋（可用 fake-pi 補）。
3. **未黑箱覆蓋的 API 路由**（既有單元/整合測試多有覆蓋，E2E 未逐條打）：v12 security unlock、telegram、workflow、cert generate/import、LAN tokens 管理、update check/download/apply（連外）、service restart/stop API、goals briefing、ideas generate、memory import/claims correct、citations、self-improve run、chat compact/track、MCP resources/prompts、browser start/action（真瀏覽器）。
4. **Windows/macOS 實機**：系統匣、快捷鍵、autostart、原生通知、Job Object 程序樹均待實機（矩陣 #26/#40）。
5. **真外部服務**：真 Pi provider、真 whisper、真 GitHub 更新下載、ntfy 真推播——設計上離線可測的部分已測，真連線待實機/實帳號。

## 本次盤點發現（已修 v0.23.1 整合）

- `POST /api/spaces/file` 的前綴檢查在路徑正規化**之前**：`workspace/library/../../evil.md`
  會通過前綴檢查、正規化後寫到 home 根目錄（仍在 home 內、逃不出 home，但離開 Library 範圍；
  理論上可覆寫 home 內的既有檔案）。已修：`Store::safe_path_in` 先
  詞彙正規化再驗前綴＋canonical 含納檢查（symlink 逃逸一併擋），
  POST/DELETE /api/spaces/file 與 restore 改走 safe_path_in；
  E2E 已加上述路徑（含反斜線/刪除）斷言 400。
