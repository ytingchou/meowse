/**
 * meowse-approval.ts -- Pi extension: ask before dangerous tool calls.
 *
 * Meowse (喵斯) ships this extension so that destructive shell commands
 * and writes to credential-like files require an explicit user confirm
 * (surfaced by Meowse / Pi as an extension_ui_request) instead of running
 * silently.
 *
 * Install (either way):
 *   1. Copy this file into Pi's extension directory:
 *        cp extensions/meowse-approval.ts ~/.pi/agent/extensions/
 *      (Windows: %USERPROFILE%\.pi\agent\extensions\)
 *      Pi auto-discovers extensions placed there.
 *   2. Or pass it explicitly when starting Pi:
 *        pi -e /path/to/meowse/extensions/meowse-approval.ts
 *
 * Behaviour:
 *   - `bash` tool calls whose command matches a dangerous pattern
 *     (rm -rf, sudo, mkfs, dd if=, shutdown/reboot, git push --force,
 *     curl|sh, ...) prompt for confirmation.
 *   - `write` / `edit` tool calls targeting sensitive paths (.env,
 *     credentials, *.pem, *.key, ~/.ssh/, ...) prompt for confirmation.
 *   - Declining (or having no UI to confirm with) blocks the tool call:
 *     fail closed, never fail open.
 *   - Everything else is allowed untouched (returns undefined).
 *
 * No imports: types are intentionally `any` so this file loads against
 * any Pi extension API version without a build step or type packages.
 */

// ---------------------------------------------------------------------------
// Dangerous bash patterns: [label shown to the user, pattern]
// ---------------------------------------------------------------------------

const DANGEROUS_BASH: Array<[string, RegExp]> = [
  // rm with recursive + force, in any flag spelling/order:
  // rm -rf, rm -fr, rm -r -f, rm --recursive --force, rm -Rf ...
  [
    "rm 遞迴強制刪除 (rm -rf)",
    /\brm\b(?=[^\n;|&]*(?:\s-\w*[rR]\w*\b|\s--recursive\b))(?=[^\n;|&]*(?:\s-\w*f\w*\b|\s--force\b))/,
  ],
  // rm -r aimed at filesystem root or home, even without -f.
  ["rm 遞迴刪除根目錄/家目錄", /\brm\b[^\n;|&]*\s-\w*[rR]\w*\b[^\n;|&]*\s(?:\/|~|\$HOME)(?:\s|$|\/)/],
  ["sudo 提權", /(?:^|[\s;|&(])sudo\b/],
  ["mkfs 格式化檔案系統", /\bmkfs(?:\.\w+)?\b/],
  ["dd 直接寫入裝置 (dd if=)", /\bdd\b[^\n;|&]*\bif=/],
  ["dd 寫入區塊裝置 (dd of=/dev/...)", /\bdd\b[^\n;|&]*\bof=\/dev\//],
  ["關機/重開機 (shutdown/reboot)", /\b(?:shutdown|reboot|halt|poweroff)\b/],
  // git push --force / -f, but not the safer --force-with-lease.
  [
    "git push 強制推送 (--force)",
    /\bgit\s+push\b[^\n;|&]*(?:\s--force(?![-\w])|\s-\w*f\w*\b)/,
  ],
  // Download-and-execute pipelines: curl ... | sh, wget ... | sudo bash
  [
    "下載後直接執行 (curl|sh)",
    /\b(?:curl|wget)\b[^\n]*\|\s*(?:sudo\s+)?(?:sh|bash|zsh|fish|powershell|pwsh)\b/,
  ],
  ["遞迴放寬權限 (chmod -R 777)", /\bchmod\b[^\n;|&]*\s-\w*R\w*\b[^\n;|&]*\b777\b/],
  ["寫入區塊裝置 (> /dev/sd*)", />\s*\/dev\/(?:sd|nvme|hd|disk)/],
  ["fork bomb", /:\s*\(\s*\)\s*\{\s*:\s*\|\s*:\s*&\s*\}\s*;\s*:/],
  ["刪除 git 歷史/強制重置 (git reset --hard)", /\bgit\s+reset\b[^\n;|&]*\s--hard\b/],
  ["清除未追蹤檔案 (git clean -fd)", /\bgit\s+clean\b[^\n;|&]*\s-\w*f\w*\b/],
];

// ---------------------------------------------------------------------------
// Sensitive paths for write/edit
// ---------------------------------------------------------------------------

function isSensitivePath(rawPath: string): string | null {
  // Normalise Windows separators and case for matching only.
  const p = rawPath.replace(/\\/g, "/");
  const lower = p.toLowerCase();
  const base = lower.split("/").pop() ?? lower;

  // .env and .env.<anything>, except committed templates.
  if (
    base === ".env" ||
    (base.startsWith(".env.") &&
      !/^\.env\.(example|sample|template|dist)$/.test(base))
  ) {
    return "環境變數檔 (.env)";
  }
  if (/(^|\/)\.ssh(\/|$)/.test(lower)) return "SSH 目錄 (~/.ssh)";
  if (/(^|\/)\.aws(\/|$)/.test(lower)) return "AWS 憑證目錄 (~/.aws)";
  if (/(^|\/)\.gnupg(\/|$)/.test(lower)) return "GnuPG 目錄 (~/.gnupg)";
  if (base === ".netrc" || base === "_netrc") return ".netrc 憑證檔";
  if (/credential/.test(base)) return "credentials 憑證檔";
  if (/\.(pem|key|p12|pfx|keystore|jks)$/.test(base)) {
    return "私鑰/憑證檔 (*.pem / *.key 等)";
  }
  if (/^id_(rsa|ed25519|ecdsa|dsa)(\.pub)?$/.test(base)) {
    return "SSH 私鑰 (id_rsa 等)";
  }
  if (/(^|[._-])secrets?([._-]|$)/.test(base)) return "secrets 檔案";
  return null;
}

// ---------------------------------------------------------------------------
// Event shape tolerance
// ---------------------------------------------------------------------------

function toolNameOf(event: any): string {
  const name =
    event?.toolName ?? event?.tool_name ?? event?.name ?? event?.tool?.name;
  return typeof name === "string" ? name.toLowerCase() : "";
}

function inputOf(event: any): any {
  return event?.input ?? event?.args ?? event?.arguments ?? event?.parameters ?? {};
}

function firstString(...values: any[]): string {
  for (const v of values) {
    if (typeof v === "string" && v.length > 0) return v;
  }
  return "";
}

function truncate(s: string, max = 500): string {
  return s.length > max ? s.slice(0, max) + "…" : s;
}

// ---------------------------------------------------------------------------
// Extension entry point
// ---------------------------------------------------------------------------

export default function (pi: any): void {
  pi.on("tool_call", async (event: any, ctx: any) => {
    const toolName = toolNameOf(event);
    const input = inputOf(event);

    let title: string | null = null;
    let message = "";

    if (toolName === "bash") {
      const command = firstString(input.command, input.cmd, input.script);
      if (!command) return undefined;
      for (const [label, pattern] of DANGEROUS_BASH) {
        if (pattern.test(command)) {
          title = "核准危險指令？";
          message = `${label}\n\nbash: ${truncate(command)}`;
          break;
        }
      }
      if (!title) return undefined;
    } else if (toolName === "write" || toolName === "edit") {
      const path = firstString(
        input.path,
        input.filePath,
        input.file_path,
        input.filename,
        input.file,
      );
      if (!path) return undefined;
      const label = isSensitivePath(path);
      if (!label) return undefined;
      title = "核准寫入敏感檔案？";
      message = `${label}\n\n${toolName}: ${truncate(path)}`;
    } else {
      return undefined;
    }

    // Dangerous / sensitive: require an explicit confirm.  No UI or a
    // confirm error means block (fail closed).
    const confirm = ctx?.ui?.confirm;
    if (typeof confirm !== "function") {
      return {
        block: true,
        reason: `Meowse 核准攔截：${message.split("\n")[0]}，但目前沒有可用的確認介面，已阻擋。`,
      };
    }

    let ok = false;
    try {
      ok = await confirm.call(ctx.ui, title, message);
    } catch {
      ok = false;
    }
    if (!ok) {
      return {
        block: true,
        reason: `使用者未核准，已阻擋：${truncate(message.replace(/\n+/g, " "), 200)}`,
      };
    }
    return undefined; // approved: let the tool call proceed
  });
}
