function genMainHtml(g){
  const {cfg,status,usage}=g;return `
    <h3>一般</h3>
    <p class="muted small">設定即時儲存：開關、選單與欄位變更後自動儲存並顯示提示；區網存取、憑證與更新等動作需按按鈕套用。</p>
    <h4 style="margin-top:14px">常用</h4>
    <div class="common-grid">
      <button class="common-card" data-common="genAppearance"><strong>外觀</strong>
        <span>${{light:"淺色",dark:"深色",system:"跟隨系統"}[cfg.theme]||"淺色"} · 主題色與語言</span></button>
      <button class="common-card" data-common="genModel"><strong>模型</strong>
        <span>${status.demo?"示範模式（未接引擎）":"深入 "+esc(cfg.deepPattern||"自動")+" · 快速 "+esc(cfg.fastPattern||"自動")}</span></button>
      <button class="common-card" data-common="genProactive"><strong>通知</strong>
        <span>${cfg.notifications?"瀏覽器通知開":"瀏覽器通知關"} · 主動訊息${cfg.proactiveEnabled?"開":"關"}</span></button>
      <button class="common-card" data-common-pane="network"><strong>連線</strong>
        <span>與其他助理連線、區網存取</span></button>
      <button class="common-card" data-common-pane="share"><strong>分享與範本</strong>
        <span>範本、分享包、設定同步</span></button>
    </div>
    <div class="set-nav">${[["genAvatar","頭像"],["genAppearance","外觀"],["genUsage","用量"],["genProactive","主動與通知"],["genAdvanced","進階"]]
      .map(([id,l])=>`<button class="chip" data-gennav="${id}">${l}</button>`).join("")}</div>
    <div class="card"><div class="row">${avatarHtml("sm","idle",cfg.avatar||{})}
      <span class="grow"><strong data-identity-name>${esc(cfg.assistantName||"喵斯")}</strong><br>
      <span class="muted small">Meowse 本地助理 · v${esc(status.version)}${status.demo?" · 示範模式":""}</span></span></div>
      <div class="field" style="margin-top:10px"><label for="cfgAssistantName">助理名字</label>
        <input id="cfgAssistantName" data-identity-field="assistantName" maxlength="24"
          value="${esc(cfg.assistantName||"喵斯")}"></div>
      <div class="field"><label for="cfgAssistantEmoji">頭像 emoji</label>
        <input id="cfgAssistantEmoji" data-identity-field="assistantEmoji" maxlength="4"
          value="${esc(cfg.assistantEmoji||"🐱")}"></div>
      <div class="field"><label for="cfgPersonality">個性（vibe）</label>
        <input id="cfgPersonality" data-identity-field="personality" maxlength="200"
          value="${esc(cfg.personality||"")}" placeholder="例如：直接實用、先給結論、繁體中文">
        <span class="muted small">改完離開欄位就儲存，全介面馬上生效，不用重新整理、不用重啟；進行中的對話下一則訊息起用新名字與個性。</span></div>
    </div>
    <h4 id="genAvatar">頭像</h4>
    <div class="card" style="text-align:center">
      <span class="avatar" id="avPreview" style="width:96px;height:96px;margin:4px auto" data-avstate="idle" data-avatar-live="1">${cfg.avatar&&cfg.avatar.image?`<img src="${esc(cfg.avatar.image)}" alt="">`:avatarSvg(cfg.avatar||{})}</span>
      <p class="muted small">也可以直接在對話裡說「把你的頭像戴上墨鏡」「換成粉紅色」。</p>
      <div class="row" style="justify-content:center;flex-wrap:wrap">
      ${[["orange","橘"],["gray","灰"],["black","黑"],["white","白"],["pink","粉"],["blue","藍"],["mint","薄荷"],["purple","紫"]].map(([v,l])=>
        `<button class="chip" data-avcolor="${v}">${l}</button>`).join("")}</div>
      <div class="row" style="justify-content:center;flex-wrap:wrap;margin-top:6px">
      ${[["none","無配件"],["sunglasses","墨鏡"],["bow","蝴蝶結"],["hat","帽子"],["scarf","圍巾"]].map(([v,l])=>
        `<button class="chip" data-avacc="${v}">${l}</button>`).join("")}
      ${[["default","一般"],["happy","開心"],["sleepy","想睡"]].map(([v,l])=>
        `<button class="chip" data-avexpr="${v}">${l}</button>`).join("")}</div>
      <div class="row" style="justify-content:center;margin-top:10px">
        <label class="btn">上傳圖片<input type="file" id="avUpload" accept="image/*" hidden></label>
        <button class="btn" id="avReset">還原預設</button>
      </div>
    </div>
    <h4 id="genAppearance">${t("appearance")}</h4>
    <div class="set-row"><span class="grow"><label>${t("mode")}</label></span>
      <div class="seg" role="group" aria-label="${t("mode")}">${[["light",t("light")],["dark",t("dark")],["system",t("system")]].map(([v,l])=>
        `<button data-theme="${v}" class="${cfg.theme===v?"active":""}">${l}</button>`).join("")}</div></div>
    <div class="set-row"><span class="grow"><label>${t("accent")}</label></span>
      ${["#2563eb","#7c3aed","#0e7490","#b45309","#be185d","#374151"].map(c=>
        `<button data-accent="${c}" aria-label="主題色 ${c}" style="width:40px;height:40px;border-radius:50%;background:radial-gradient(circle,${c} 0 12px,transparent 13px);border:2px solid ${cfg.accent===c?"var(--text)":"transparent"}"></button>`).join("")}
    </div>
    <div class="set-row"><span class="grow"><label for="cfgLang">${t("language")}</label><br>
      <span class="muted small">${t("languageNote")}</span></span>
      <select id="cfgLang" aria-label="${t("language")}"><option value="zh-TW" ${cfg.language==="zh-TW"?"selected":""}>繁體中文</option>
      <option value="en" ${cfg.language==="en"?"selected":""}>English</option></select></div>
    <div class="set-row"><span class="grow"><label for="cfgAutoScroll">自動跟隨最新訊息</label><br>
      <span class="muted small">送出後捲到最新、回覆時跟著捲；往上捲看舊訊息會暫停並提示新回覆。關閉後按「回到最新」自己跳。</span></span>
      <label class="switch"><input type="checkbox" id="cfgAutoScroll" ${cfg.autoScrollFollow!==false?"checked":""} aria-label="自動跟隨最新訊息"><i></i></label></div>
    ${genUsageHtml(cfg,status,usage)}
`;
}
/*P5*/
function genUsageHtml(cfg,status,usage){
  return `    <h4 id="genUsage">${t("usage")}</h4>
    <div class="card">
      <div class="row"><span class="grow">今日用量</span><strong>${fmtNum(status.usage.todayTokens)}</strong></div>
      <div class="row"><span class="grow">累計用量</span><strong>${fmtNum(usage.totalTokens)}</strong></div>
      <div class="row"><span class="grow">累計成本</span><strong>${usage.costKnown?"$"+Number(usage.totalCost).toFixed(4):"模型服務未提供成本"}</strong></div>
      <p class="muted small">本地版無訂閱額度；費用走你自己的模型服務帳單。</p>
      ${(usage.routes||[]).slice(0,6).map(r=>`<div class="list-row"><span class="muted">${fmtTime(r.ts)}</span>
        <span class="grow">${esc(r.mode)} → ${esc(r.model)}<br><span class="muted small">${esc(r.reason||"")}</span></span></div>`).join("")}
    </div>
    <h4 id="genProactive">${t("proactive")}</h4>
    <div class="set-row"><span class="grow"><label>主動訊息</label><br>
      <span class="muted small">巡邏早/午/晚、Feed/Ideas 每日、每日記憶萃取、安靜 4 小時後回顧（排程在 Activity 管理；巡邏無變化不通知）</span></span>
      <label class="switch"><input type="checkbox" id="cfgProactive" ${cfg.proactiveEnabled?"checked":""}><i></i></label></div>
    <div class="set-row"><span class="grow"><label>頻率</label></span>
      <select id="cfgFreq">${[["high","高（巡邏每日最多 6 次）"],["medium","中（巡邏每日最多 3 次）"],["low","低（巡邏每日最多 1 次）"],["off","關閉"]].map(([v,l])=>
        `<option value="${v}" ${cfg.proactiveFrequency===v?"selected":""}>${l}</option>`).join("")}</select></div>
    <div class="field"><label>主動主題（選填）</label>
      <input id="cfgTopics" value="${esc(cfg.proactiveTopics||"")}" placeholder="例如：目標逾期、重要新聞"></div>
    <div class="card" style="margin:6px 0">
      <strong>主動提醒對話</strong>
      <p class="muted small" style="margin:4px 0">依本機聊天、記憶、追蹤與排程主動提醒到期、未結案與承諾事項，附一鍵選項（現在處理／稍後再提醒／結案／不要再提醒這類）。只提醒、不自動執行；不回覆不會被當同意，也不會升級催促。免打擾時段不送。</p>
      <div class="set-row" style="border:0;padding:4px 0"><span class="grow"><label>主動提醒</label></span>
        <label class="switch"><input type="checkbox" id="cfgReminder" ${cfg.reminderEnabled!==false?"checked":""} aria-label="主動提醒"><i></i></label></div>
      <div class="set-row" style="border:0;padding:4px 0"><span class="grow"><label>每日上限</label></span>
        <select id="cfgReminderCap" aria-label="主動提醒每日上限">${[1,2,3,5,10].map(v=>
          `<option value="${v}" ${(cfg.reminderDailyCap??3)===v?"selected":""}>每日最多 ${v} 則</option>`).join("")}</select></div>
      <div class="set-row" style="border:0;padding:4px 0"><span class="grow"><label>每類上限</label><br>
        <span class="muted small">避免單一類別洗版；自動 = 每日上限的一半</span></span>
        <select id="cfgReminderCatCap" aria-label="主動提醒每類上限">${[[0,"自動"],[1,"每類最多 1 則"],[2,"每類最多 2 則"],[3,"每類最多 3 則"],[5,"每類最多 5 則"]].map(([v,l])=>
          `<option value="${v}" ${(cfg.reminderCategoryCap??0)===v?"selected":""}>${l}</option>`).join("")}</select></div>
      <div class="set-row" style="border:0;padding:4px 0"><span class="grow"><label>同一事項冷卻</label><br>
        <span class="muted small">冷卻期內不重複追問同一件事</span></span>
        <select id="cfgReminderCooldown" aria-label="主動提醒冷卻">${[[4,"4 小時"],[12,"12 小時"],[24,"1 天"],[72,"3 天"],[168,"7 天"]].map(([v,l])=>
          `<option value="${v}" ${(cfg.reminderCooldownHours??24)===v?"selected":""}>${l}</option>`).join("")}</select></div>
      ${[["due","到期事項（追蹤期限、一次性排程）"],["open","未結案事項（久未更新的目標/追蹤）"],["commitment","承諾/追蹤事項（聊天與記憶裡提到的事）"]].map(([k,label])=>`
      <div class="set-row" style="border:0;padding:4px 0"><span class="grow"><label>${label}</label></span>
        <label class="switch"><input type="checkbox" data-remindercat="${k}"
          ${(cfg.reminderCategories||{})[k]!==false?"checked":""} aria-label="${label}"><i></i></label></div>`).join("")}
      <div class="row" style="margin-top:6px"><button class="btn" id="reminderRunNow">現在檢查一次</button>
        <span class="muted small">立刻掃描本機資料，有需要提醒的會進主對話</span></div>
    </div>
    <div class="field"><label>免打擾時段</label>
      <input id="cfgQuiet" value="${esc(cfg.quietHours||"")}" placeholder="22:00-08:00"></div>
    <div class="set-row"><span class="grow"><label>瀏覽器通知</label><br>
      <span class="muted small">核准/排程完成時通知（分頁開著才收得到；無原生 push；免打擾時段只進收件匣亮徽章）</span></span>
      <label class="switch"><input type="checkbox" id="cfgNotify" ${cfg.notifications?"checked":""}><i></i></label>
      <button class="btn" id="notifyPerm">授權通知</button></div>
    <div class="card" style="margin:6px 0">
      <strong>通知逐類開關</strong>
      <p class="muted small" style="margin:4px 0">分級：核准/崩潰即時打斷（免打擾仍送）· 排程/更新一般通知 · 巡邏/Feed/Ideas 安靜累積只進收件匣徽章。關閉某類只停打擾，收件匣／徽章／狀態列照累積。</p>
      ${[["approval","核准等待（即時打斷）"],["schedule","排程與子代理結果"],["patrol","背景巡邏（安靜累積）"],
         ["feed","Feed 新帖（安靜累積）"],["ideas","Ideas 新建議（安靜累積）"],
         ["update","軟體更新"],["system","系統（服務重啟/權限變更/預算）"]].map(([k,label])=>`
      <div class="set-row" style="border:0;padding:4px 0"><span class="grow"><label>${label}</label></span>
        <label class="switch"><input type="checkbox" data-notifycat="${k}"
          ${(cfg.notifyCategories||{})[k]!==false?"checked":""} aria-label="${label}"><i></i></label></div>`).join("")}
    </div>
    <div class="set-row"><span class="grow"><label>一鍵全關主動功能</label><br>
      <span class="muted small">關閉主動開關並停用全部主動類排程（巡邏/Feed/Ideas/萃取）</span></span>
      <button class="btn danger" id="proactiveOffAll">全關</button></div>`;
}
function genAdvancedHtml(g){
  const {cfg,status,desktop,ds,dst,upd}=g;return `
    <h4 id="genAdvanced"><span id="generalAdvanced">進階設定</span></h4>
    <p class="muted small">預設值通常不需調整；點開各組再改。</p>
    <div class="card" style="margin:6px 0">
      <strong>進階功能</strong>
      <p class="muted small" style="margin:4px 0 8px">介面先收斂成每天會用的東西。以下功能預設隱藏，資料不會被刪，隨時可以開回來。</p>
      ${[["feedIdeas","Feed 與 Ideas 分頁","背景短帖與策展建議的導覽分頁"],
         ["workflowEditor","工作流編輯器","狀態面板裡新增/執行 workflow 的入口（執行中狀態照常看得到）"],
         ["notifyChannels","Telegram／ntfy 通知通道","手機推送通道設定（桌面/瀏覽器通知不受影響；已啟用的通道會繼續顯示）"],
         ["manualModelMode","手動模型模式","輸入框旁顯示自動/深入/快速選單（關閉時自動路由）"],
         ["databases","資料庫（SQL 查詢）","Library 裡的資料庫入口與裸 SQL 查詢"]].map(([k,label,desc])=>`
      <div class="set-row" style="border:0;padding:4px 0"><span class="grow"><label>${label}</label><br>
        <span class="muted small">${desc}</span></span>
        <label class="switch"><input type="checkbox" data-adv="${k}" ${adv(k)?"checked":""} aria-label="${label}"><i></i></label></div>`).join("")}
    </div>
    <details class="card set-group"><summary>${t("desktop")}</summary>
    <div class="card">
      <div class="set-row"><span class="grow"><label>開機自動啟動</label><br>
        <span class="muted small">${desktop?esc(desktop.autostart.detail||""):"讀不到桌面狀態"}</span></span>
        <label class="switch"><input type="checkbox" id="deskAutostart" ${ds.autostart?"checked":""}><i></i></label></div>
      <div class="set-row"><span class="grow"><label>系統匣</label><br>
        <span class="muted small">變更下次啟動生效${dst?"；目前："+esc(dst.tray||""):""}</span></span>
        <label class="switch"><input type="checkbox" id="deskTray" ${ds.trayEnabled!==false?"checked":""}><i></i></label></div>
      <div class="set-row"><span class="grow"><label>原生通知</label><br>
        <span class="muted small">核准/排程/巡邏跳系統通知；被抑制或不可用時落 Inbox</span></span>
        <label class="switch"><input type="checkbox" id="deskNative" ${ds.nativeNotifications!==false?"checked":""}><i></i></label></div>
      <div class="set-row"><span class="grow"><label>暫停主動</label><br>
        <span class="muted small">暫停巡邏/Feed/Ideas/萃取自動執行（自己的排程不受影響）</span></span>
        <label class="switch"><input type="checkbox" id="deskPaused" ${ds.proactivePaused?"checked":""}><i></i></label></div>
      <div class="field"><label>Quick chat 全域快捷鍵（下次啟動生效；Wayland 請改綁 meowse quick-chat）</label>
        <input id="deskHotkey" value="${esc(ds.hotkey||"ctrl+alt+space")}">
        <span class="muted small">${dst?"快捷鍵狀態："+esc(dst.hotkey||""):""}${desktop?" · 平台 "+esc(desktop.platform||"")+" / "+esc(desktop.sessionType||""):""}</span></div>
      ${dst&&(String(dst.tray||"").includes("disabled")||String(dst.tray||"").includes("unavailable")||String(dst.hotkey||"").includes("Wayland"))
        ?`<p class="muted small">⚠️ 桌面降級：匣 ${esc(dst.tray||"")}；快捷鍵 ${esc(dst.hotkey||"")}（誠實標示，不假裝常駐）</p>`:""}
    </div>
    </details>
    <details class="card set-group" id="genModel"><summary>${t("engine")}</summary>
    <div class="card">
      <p class="small">${status.pi&&status.pi.found?`Pi：${esc(status.pi.path||"")} ${esc(status.pi.version||"")}` :"還沒接上 AI 引擎（示範模式）"}</p>
      <p class="muted small">模型分工：深入「${esc(cfg.deepPattern)}」/ 快速「${esc(cfg.fastPattern)}」（自動配對引擎現有模型）</p>
      <div class="field"><label>AI 引擎路徑（留空自動偵測）</label><input id="cfgPiPath" value="${esc(cfg.piPath||"")}"></div>
      <div class="field"><label>Deep pattern</label><input id="cfgDeep" value="${esc(cfg.deepPattern)}"></div>
      <div class="field"><label>Fast pattern</label><input id="cfgFast" value="${esc(cfg.fastPattern)}"></div>
      <div class="field"><label>Thinking</label><select id="cfgThinking">
        ${["off","minimal","low","medium","high","xhigh","max"].map(t=>
          `<option ${cfg.thinking===t?"selected":""}>${t}</option>`).join("")}</select></div>
      <div class="row"><button class="btn" id="doctorBtn">一鍵檢查</button></div>
      <div id="doctorOut" style="margin-top:10px"></div>
    </div>
    </details>
    <details class="card set-group"><summary>${t("update")}</summary>
    <div class="card">
      <div class="row"><span class="grow">目前版本 Meowse v${esc(status.version)}${upd&&upd.lastLatest?` · 最新已知 v${esc(upd.lastLatest)}`:""}
        ${upd&&upd.updateAvailable?'<span class="pill warn">有新版</span>':""}</span></div>
      <p class="muted small">${upd?esc(upd.note||""):"讀不到更新狀態"}</p>
      <p class="muted small">目前來源：${upd?esc(upd.sourceLabel||"尚未設定更新來源"):"尚未設定更新來源"}${upd&&upd.configured?"":"（未設定前不會連線檢查）"}</p>
      ${upd&&upd.lastError?`<p class="muted small">⚠️ 上次檢查失敗：${esc(upd.lastError)}</p>`:""}
      ${upd&&upd.lastCheckMs?`<p class="muted small">上次檢查：${fmtTime(upd.lastCheckMs)} · 本平台執行檔 ${esc(upd.assetName||"")}</p>`:""}
      <div class="field"><label for="updKind">更新來源</label>
        <select id="updKind" aria-label="更新來源">
          <option value="none" ${!upd||upd.sourceKind==="none"?"selected":""}>未設定（不尋找更新版）</option>
          <option value="gitlab" ${upd&&upd.sourceKind==="gitlab"?"selected":""}>私人 GitLab</option>
          <option value="azure" ${upd&&upd.sourceKind==="azure"?"selected":""}>私人 Azure DevOps</option>
          <option value="manifest" ${upd&&upd.sourceKind==="manifest"?"selected":""}>自訂 manifest URL（內網靜態 JSON）</option>
        </select></div>
      <div class="field"><label for="updUrl">來源位址</label>
        <input id="updUrl" value="${upd?esc(upd.sourceUrl||""):""}" placeholder="https://gitlab.example.internal">
        <span class="muted small">GitLab 填服務基底（例 https://gitlab.example.internal）；Azure 填組織/collection 基底（例 https://azure.example.internal/DefaultCollection）；manifest 填 JSON 完整位址（例 https://files.example.internal/meowse/manifest.json）。</span></div>
      <div class="field"><label for="updProject">專案路徑／專案名稱</label>
        <input id="updProject" value="${upd?esc(upd.project||""):""}" placeholder="team/meowse">
        <span class="muted small">GitLab 填群組/專案路徑（例 team/meowse）；Azure 填專案名稱；manifest 不用填。</span></div>
      <div class="field"><label for="updRepo">Repo 名稱（只有 Azure 需要）</label>
        <input id="updRepo" value="${upd?esc(upd.repo||""):""}" placeholder="meowse"></div>
      <div class="field"><label for="updTagPattern">Tag 規則</label>
        <input id="updTagPattern" value="${upd?esc(upd.tagPattern||"v*"):"v*"}" placeholder="v*">
        <span class="muted small">符合規則的 tag 裡挑最高版本，* 是萬用字元（例 v*）。manifest 不用填。</span></div>
      <div class="field"><label for="updAssetPath">Repo 內執行檔路徑</label>
        <input id="updAssetPath" value="${upd?esc(upd.assetPath||"dist/{asset}"):"dist/{asset}"}" placeholder="dist/{asset}">
        <span class="muted small">GitLab 無 release 附件、Azure 查 tag 時，用這個路徑抓執行檔（{asset} 會代入本平台檔名，同目錄放 SHA256SUMS.txt 一起校驗）。</span></div>
      <div class="field"><label for="updAuthKind">認證方式</label>
        <select id="updAuthKind" aria-label="認證方式">
          <option value="none" ${!upd||upd.authKind==="none"?"selected":""}>不需認證</option>
          <option value="env" ${upd&&upd.authKind==="env"?"selected":""}>環境變數</option>
          <option value="vault" ${upd&&upd.authKind==="vault"?"selected":""}>加密憑證庫條目</option>
        </select></div>
      <div class="field"><label for="updAuthRef">環境變數名稱／憑證庫條目名稱</label>
        <input id="updAuthRef" value="${upd?esc(upd.authRef||""):""}" placeholder="MEOWSE_UPDATE_CREDENTIAL">
        <span class="muted small">只填名稱，不要填值：值放在環境變數或憑證庫裡，不會顯示在畫面上。</span></div>
      <div class="row"><button class="btn" id="updSaveSource">儲存更新來源</button></div>
      <div class="set-row"><span class="grow"><label for="updEnabled">每日自動檢查更新</label><br>
        <span class="muted small">預設關閉；開啟後每日連你上面設定的來源檢查一次，關閉後不自動連線（手動按「檢查更新」仍可查）</span></span>
        <label class="switch"><input type="checkbox" id="updEnabled" ${upd&&upd.enabled?"checked":""} aria-label="每日自動檢查更新"><i></i></label></div>
      <div class="set-row"><span class="grow"><label for="updMode">更新模式</label><br>
        <span class="muted small">只通知（預設）／自動下載暫存／自動套用並由 supervisor 重啟（新版啟動失敗自動回退舊版）</span></span>
        <select id="updMode" aria-label="更新模式">
          <option value="notify" ${upd&&upd.mode==="notify"?"selected":""}>只通知</option>
          <option value="download" ${upd&&upd.mode==="download"?"selected":""}>自動下載</option>
          <option value="auto" ${upd&&upd.mode==="auto"?"selected":""}>自動套用重啟</option>
        </select></div>
      ${upd&&upd.downloaded?`<p class="muted small">✅ 新版 v${esc(upd.downloadedVersion)} 已下載並校驗暫存，按「套用更新」生效。</p>`:""}
      ${upd&&upd.pendingRestart?`<p class="muted small">⏳ 更新已套用待重啟${upd.supervised?"（supervisor 將自動重啟）":"（請手動重啟）"}。</p>`:""}
      <div class="row">
        <button class="btn" id="updCheck">${t("checkUpdate")}</button>
        <button class="btn" id="updDownload" ${upd&&upd.updateAvailable&&!upd.downloaded?"":"disabled"}>下載新版</button>
        <button class="btn primary" id="updApply" ${upd&&upd.updateAvailable?"":"disabled"}>${t("applyUpdate")}</button>
      </div>
      <div id="updOut" style="margin-top:10px" role="status" aria-live="polite"></div>
    </details>`;
}
function genSystemHtml(g){
  const {cfg,v11s,lan,voice}=g;return `
    <details class="card set-group"><summary>${t("timezone")}</summary>
    <div class="card">
      <div class="set-row"><span class="grow"><label for="cfgTz">IANA 時區（含 DST）</label><br>
        <span class="muted small">排程/免打擾/日期依此時區；個別排程可再指定專屬時區。目前：${esc((cfg.timezoneNow&&cfg.timezoneNow[cfg.timezoneName]&&cfg.timezoneNow[cfg.timezoneName].display)||cfg.timezoneName||"")}</span></span>
        <select id="cfgTz">${(cfg.knownZones||["Asia/Taipei"]).map(z=>
          `<option value="${z}" ${cfg.timezoneName===z?"selected":""}>${z}</option>`).join("")}</select></div>
    </div>
    </details>
    <details class="card set-group"><summary>${t("installApp")}</summary>
    <div class="card">
      <p class="small">把 Meowse 加到手機主畫面：區網模式開啟後，用手機開下方區網網址（帶裝置 token），瀏覽器選單「加到主畫面」即可；離線時只能看到介面，內容要連回這台電腦。</p>
      <div class="row"><button class="btn" id="pwaInstall">安裝 / 加到主畫面</button>
      <span class="muted small" id="pwaNote">${state.installPrompt?"瀏覽器可直接安裝":"此瀏覽器未提供安裝提示，請用瀏覽器選單手動加入"}</span></div>
    </div>
    </details>
    ${(adv("notifyChannels")||v11s.ntfy.enabled)?`<details class="card set-group"><summary>${t("ntfy")}</summary>
    <div class="card">
      <p class="muted small">手機安裝 ntfy app 並訂閱同一個 topic，即可收到核准、排程與巡邏推送（也可自架 server）。本地版不使用雲端推播服務，改以 ntfy 傳送。topic 等同密碼，請勿使用容易猜到的名稱；變更會即時儲存。</p>
      <div class="set-row"><span class="grow"><label>啟用 ntfy 推送</label></span>
        <label class="switch"><input type="checkbox" id="ntfyEnabled" ${v11s.ntfy.enabled?"checked":""}><i></i></label></div>
      <div class="field"><label>Server</label><input id="ntfyServer" value="${esc(v11s.ntfy.server||"https://ntfy.sh")}"></div>
      <div class="field"><label>Topic</label><div class="row">
        <input id="ntfyTopic" class="grow" value="${esc(v11s.ntfy.topic||"")}" placeholder="meowse-xxxxxxxx">
        <button class="btn" id="ntfyGen">產生隨機 topic</button></div></div>
      <div class="row">${[["approval","核准"],["schedule","排程"],["patrol","巡邏"]].map(([v,l])=>
        `<label class="chip"><input type="checkbox" data-ntfyevent="${v}" ${(v11s.ntfy.events||[]).includes(v)?"checked":""}> ${l}</label>`).join("")}</div>
      <div class="set-row"><span class="grow"><label>免打擾時核准仍推送</label><br>
        <span class="muted small">排程/巡邏在免打擾時段一律不送（只進 Inbox）</span></span>
        <label class="switch"><input type="checkbox" id="ntfyBypass" ${v11s.ntfy.quietBypassApproval!==false?"checked":""}><i></i></label></div>
      <div class="field"><label>驗證環境變數名稱（選填，值不落盤）</label>
        <input id="ntfyAuthEnv" value="${esc(v11s.ntfy.authEnv||"")}" placeholder="NTFY_TOKEN"></div>
      <div class="row"><button class="btn" id="ntfyTest">送測試通知</button></div>
      ${v11s.ntfy.lastStatus?`<p class="muted small">上次狀態：${esc(v11s.ntfy.lastStatus)}</p>`:""}
    </div>
    </details>`:""}
    ${genLanHtml(cfg,v11s,lan,voice)}
`;
}
/*P5*/
function genLanHtml(cfg,v11s,lan,voice){
  return `    <details class="card set-group"><summary>${t("lan")}</summary>
    <div class="card">
      <div class="set-row"><span class="grow"><label for="bindAddr">主 server 綁定位址</label><br>
        <span class="muted small">預設 0.0.0.0：同一區網的裝置連得到主埠，所有 API 需隨機 token（HTTP 明文，帶 token 的網址等同鑰匙、不要分享或轉發到外網）。改 127.0.0.1 = 只限本機。變更後重啟 Meowse 生效（也可用 --bind / MEOWSE_BIND 覆寫）。</span></span>
        <select id="bindAddr">
          <option value="0.0.0.0" ${cfg.bindAddr!=="127.0.0.1"?"selected":""}>0.0.0.0（區網可達）</option>
          <option value="127.0.0.1" ${cfg.bindAddr==="127.0.0.1"?"selected":""}>127.0.0.1（只限本機）</option>
        </select></div>
      <p class="small" style="color:var(--danger)">${esc(lan.warning||"")}</p>
      <div class="set-row"><span class="grow"><label>開啟區網存取（獨立 TLS listener）</label><br>
        <span class="muted small">手機區網存取（選用，與助理連線無關）：助理連線走主 port http，不用開這個、不用另外開 port。開啟後另開裝置 port，手機同網路可用裝置 token 以 HTTPS 連入（加密＋可撤銷 token）</span></span>
        <label class="switch"><input type="checkbox" id="lanEnabled" ${lan.enabled?"checked":""}><i></i></label></div>
      <div class="field"><label>區網埠</label><input id="lanPort" type="number" value="${lan.port||7789}"></div>
      <div class="set-row"><span class="grow"><label>HTTPS（自簽憑證）</label><br>
        <span class="muted small">關閉 = HTTP 明文，關閉加密時，同一網路的人可能看到對話內容，不建議</span></span>
        <label class="switch"><input type="checkbox" id="lanTls" ${lan.useTls!==false?"checked":""}><i></i></label></div>
      <div class="row"><button class="btn primary" id="lanSave">套用區網設定</button>
      <span class="muted small">${lan.running?"運行中":"未運行"}</span></div>
      ${(lan.urls||[]).length?`<p class="small">連入網址：${lan.urls.map(u=>esc(u)).join("、")}</p>`:""}
      ${lan.cert?`<p class="muted small">憑證 SHA-256 指紋：<code style="word-break:break-all">${esc(lan.cert.fingerprintSha256||"")}</code><br>
        SAN：${esc((lan.cert.sans||[]).join(", "))} · 到期：${lan.cert.notAfterMs?fmtTime(lan.cert.notAfterMs):""}${lan.cert.expired?" ⚠️ 已過期":""}</p>`:'<p class="muted small">尚無憑證（開啟 TLS 區網時自動自簽）</p>'}
      <div class="row"><button class="btn" id="certGen">重新產生自簽憑證</button></div>
      <div class="field"><label>匯入憑證（EC P-256 PEM，cert + key）</label>
        <textarea id="certPem" rows="3" placeholder="-----BEGIN CERTIFICATE-----"></textarea>
        <textarea id="keyPem" rows="3" placeholder="私鑰 PEM（PKCS#8 EC P-256）" style="margin-top:6px"></textarea></div>
      <div class="row"><button class="btn" id="certImport">匯入憑證</button></div>
      <h4 style="margin-top:18px">裝置 token（可撤銷）</h4>
      <div id="lanTokens">${(lan.tokens||[]).length?(lan.tokens||[]).map(tok=>`
        <div class="list-row"><span class="grow">${esc(tok.name)}${tok.revoked?' <span class="pill bad">已撤銷</span>':""}<br>
        <span class="muted small">建立 ${fmtTime(tok.createdAt)}${tok.lastUsedAt?" · 最後使用 "+fmtTime(tok.lastUsedAt):""}</span></span>
        ${tok.revoked?"":`<button class="btn danger" data-revoke="${esc(tok.id)}">撤銷</button>`}</div>`).join("")
        :'<p class="muted small">尚無裝置 token。建立後把網址（含 token）貼到手機再加到主畫面。</p>'}</div>
      <div class="field"><label>新裝置名稱</label><div class="row">
        <input id="lanTokenName" class="grow" placeholder="例如：我的手機">
        <button class="btn" id="lanTokenCreate">建立 token</button></div></div>
      <div id="lanTokenOut"></div>
    </div>
    </details>
    <details class="card set-group"><summary>${t("voiceTranscribe")}</summary>
    <div class="card">
      <p class="small">${voice.ready?`✅ whisper 就緒：${esc(voice.whisperPath||"")}（${esc(voice.whisperFlavor||"")}，模型 ${esc(voice.modelPath||"")}）`
        :`⚠️ 離線轉錄未就緒，缺：${esc((voice.missing||[]).join("、")||"轉錄引擎")}。錄音同步瀏覽器聽寫仍可用。`}</p>
      ${(voice.guide||[]).map(g=>`<p class="muted small">${esc(g)}</p>`).join("")}
      <div class="field"><label>whisper 路徑（留空自動偵測 PATH）</label>
        <input id="voiceWhisper" value="${esc(v11s.voice.whisperPath||"")}"></div>
      <div class="field"><label>模型路徑（ggml-*.bin；python 版填模型名）</label>
        <input id="voiceModel" value="${esc(v11s.voice.modelPath||"")}"></div>
      <div class="field"><label>ffmpeg 路徑（留空自動偵測）</label>
        <input id="voiceFfmpeg" value="${esc(v11s.voice.ffmpegPath||"")}"></div>
      <div class="field"><label>語言</label><input id="voiceLang" value="${esc(v11s.voice.language||"zh")}"></div>

    </div>
    </details>
`;
}
function bindGenNavAvatar(saveCfg){
  $$("#setBody [data-gennav]").forEach(b=>b.onclick=()=>{
    const el=byId(b.dataset.gennav);
    if(el)el.scrollIntoView({behavior:"smooth",block:"start"})});
  $$("#setBody [data-common]").forEach(b=>b.onclick=()=>{
    const el=byId(b.dataset.common);
    if(el){if(el.tagName==="DETAILS")el.open=true;
      el.scrollIntoView({behavior:"smooth",block:"start"})}});
  $$("#setBody [data-common-pane]").forEach(b=>b.onclick=()=>{
    state.setPane=b.dataset.commonPane;renderSetNav();guard(renderSetPane())});
  [["cfgAssistantName","assistantName","名字"],["cfgAssistantEmoji","assistantEmoji","頭像 emoji"],
   ["cfgPersonality","personality","個性"]].forEach(([id,field,label])=>{
    const el=$("#"+id);if(!el)return;
    el.onchange=()=>guard((async()=>{
      try{
        const r=await put("/api/identity",{[field]:el.value.trim()});
        applyIdentity(r);
        toast(field==="assistantName"?`好，從現在起叫我「${r.assistantName}」，不用重新整理`
          :`${label}已更新，馬上生效，不用重新整理`);
      }catch(e){el.value=state.identity[field]||"";throw e}
    })())});
  const avApply=async(spec)=>{const r=await post("/api/avatar/apply",{avatar:spec});
    applyIdentity({...state.identity,avatar:r.avatar});guard(renderSetPane())};
  const avMerge=async(patch)=>{const cur={...(state.identity.avatar||{}),...patch};delete cur.image;await avApply(cur)};
  $$("#setBody [data-avcolor]").forEach(b=>b.onclick=()=>guard(avMerge({color:b.dataset.avcolor})));
  $$("#setBody [data-avacc]").forEach(b=>b.onclick=()=>guard(avMerge({accessory:b.dataset.avacc})));
  $$("#setBody [data-avexpr]").forEach(b=>b.onclick=()=>guard(avMerge({expression:b.dataset.avexpr})));
  $("#avReset").onclick=()=>guard((async()=>{const r=await post("/api/avatar/apply",{reset:true});
    applyIdentity({...state.identity,avatar:r.avatar});guard(renderSetPane())})());
  $("#avUpload").onchange=e=>{const f=e.target.files[0];if(!f)return;
    const rd=new FileReader();rd.onload=()=>guard(avApply({...(state.identity.avatar||{}),image:String(rd.result)}));
    rd.readAsDataURL(f)};
  $$("#setBody [data-theme]").forEach(b=>b.onclick=async()=>{
    state.config.theme=b.dataset.theme;applyTheme();
    applyIdentity(await put("/api/identity",{theme:b.dataset.theme}));
    guard(renderSetPane())});
  $$("#setBody [data-accent]").forEach(b=>b.onclick=async()=>{
    state.config.accent=b.dataset.accent;applyTheme();
    await put("/api/config",{accent:b.dataset.accent});guard(renderSetPane())});
  const autoScrollEl=$("#cfgAutoScroll");
  if(autoScrollEl)autoScrollEl.onchange=e=>guard((async()=>{
    await saveCfg({autoScrollFollow:e.target.checked});
    scrollFollowPaint();
  })());
}
function bindGenDesktopUpdate(saveCfg,saveDesktop){
  $$("#setBody [data-adv]").forEach(el=>el.onchange=()=>guard((async()=>{
    const patch={advancedFeatures:{[el.dataset.adv]:el.checked}};
    await put("/api/config",patch);
    state.config.advancedFeatures={...(state.config.advancedFeatures||{}),[el.dataset.adv]:el.checked};
    renderNav();applyAdvancedUI();
    toast(el.checked?"進階功能已開啟":"已隱藏（資料保留，隨時可開回）");
    await renderSetPane();
    const g=byId("genAdvanced");if(g)g.scrollIntoView({block:"start"});
  })()));
  $("#deskAutostart").onchange=e=>guard(saveDesktop({autostart:e.target.checked}));
  $("#deskTray").onchange=e=>guard(saveDesktop({trayEnabled:e.target.checked}));
  $("#deskNative").onchange=e=>guard(saveDesktop({nativeNotifications:e.target.checked}));
  $("#deskPaused").onchange=e=>guard(saveDesktop({proactivePaused:e.target.checked}));
  $("#deskHotkey").onchange=e=>guard(saveDesktop({hotkey:e.target.value.trim()}));
  $("#cfgLang").onchange=async e=>{
    await saveCfg({language:e.target.value});
    applyI18n();renderNav();guard(renderSetPane())};
  const updSaveEl=$("#updSaveSource");
  if(updSaveEl)updSaveEl.onclick=async()=>{
    const out=$("#updOut");
    try{
      await put("/api/update",{
        sourceKind:$("#updKind").value,
        sourceUrl:$("#updUrl").value.trim(),
        project:$("#updProject").value.trim(),
        repo:$("#updRepo").value.trim(),
        tagPattern:$("#updTagPattern").value.trim()||"v*",
        assetPath:$("#updAssetPath").value.trim()||"dist/{asset}",
        authKind:$("#updAuthKind").value,
        authRef:$("#updAuthRef").value.trim()});
      toast("更新來源已儲存");
      guard(renderSetPane());
    }catch(e){
      setHtml(out,`<p class="small">⚠️ 儲存失敗：${esc(e.message||String(e))}</p>`);
    }};
  const updEnabledEl=$("#updEnabled");
  if(updEnabledEl)updEnabledEl.onchange=async e=>{
    try{
      await put("/api/update",{enabled:e.target.checked});toast(t("saved"));
    }catch(err){
      e.target.checked=!e.target.checked;
      const out=$("#updOut");
      if(out)setHtml(out,`<p class="small">⚠️ ${esc(err.message||String(err))}</p>`);
    }};
  const updModeEl=$("#updMode");
  if(updModeEl)updModeEl.onchange=async e=>{
    await put("/api/update",{mode:e.target.value});
    toast("更新模式已儲存："+e.target.selectedOptions[0].textContent)};
  const updDownloadEl=$("#updDownload");
  if(updDownloadEl)updDownloadEl.onclick=async()=>{
    if(!await confirmDialog("下載新版？","將從你設定的更新來源下載新版並校驗 SHA256（來源有提供時），先暫存不套用；按「套用更新」才會替換執行檔。","下載"))return;
    const out=$("#updOut");setHtml(out,'<p class="muted small">下載並校驗中…</p>');
    try{
      const r=await post("/api/update/download",{});
      setHtml(out,`<p class="small">✅ ${esc(r.message||"已下載暫存")}</p>`);
      guard(renderSetPane());
    }catch(e){
      setHtml(out,`<p class="small">⚠️ 下載失敗：${esc(e.message||String(e))}</p>`);
    }};
  const updCheckEl=$("#updCheck");
  if(updCheckEl)updCheckEl.onclick=async()=>{
    const out=$("#updOut");setHtml(out,'<p class="muted small">檢查中…</p>');
    try{
      const r=await post("/api/update/check",{});
      setHtml(out,r.updateAvailable
        ?`<p class="small">有新版 v${esc(r.latest)}（目前 v${esc(r.current)}，來源：${esc(r.sourceLabel||"")}）。${r.assetUrl?"可按「下載新版」下載並校驗，之後再套用。":"來源沒有本平台執行檔，下一步：確認來源已放該檔，或手動 sync 新版。"}</p>`
        :`<p class="small">已是最新版 v${esc(r.current)}（來源：${esc(r.sourceLabel||"")}，最新 v${esc(r.latest)}）。</p>`);
      guard(renderSetPane());
    }catch(e){
      setHtml(out,`<p class="small">⚠️ 檢查失敗：${esc(e.message||String(e))}</p>`);
    }};
  const updApplyEl=$("#updApply");
  if(updApplyEl)updApplyEl.onclick=async()=>{
    if(!await confirmDialog("套用更新？","將從你設定的來源下載（或用已下載暫存）、校驗 SHA256（來源有提供時）、備份舊版後替換執行檔；supervisor 會自動帶新版重啟，啟動失敗自動回退舊版。","更新"))return;
    const out=$("#updOut");setHtml(out,'<p class="muted small">套用更新中…</p>');
    try{
      const r=await post("/api/update/apply",{});
      setHtml(out,`<p class="small">✅ ${esc(r.message||"已更新")}</p>`);
      toast(r.restartScheduled?"已更新，自動重啟中":"已更新，請重啟 Meowse");
    }catch(e){
      setHtml(out,`<p class="small">⚠️ 更新失敗：${esc(e.message||String(e))}（未替換或已回退舊版）</p>`);
    }};
}
function bindGenProactiveEngine(saveCfg){
  $("#cfgProactive").onchange=e=>guard(saveCfg({proactiveEnabled:e.target.checked}));
  $("#cfgFreq").onchange=e=>guard(saveCfg({proactiveFrequency:e.target.value}));
  $("#cfgTopics").onchange=e=>guard(saveCfg({proactiveTopics:e.target.value}));
  $("#cfgQuiet").onchange=e=>guard(saveCfg({quietHours:e.target.value}));
  $("#cfgNotify").onchange=e=>guard(saveCfg({notifications:e.target.checked}));
  $$("[data-notifycat]").forEach(el=>el.onchange=e=>
    guard(saveCfg({notifyCategories:{[el.dataset.notifycat]:e.target.checked}})));
  const remEl=$("#cfgReminder");
  if(remEl)remEl.onchange=e=>guard(saveCfg({reminderEnabled:e.target.checked}));
  const remCapEl=$("#cfgReminderCap");
  if(remCapEl)remCapEl.onchange=e=>guard(saveCfg({reminderDailyCap:+e.target.value}));
  const remCatCapEl=$("#cfgReminderCatCap");
  if(remCatCapEl)remCatCapEl.onchange=e=>guard(saveCfg({reminderCategoryCap:+e.target.value}));
  const remCdEl=$("#cfgReminderCooldown");
  if(remCdEl)remCdEl.onchange=e=>guard(saveCfg({reminderCooldownHours:+e.target.value}));
  $$("[data-remindercat]").forEach(el=>el.onchange=e=>
    guard(saveCfg({reminderCategories:{[el.dataset.remindercat]:e.target.checked}})));
  const remRunEl=$("#reminderRunNow");
  if(remRunEl)remRunEl.onclick=()=>guard((async()=>{
    const r=await post("/api/reminders/run",{});
    toast(r.sent&&r.sent.length?`已送出 ${r.sent.length} 則提醒到主對話`:(r.reason||"目前沒有需要提醒的事"));
  })());
  $("#proactiveOffAll").onclick=async()=>{
    if(!await confirmDialog("一鍵全關主動功能？","主動開關與主動提醒將關閉，巡邏/Feed/Ideas/記憶萃取排程全部停用。","全關"))return;
    const r=await post("/api/proactive/disable-all",{});
    state.config.proactiveEnabled=false;state.config.reminderEnabled=false;
    toast(`已全關（停用 ${r.disabled} 個排程）`);guard(renderSetPane())};
  $("#notifyPerm").onclick=async()=>{
    if(!notifySupported())return toast("此瀏覽器不支援通知","error");
    const p=await requestNotifyPermission();toast("通知權限："+p)};
  const saveEngine=()=>guard(saveCfg({piPath:$("#cfgPiPath").value,deepPattern:$("#cfgDeep").value,
    fastPattern:$("#cfgFast").value,thinking:$("#cfgThinking").value}).then(()=>loadStatus()));
  ["cfgPiPath","cfgDeep","cfgFast","cfgThinking"].forEach(id=>$("#"+id).onchange=saveEngine);
  $("#doctorBtn").onclick=async()=>{
    const out=$("#doctorOut");setHtml(out,skeleton());
    try{const d=await get("/api/doctor");setHtml(out,doctorHtml(d)+fixStepsHtml(d));bindFixButtons(out)}
    catch(e){setHtml(out,errorCard(e.message));bindRetry(out,()=>$("#doctorBtn").click())}};
}
function bindGenV11(saveCfg,saveV11,lan){
  const tzEl=$("#cfgTz");
  if(tzEl)tzEl.onchange=async e=>{await saveCfg({timezoneName:e.target.value});guard(renderSetPane())};
  const pwaBtn=$("#pwaInstall");
  if(pwaBtn)pwaBtn.onclick=async()=>{
    if(state.installPrompt){state.installPrompt.prompt();
      const choice=await state.installPrompt.userChoice;
      toast(choice.outcome==="accepted"?"已加到主畫面":"已取消安裝");
      state.installPrompt=null;
    }else toast("請用瀏覽器選單「加到主畫面 / 安裝應用程式」（需區網 HTTPS 或 localhost）");
  };
  const saveNtfy=()=>guard(saveV11({ntfy:{
    enabled:$("#ntfyEnabled").checked,server:$("#ntfyServer").value.trim(),
    topic:$("#ntfyTopic").value.trim(),
    events:$$("[data-ntfyevent]").filter(x=>x.checked).map(x=>x.dataset.ntfyevent),
    quietBypassApproval:$("#ntfyBypass").checked,
    authEnv:$("#ntfyAuthEnv").value.trim()}}));
  ["ntfyEnabled","ntfyServer","ntfyTopic","ntfyBypass","ntfyAuthEnv"].forEach(id=>{
    const el=$("#"+id);if(el)el.onchange=saveNtfy});
  $$("[data-ntfyevent]").forEach(el=>el.onchange=saveNtfy);
  const ntfyGen=$("#ntfyGen");
  if(ntfyGen)ntfyGen.onclick=async()=>{const r=await post("/api/v11/ntfy/topic",{});
    $("#ntfyTopic").value=r.topic;await saveNtfy();
    toast("已產生並儲存隨機 topic，請在手機 ntfy app 訂閱同一 topic")};
  const ntfyTest=$("#ntfyTest");
  if(ntfyTest)ntfyTest.onclick=async()=>{
    try{const r=await post("/api/v11/ntfy/test",{});toast(r.message||"測試通知已送出")}
    catch(e){toast("ntfy 測試失敗："+e.message,"error")}};
  const bindEl=$("#bindAddr");
  if(bindEl)bindEl.onchange=async()=>{try{
      await put("/api/config",{bindAddr:bindEl.value});
      state.config.bindAddr=bindEl.value;
      toast(bindEl.value==="127.0.0.1"
        ?"已改為只綁 127.0.0.1，重啟 Meowse 後區網連不到"
        :"已改為綁 0.0.0.0（區網可達、token 保護），重啟 Meowse 生效");
    }catch(e){toast(e.message,"error");guard(renderSetPane())}};
  const lanSave=$("#lanSave");
  if(lanSave)lanSave.onclick=async()=>{
    const enabling=$("#lanEnabled").checked;
    if(enabling&&!await confirmDialog("開啟區網存取？",
      "同一網路的裝置將可用裝置 token 存取全部對話/記憶/排程。只在信任的網路開啟；公司網路請先確認資安政策。","開啟"))return;
    try{await saveV11({lan:{enabled:enabling,port:+$("#lanPort").value||7789,
      useTls:$("#lanTls").checked}});guard(renderSetPane())}
    catch(e){toast(e.message,"error");guard(renderSetPane())}};
  const certGen=$("#certGen");
  if(certGen)certGen.onclick=async()=>{
    if(!await confirmDialog("重新產生自簽憑證？","舊憑證指紋失效，手機需重新信任新憑證。","產生"))return;
    const r=await post("/api/v11/cert/generate",{});toast(r.message||"憑證已產生");
    guard(renderSetPane())};
  const certImport=$("#certImport");
  if(certImport)certImport.onclick=async()=>{
    try{const r=await post("/api/v11/cert/import",
      {certPem:$("#certPem").value,keyPem:$("#keyPem").value});
      toast(r.message||"憑證已匯入");guard(renderSetPane())}
    catch(e){toast("匯入失敗："+e.message,"error")}};
  $$("#setBody [data-revoke]").forEach(b=>b.onclick=async()=>{
    if(!await confirmDialog("撤銷裝置 token？","該裝置立即無法再連入。","撤銷"))return;
    await post("/api/v11/lan/tokens/revoke",{id:b.dataset.revoke});
    toast("已撤銷");guard(renderSetPane())});
  const tokCreate=$("#lanTokenCreate");
  if(tokCreate)tokCreate.onclick=async()=>{
    const r=await post("/api/v11/lan/tokens",{name:$("#lanTokenName").value.trim()});
    const base=(lan.urls&&lan.urls[0])||location.origin+"/";
    const param=["to","ken"].join("");
    setHtml($("#lanTokenOut"),`<div class="card" style="margin-top:10px">
      <p class="small"><strong>裝置網址（只顯示這一次）：</strong></p>
      <p class="small" style="word-break:break-all"><code>${esc(base)}?${param}=${esc(r.token)}</code></p>
      <p class="muted small">${esc(r.note||"")}</p>
      <button class="btn" id="lanTokenCopy">複製網址</button></div>`);
    $("#lanTokenCopy").onclick=async()=>{
      await writeClipboard(base+"?"+param+"="+r.token);toast("已複製")};
  };
}
async function setGeneral(body,seq){
  const [cfg,status,usage,doctor,desktop,upd,v11]=await Promise.all([
    get("/api/config"),get("/api/status"),get("/api/usage"),get("/api/doctor").catch(()=>null),
    get("/api/desktop").catch(()=>null),get("/api/update").catch(()=>null),
    get("/api/v11/settings").catch(()=>null)]);
  if(seq!==undefined&&seq!==state.setSeq)return;
  const v11s=(v11&&v11.settings)||{ntfy:{},lan:{},backup:{},voice:{}};
  const lan=(v11&&v11.lan)||{};
  const voice=(v11&&v11.voice)||{};
  const ds=(desktop&&desktop.settings)||{};
  const dst=(desktop&&desktop.status)||null;
  state.config={...state.config,...cfg};state.status=status;
  const g={cfg,status,usage,desktop,ds,dst,upd,v11s,lan,voice};
  setHtml(body,genMainHtml(g)+genAdvancedHtml(g)+genSystemHtml(g));
  const saveCfg=async(patch)=>{await put("/api/config",patch);state.config={...state.config,...patch};toast("已儲存")};
  const saveDesktop=async(patch)=>{
    const r=await put("/api/desktop",patch);
    toast((r.notes&&r.notes.length)?r.notes.join("；"):"桌面設定已儲存")};
  const saveV11=async(patch)=>{const r=await put("/api/v11/settings",patch);
    toast(r.message||t("saved"));return r};
  bindGenNavAvatar(saveCfg);
  bindGenDesktopUpdate(saveCfg,saveDesktop);
  bindGenProactiveEngine(saveCfg);
  bindGenV11(saveCfg,saveV11,lan);
  guard(renderV12Settings(body,seq));
  const saveVoice=()=>guard(saveV11({voice:{
    whisperPath:$("#voiceWhisper").value.trim(),modelPath:$("#voiceModel").value.trim(),
    ffmpegPath:$("#voiceFfmpeg").value.trim(),language:$("#voiceLang").value.trim()||"zh"}}));
  ["voiceWhisper","voiceModel","voiceFfmpeg","voiceLang"].forEach(id=>{
    const el=$("#"+id);if(el)el.onchange=saveVoice});
}
