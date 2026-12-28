# Pi 工具命名空間與 pi-hermes-memory 共存（v0.24.5）

## 根因

Pi extension 的工具共用同一個全域工具表。舊版 Meowse 與
pi-hermes-memory 都註冊裸名 `memory_search`：

- pi-hermes-memory：`memory_search`、`memory_add`、
  `memory_replace`、`memory_remove`、`session_search`、`skill_manage`
- 舊版 Meowse：`memory_search`、`memory_save`、`memory_forget`、
  `memory_explain`、`memory_correct`，以及其他多數未加前綴的工具

同名註冊會依 Pi 載入順序撞名、覆蓋或讓模型分不清兩套記憶；
即使沒有直接覆蓋，`memory_search` 究竟查哪一套也不明確。

## v0.24.5 衝突預防規則（提前避免與其他 extension 衝突）

v0.24.4 修好當下的撞名；v0.24.5 把它升級成預防規則，涵蓋工具名
以外所有全域共用面。規則全文與規則↔檢查對照在 `AGENTS.md`
「Pi extension 衝突預防規則」專節，精簡版在 `CONTRIBUTING.md`；
重點：

- 工具名永遠 `meowse_`；不撞 provider 保留名
  （`src/v162.rs::RESERVED_TOOL_NAMES` 單一來源）與常見 extension
  裸名（`COMMON_BARE_TOOL_NAMES`，含 Hermes 六名）；剝前綴撞名
  原則上改名，已審查共存登記 `STRIPPED_COLLISION_ALLOWLIST`。
- 檔名 `meowse-*.ts`；全域註冊（command/flag/provider/status/
  widget/entry）名稱含 `meowse`；禁止 monkey-patch；env/全域
  狀態/暫存檔一律 meowse 命名空間。
- `pi.on` 事件白名單 `ALLOWED_PI_EVENTS`（現況只准 `tool_call`）；
  handler 只攔自己的範圍、不吞其他 extension 的事件。
- system prompt 段落加 meowse 標記開頭/結尾；兩套記憶不要混用。
- 自動檢查 `tests/v245_extension_conflict_rules.rs`（含負向案例）
  納入 fast 閘門，`meowse doctor` 共用 `src/v162.rs` 掃描。

## v0.24.4 規則

Meowse 的 88 個 Pi-facing 工具全部改為 `meowse_*`，例如：

| 舊註冊名 | 新註冊名 |
|---|---|
| `memory_search` | `meowse_memory_search` |
| `memory_save` | `meowse_memory_save` |
| `memory_forget` | `meowse_memory_forget` |
| `schedule_create` | `meowse_schedule_create` |
| `browser_open` | `meowse_browser_open` |
| `mcp_list` | `meowse_mcp_list` |
| `card_options` | `meowse_card_options` |
| `document_create` | `meowse_document_create` |

其餘工具同規則加 `meowse_`；原本已是 `meowse_web_search`、
`meowse_avatar_set`、`meowse_network_send` 等名稱不變。

裸名 `memory_search`、`memory_add`、`memory_replace`、
`memory_remove`、`session_search` 若存在，屬於 pi-hermes-memory
或其他 extension，不是 Meowse 記憶。Meowse 的 system prompt 已明示
不要混用。

## 相容性

- Pi 註冊名只提供新名，不再註冊裸名，避免再次撞名。
- Meowse 後端 `/api/agent/tools` 同時接受新名與舊裸名：入口把
  `meowse_memory_search` 正規化為內部 dispatch `memory_search`；
  原本 canonical 就帶前綴的 avatar/network/web 等工具保留全名。
  因此既有 workflow、skill 或本機呼叫若直接打 Meowse API 用舊名，
  仍可運作；但它們若是靠 Pi 工具名呼叫，必須改新名。
- 資料格式不變，不需要 migration。

## 升級步驟

更新 Meowse 後必須重跑：

```text
meowse install-extension
```

然後重開 Pi session。只更新執行檔、沿用舊 extension，仍會註冊
裸名 `memory_search` 並繼續衝突。`meowse doctor` 會掃描已安裝
extension：任何未加 `meowse_` 的 Meowse 工具都會標示撞名風險並
提示重跑 install-extension。

## 共存驗證

`tests/v244_tool_namespace.rs` 涵蓋：

1. 88 個 Meowse 工具全數 `meowse_*`、無重複、不含 Hermes 裸名。
2. 先註冊 Hermes 六個工具，再用 Node 真載入 Meowse 三個註冊型
   extension 到會拒絕同名覆蓋的 registry，確認 94 個工具共存，
   `memory_search` 仍屬 Hermes、`meowse_memory_search` 屬 Meowse。
3. `meowse_memory_search` 執行時正確路由到 Meowse 後端。
4. 後端新名與舊裸名都可查到同一套 Meowse 記憶。
5. doctor 掃描能抓舊 extension 的裸 `memory_search`。

誠實限制：本機以 Hermes 工具名與 registry 行為模擬共存，未在
使用者公司 Pi 環境實際安裝 pi-hermes-memory 驗證；升級後請在該
環境重跑 install-extension 並重開 session 確認。
