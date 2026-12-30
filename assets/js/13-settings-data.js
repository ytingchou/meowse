function setData(body,seq){
  setHtml(body,dataHtml());
  bindDataImport();
  bindDataForget();
  bindDataExportRestore();
  bindDataAutoBackup();
  $("#resetBtn").onclick=async()=>{
    const v=await promptDialog("清除資料","輸入 RESET 確認（保留設定）","",{okLabel:"清除",note:"對話、目標、排程、Feed、Ideas、Inbox 與用量將被清除，無法復原。"});
    if(v!=="RESET")return;
    await post("/api/reset",{confirm:"RESET"});toast("已清除，重新載入中");
    later(()=>reloadPage(),600)};
  guard(renderVaultSection($("#vaultSection"),seq));
}
/*P5*/
function dataHtml(){
  return `
    <h3>資料</h3>
    <p class="muted">資料只存本機（除模型 API 呼叫）。資料存在這台電腦，聊天內容會送到你設定的模型服務——沒有雲端訓練管線；適用該服務的隱私政策。</p>
    <div id="vaultSection"><h4>${t("vault")}</h4>${skeleton()}</div>
    <h4>匯入記憶</h4>
    <div class="card">
      <p class="small">從其他 AI 匯入：先在對方貼這段提示詞（prompt），把回覆貼回來；或直接上傳匯出檔（文字/JSON/Markdown）。</p>
      <div class="row"><button class="btn" id="importPromptBtn">複製匯入提示詞</button></div>
      <div class="field"><label>來源</label><input id="importSource" placeholder="ChatGPT / Claude / Gemini / 其他"></div>
      <div class="field"><label>貼上內容</label><textarea id="importText" rows="5"></textarea></div>
      <div class="row"><button class="btn primary" id="importBtn">匯入記憶</button>
      <button class="btn" id="importFileBtn">上傳檔案匯入</button></div>
    </div>
    <h4>忘記一件事</h4>
    <div class="card">
      <p class="small">先掃描副本（記憶檔、對話標題/訊息、Feed、Goals 含日誌、Ideas、收件匣、排程、子代理、活動紀錄、workspace/skills 文字檔），確認後真刪除並以同一擴大範圍重掃驗證。已匯出備份、Pi session 檔、回收桶實體檔與二進位檔不在範圍。</p>
      <div class="row"><input class="grow" id="forgetQ" placeholder="要忘記的關鍵字">
      <button class="btn" id="forgetScan">掃描副本</button></div>
      <div id="forgetOut" style="margin-top:10px"></div>
    </div>
    <h4>匯出資料</h4>
    <div class="card"><div class="row"><span class="grow">匯出備份（含 workspace：spaces/library/語音/uploads/skills/記憶/設定；逐檔校驗碼（checksum）；MCP 密鑰遮罩不入備份，$VAR 不還原明文）</span>
      <button class="btn" id="exportBtn">匯出</button></div>
      <div class="field"><label>備份密碼（填了 = 加密匯出 XChaCha20-Poly1305；匯入加密備份時填同一密碼。密碼不落盤）</label>
        <input id="backupPass" type="password" autocomplete="new-password" placeholder="至少 8 字元；留空 = 明文匯出"></div>
      <div class="row" style="margin-top:10px"><span class="grow">匯入備份還原（加密備份先解密驗證，錯密碼整包拒絕）</span>
      <button class="btn" id="restoreBtn">選擇備份檔</button></div></div>
    <h4>${t("backup")}</h4>
    <div class="card" id="autoBackupCard"><p class="muted small">載入中…</p></div>
    <h4>記憶出處</h4>
    <div class="card"><div class="row"><span class="grow">舊記憶事實補出處標記（原始出處未知會誠實標記，不捏造；冪等）</span>
      <button class="btn" id="claimBackfillBtn">補出處</button></div>
      <div id="claimBackfillOut"></div></div>
    <h4>清除資料</h4>
    <div class="card"><p class="small">清除對話、目標、排程、Feed、Ideas、收件匣與用量，保留設定與身分。記憶檔不刪（請在狀態面板＞身分編輯）。</p>
      <button class="btn danger" id="resetBtn">清除資料…</button></div>`;
}
/*P5*/
function bindDataImport(){
  $("#importPromptBtn").onclick=async()=>{
    await writeClipboard("請把你記得關於我的重要事實、偏好、決策與進行中事項，整理成條列 Markdown，不要包含密碼或密鑰。");
    toast("已複製提示詞")};
  const doImport=async(content)=>{
    const r=await post("/api/memory/import",{content,source:$("#importSource").value||"其他 AI"});
    toast("已匯入到 "+r.path)};
  $("#importBtn").onclick=()=>guard(doImport($("#importText").value));
  $("#importFileBtn").onclick=()=>{
    const inp=mkEl("input");inp.type="file";
    inp.onchange=async()=>{const f=inp.files[0];if(f)guard(doImport(await f.text()))};inp.click()};
}
/*P5*/
function bindDataForget(){
  $("#forgetScan").onclick=async()=>{
    const q=$("#forgetQ").value.trim();if(!q)return toast("先填關鍵字","error");
    const r=await post("/api/memory/forget",{query:q,confirm:false});
    setHtml($("#forgetOut"),(r.matches.length
      ?r.matches.map(m=>`<div class="list-row"><span class="grow"><span class="muted small">${esc(m.where)}${m.line?":"+m.line:""} · ${esc(m.action||"")}</span><br>${esc(m.snippet)}</span></div>`).join("")
        +`<button class="btn danger" id="forgetDo" style="margin-top:10px">確認刪除以上副本</button>`
      :'<p class="muted">找不到副本</p>'));
    const btn=$("#forgetDo");
    if(btn)btn.onclick=async()=>{
      const r2=await post("/api/memory/forget",{query:q,confirm:true});
      setHtml($("#forgetOut"),`<p>已刪除 ${r2.removed} 處，擴大範圍重掃剩餘命中 ${r2.remaining}。</p>`
        +((r2.residual&&r2.residual.length)?r2.residual.map(m=>`<div class="list-row"><span class="grow"><span class="muted small">殘留 ${esc(m.where)}</span><br>${esc(m.snippet)}</span></div>`).join(""):"")
        +`<p class="muted small">${esc(r2.note||"")}</p>`);toast("已忘記");guard(refreshBadges())};
  };
}
/*P5*/
function bindDataExportRestore(){
  $("#exportBtn").onclick=async()=>{
    const pass=$("#backupPass").value;
    try{
      const r=await post("/api/export",{passphrase:pass});
      const blob=new Blob([r.content],{type:"application/json"});
      const a=mkEl("a");a.href=URL.createObjectURL(blob);a.download=r.filename;a.click();
      toast(r.encrypted?"已匯出加密備份（密碼請另行保管，遺失無法還原）":"已匯出明文備份");
    }catch(e){toast("匯出失敗："+e.message,"error")}};
  $("#restoreBtn").onclick=()=>{
    const inp=mkEl("input");inp.type="file";inp.accept=".json";
    inp.onchange=async()=>{const f=inp.files[0];if(!f)return;
      const content=await f.text();const passphrase=$("#backupPass").value;
      let plan="";
      try{const d=await post("/api/backup/dry-run",{content,passphrase});
        plan=`演練檢查通過：將覆寫 ${(d.wouldOverwrite||[]).length} 個檔案、新增 ${(d.wouldCreate||[]).length} 個，本機獨有檔案保留。`;
      }catch(e){toast("備份檢查未通過，未還原："+e.message,"error");return}
      if(await confirmDialog("匯入還原？",plan+"覆蓋前現況另存 backup-before-import。","還原")){
        try{
          const r=await post("/api/import",{content,passphrase});
          toast("已還原 workspace 檔案 "+(r.restoredFiles||0)+" 個，重新載入中");
        }catch(e){toast("還原失敗："+e.message,"error");return}
        later(()=>reloadPage(),900)}};
    inp.click()};
}
/*P5*/
function bindDataAutoBackup(){
  const claimBtn=$("#claimBackfillBtn");
  if(claimBtn)claimBtn.onclick=async()=>{
    const r=await post("/api/memory/claims/backfill",{});
    setHtml($("#claimBackfillOut"),`<p class="small">${esc(r.message||"")}</p>`);
    toast(r.message||"完成")};
  (async()=>{
    const card=$("#autoBackupCard");if(!card)return;
    try{
      const v11=await get("/api/v11/settings");
      const b=(v11.settings&&v11.settings.backup)||{};
      const passSet=!!v11.backupPassphraseSet;
      setHtml(card,`
        <p class="muted small">排程自動加密備份到 home/backups/。密碼只存在記憶體、絕不落盤——重啟後需重新輸入，沒輸入時自動備份會失敗並通知（不默默跳過）。</p>
        <div class="set-row"><span class="grow"><label>啟用自動備份</label></span>
          <label class="switch"><input type="checkbox" id="abEnabled" ${b.autoEnabled?"checked":""}><i></i></label></div>
        <div class="field"><label>間隔（小時）</label><input id="abInterval" type="number" value="${b.intervalHours||24}"></div>
        <div class="field"><label>保留份數</label><input id="abKeep" type="number" value="${b.keep||7}"></div>
        <div class="field"><label>自動備份密碼（${passSet?"已設定於記憶體":"尚未設定"}）</label>
          <input id="abPass" type="password" autocomplete="new-password" placeholder="至少 8 字元"></div>
        <div class="row">
          <button class="btn" id="abPassSet">設定密碼</button>
          <button class="btn" id="abPassClear">清除密碼</button>
          <button class="btn" id="abRun">立即備份</button></div>
        ${b.lastStatus?`<p class="muted small">上次狀態：${esc(b.lastStatus)}</p>`:""}`);
      const saveAb=()=>guard((async()=>{
        await put("/api/v11/settings",{backup:{autoEnabled:$("#abEnabled").checked,
          intervalHours:+$("#abInterval").value||24,keep:+$("#abKeep").value||7}});
        toast(t("saved"))})());
      ["abEnabled","abInterval","abKeep"].forEach(id=>$("#"+id).onchange=saveAb);
      $("#abPassSet").onclick=async()=>{
        try{const r=await post("/api/v11/backup/passphrase",{passphrase:$("#abPass").value});
          $("#abPass").value="";toast(r.message)}catch(e){toast(e.message,"error")}};
      $("#abPassClear").onclick=async()=>{
        const r=await post("/api/v11/backup/passphrase",{passphrase:""});toast(r.message)};
      $("#abRun").onclick=async()=>{
        try{const r=await post("/api/v11/backup/run",{});toast(r.message||"備份完成")}
        catch(e){toast("備份失敗："+e.message,"error")}};
    }catch(e){setHtml(card,'<p class="muted small">自動備份設定載入失敗</p>')}
  })();
}
/* ============ v0.12 Settings：Telegram/媒體/預算/安全/Vault ============ */
async function renderV12Settings(body,seq){
  const d=await get("/api/v12/settings").catch(()=>null);
  if(!d||(seq!==undefined&&seq!==state.setSeq))return;
  const s=d.settings,tg=s.telegram||{},md2=s.media||{},bd=s.budget||{},sec=s.security||{};
  const budget=await get("/api/v12/budget").catch(()=>null);
  const wrap=mkEl("div");
  setHtml(wrap,v12SettingsHtml(d,s,tg,md2,bd,sec,budget));
  if(seq!==undefined&&seq!==state.setSeq)return;
  appendTo(body,wrap);
  bindV12Settings();
}
/*P5*/
function v12SettingsHtml(d,s,tg,md2,bd,sec,budget){
  return `
    ${(adv("notifyChannels")||tg.enabled)?`<details class="card set-group"><summary>${t("telegram")}</summary><div>
      <p class="muted small">自備 bot（@BotFather 建立），憑證存「設定＞資料＞加密憑證庫」，引用填 vault:telegram-bot。只處理白名單 chat id；訊息進主對話、回覆送回、核准卡以按鈕送出。無憑證/無白名單誠實停用。</p>
      <div class="set-row"><span class="grow"><label>啟用 Telegram 通道</label></span>
        <label class="switch"><input type="checkbox" id="tgEnabled" ${tg.enabled?"checked":""}><i></i></label></div>
      <div class="field"><label>憑證引用（vault:名稱 或 $環境變數）</label>
        <input id="tgCredRef" value="${esc(tg.credentialRef||"vault:telegram-bot")}"></div>
      <div class="field"><label>白名單 chat id（逗號分隔；先傳訊息給 bot 再用 getUpdates 查 id）</label>
        <input id="tgChats" value="${esc((tg.allowedChatIds||[]).join(","))}" placeholder="123456789"></div>
      <div class="field"><label>Bot API base（自架 Bot API server 才改）</label>
        <input id="tgBase" value="${esc(tg.apiBase||"https://api.telegram.org")}"></div>
      ${tg.lastStatus?`<p class="muted small">狀態：${esc(tg.lastStatus)}</p>`:""}
      <div class="row"><button class="btn" id="tgTest">測試連通</button></div>
    </div>
    </details>`:""}
    <details class="card set-group"><summary>${t("mediaGen")}</summary><div>
      <p class="muted small">圖片生成：Pi provider 無標準圖片 API；設定 OpenAI 相容 endpoint 才啟用（模型清單圖片模型：${(d.imageModels||[]).join("、")||"無"}）。本地 TTS 引擎：${(d.ttsEngines||[]).map(e=>`${esc(e.name)}${e.available?"✓":"✗"}`).join(" · ")}。ffmpeg：${d.ffmpeg?esc(d.ffmpeg):"未找到（影片抽幀不可用）"}</p>
      <div class="field"><label>圖片 endpoint</label>
        <input id="imgEndpoint" value="${esc(md2.imageEndpoint||"")}" placeholder="https://provider/v1/images/generations"></div>
      <div class="field"><label>圖片模型</label><input id="imgModel" value="${esc(md2.imageModel||"")}"></div>
      <div class="field"><label>憑證引用</label>
        <input id="imgCredRef" value="${esc(md2.imageCredentialRef||"vault:image-provider")}"></div>
      <div class="field"><label>本地 TTS 引擎</label>
        <select id="ttsEngine">${["auto","espeak-ng","windows-speech","browser"].map(o=>
          `<option ${md2.ttsEngine===o?"selected":""}>${o}</option>`).join("")}</select></div>
      <div class="field"><label>${t("ttsVoice")}（瀏覽器朗讀用，留空預設）</label>
        <input id="ttsVoice" value="${esc(md2.ttsVoice||"")}" placeholder="zh-TW"></div>
      <div class="field"><label>${t("ttsRate")}（0.5–2.0）</label>
        <input id="ttsRate" type="number" step="0.1" min="0.5" max="2" value="${md2.ttsRate||1}"></div>
      <div class="row"><button class="btn" id="ttsTest">本地 TTS 試聽合成</button>
      <button class="btn" id="imgTest">生成測試圖</button></div>
    </div>
    </details>
    <details class="card set-group"><summary>${t("budget")}</summary><div>
      ${budget?`<p class="small">今日 $${budget.today.cost.toFixed(2)} / ${budget.today.tokens} tokens
        ${budget.today.costLimit?`（每日上限 $${budget.today.costLimit}，${budget.today.costPct.toFixed(0)}%）`:""}
        · 本月 $${budget.month.cost.toFixed(2)}${budget.month.costLimit?` / $${budget.month.costLimit}（${budget.month.costPct.toFixed(0)}%）`:""}</p>
        ${Object.keys(budget.byModel||{}).length?`<p class="muted small">依模型：${Object.entries(budget.byModel).map(([m,v])=>`${esc(m)} $${v.cost.toFixed(2)}/${v.tokens}`).join(" · ")}</p>`:""}
        ${(budget.alerts||[]).map(a=>`<p class="small" style="color:var(--danger)">⚠ ${esc(a)}</p>`).join("")}`:""}
      <div class="field"><label>每日成本上限 USD（0=不限，80%/100% 警戒進 Inbox）</label>
        <input id="bdDaily" type="number" step="0.5" min="0" value="${bd.dailyCostLimit||0}"></div>
      <div class="field"><label>每月成本上限 USD（0=不限）</label>
        <input id="bdMonthly" type="number" step="1" min="0" value="${bd.monthlyCostLimit||0}"></div>
      <div class="field"><label>每日 token 上限（0=不限）</label>
        <input id="bdTokens" type="number" step="10000" min="0" value="${bd.dailyTokenLimit||0}"></div>
    </div>
    </details>
    <details class="card set-group"><summary>${t("security")}</summary><div>
      <p class="muted small">閒置鎖定需先在「設定＞資料＞加密憑證庫」建立憑證庫，解鎖用主密碼。token 輪替後舊 token 立即失效，本頁自動更新。</p>
      <div class="field"><label>閒置鎖定分鐘（0=關）</label>
        <input id="secIdle" type="number" min="0" value="${sec.idleLockMinutes||0}"></div>
      <div class="field"><label>token 自動輪替小時（0=關）</label>
        <input id="secRotate" type="number" min="0" value="${sec.tokenRotateHours||0}"></div>
      <div class="field"><label>排程併發上限</label>
        <input id="schedConc" type="number" min="1" max="16" value="${s.scheduleConcurrency||3}"></div>
      <div class="field"><label>回收桶自動清理天數（0=不自動清）</label>
        <input id="trashDays" type="number" min="0" value="${s.trashRetentionDays??30}"></div>
      <div class="row"><button class="btn" id="rotateNow">立即輪替 token</button></div>
    </div></details>`;
}
/*P5*/
function bindV12Settings(){
  const saveV12=async(patch)=>{await put("/api/v12/settings",patch);toast(t("saved"))};
  const saveTg=()=>guard(saveV12({telegram:{
    enabled:$("#tgEnabled").checked,credentialRef:$("#tgCredRef").value.trim(),
    allowedChatIds:$("#tgChats").value.split(",").map(x=>x.trim()).filter(Boolean),
    apiBase:$("#tgBase").value.trim()||"https://api.telegram.org"}}));
  ["tgEnabled","tgCredRef","tgChats","tgBase"].forEach(id=>{const el=$("#"+id);if(el)el.onchange=saveTg});
  const tgTestEl=$("#tgTest");if(tgTestEl)tgTestEl.onclick=async()=>{
    try{const r=await post("/api/v12/telegram/test",{});toast(r.message)}
    catch(e){toast(e.message,"error")}};
  const saveMedia=()=>guard(saveV12({media:{
    imageEndpoint:$("#imgEndpoint").value.trim(),imageModel:$("#imgModel").value.trim(),
    imageCredentialRef:$("#imgCredRef").value.trim(),ttsEngine:$("#ttsEngine").value,
    ttsVoice:$("#ttsVoice").value.trim(),ttsRate:+$("#ttsRate").value||1}})
    .then(()=>{store.set("ttsVoice",$("#ttsVoice").value.trim());
      store.set("ttsRate",String(+$("#ttsRate").value||1))}));
  ["imgEndpoint","imgModel","imgCredRef","ttsEngine","ttsVoice","ttsRate"]
    .forEach(id=>$("#"+id).onchange=saveMedia);
  $("#ttsTest").onclick=async()=>{
    try{const r=await post("/api/v12/media/tts",{text:"喵斯本地語音合成測試"});
      toast(r.message+"（"+r.path+"）")}
    catch(e){toast(e.message,"error")}};
  $("#imgTest").onclick=async()=>{
    try{const r=await post("/api/v12/media/image",{prompt:"a cute cat assistant, flat illustration"});
      toast(r.message)}
    catch(e){toast(e.message,"error")}};
  const saveBudget=()=>guard(saveV12({budget:{
    dailyCostLimit:+$("#bdDaily").value||0,monthlyCostLimit:+$("#bdMonthly").value||0,
    dailyTokenLimit:+$("#bdTokens").value||0}}));
  ["bdDaily","bdMonthly","bdTokens"].forEach(id=>$("#"+id).onchange=saveBudget);
  const saveSec=()=>guard(saveV12({
    security:{idleLockMinutes:+$("#secIdle").value||0,tokenRotateHours:+$("#secRotate").value||0},
    scheduleConcurrency:+$("#schedConc").value||3,
    trashRetentionDays:+$("#trashDays").value||0}));
  ["secIdle","secRotate","schedConc","trashDays"].forEach(id=>$("#"+id).onchange=saveSec);
  $("#rotateNow").onclick=async()=>{
    const r=await post("/api/v12/security/rotate-token",{});
    token=r.token;replaceUrl(null,"","/?"+["to","ken"].join("")+"="+encodeURIComponent(token));
    connectSSE();toast(r.message)};
}
async function renderVaultSection(body,seq){
  if(!body)return;
  let d=null;
  try{d=await get("/api/v12/vault")}catch(e){
    if(seq!==undefined&&seq!==state.setSeq)return;
    setHtml(body,`<h4>${t("vault")}</h4>`+errorCard(e.message));
    bindRetry(body,()=>renderVaultSection(body,seq));return;
  }
  if(seq!==undefined&&seq!==state.setSeq)return;
  setHtml(body,"");
  const wrap=mkEl("div");
  setHtml(wrap,vaultSectionHtml(d));
  appendTo(body,wrap);
  bindVaultSection();
}
/*P5*/
function vaultSectionHtml(d){
  return `
    <h4>${t("vault")}</h4>
    <div class="card">
      <p class="muted small">主密碼加密庫（XChaCha20-Poly1305）。MCP/ntfy/Telegram/媒體密鑰存這裡，設定檔只寫 vault:名稱引用；條目值不會以明文顯示。</p>
      ${vaultAutoUnlockHtml(d)}
      ${!d.exists?`
        <div class="field"><label>${t("masterPass")}（至少 8 字元，遺失無法還原）</label>
          <input id="vaultPass" type="password" autocomplete="new-password"></div>
        <button class="btn primary" id="vaultCreate">建立憑證庫</button>`
      :!d.unlocked?`
        <div class="field"><label>${t("masterPass")}</label>
          <input id="vaultPass" type="password" autocomplete="current-password"></div>
        <button class="btn primary" id="vaultUnlock">${t("unlock")}</button>`
      :`
        <div class="row"><span class="pill ok">已解鎖</span><span class="grow"></span>
          <button class="btn" id="vaultLock">鎖定</button></div>
        ${(d.entries||[]).length?d.entries.map(e=>`
          <div class="list-row"><span class="grow"><strong>${esc(e.name)}</strong>
            <span class="pill">${esc({generic:"一般",mcp:"MCP",ntfy:"ntfy",telegram:"Telegram",media:"媒體",oauth:"OAuth"}[e.kind]||e.kind)}</span>
            <span class="pill ${e.permission==="ask"?"warn":"ok"}">${esc({ask:"先問我",allow:"允許"}[e.permission]||e.permission)}</span><br>
            <span class="muted small">${esc(e.masked)} · ${e.length} 字 · 引用 vault:${esc(e.name)}</span></span>
            <button class="btn danger" data-vaultdel="${esc(e.name)}">${t("delete")}</button></div>`).join("")
          :'<p class="muted small">尚無條目</p>'}
        <div class="field"><label>條目名稱（英數/-/_/.）</label><input id="vaultName" placeholder="telegram-bot"></div>
        <div class="field"><label>種類</label><select id="vaultKind">
          ${[["generic","一般"],["mcp","MCP"],["ntfy","ntfy"],["telegram","Telegram"],["media","媒體"],["oauth","OAuth"]].map(([v,l])=>`<option value="${v}">${l}</option>`).join("")}</select></div>
        <div class="field"><label>值（只存加密庫，不顯示）</label>
          <input id="vaultValue" type="password" autocomplete="off"></div>
        <div class="field"><label>權限（先問我＝每次使用跳核准卡）</label>
          <select id="vaultPerm"><option value="ask">先問我</option><option value="allow">允許</option></select></div>
        <button class="btn primary" id="vaultAdd">新增/更新條目</button>`}
    </div>
    <h4>匯入聊天匯出 ZIP</h4>
    <div class="card">
      <p class="small">ChatGPT / Claude 匯出 ZIP（conversations.json）、Gemini Takeout（MyActivity.json）。對話以封存狀態匯入，並萃取使用者訊息進記憶。</p>
      <button class="btn" id="chatZipBtn">選擇匯出 ZIP</button>
      <div id="chatZipOut" class="muted small" style="margin-top:8px"></div>
    </div>`;
}
/*P5*/
/* 自動解鎖狀態列：已啟用/未啟用/上次失敗原因/不可用原因都明講，
   不讓使用者猜為什麼每次重開都要輸主密碼。 */
function vaultAutoUnlockHtml(d){
  const au=d.autoUnlock||{};
  if(!d.exists)return `<p class="muted small">建立憑證庫後會詢問是否「記住這台裝置自動解鎖」：同意一次，之後更新/重開 Meowse 免重輸主密碼（主密碼由作業系統保管、綁這台裝置的 OS 帳號）。</p>`;
  let status;
  if(!au.available)status=`自動解鎖不可用：${esc(au.unavailableReason||au.backend||"")}`;
  else if(au.enabled&&au.needsRepair)status=`⚠ 自動解鎖已啟用，但上次自動解鎖失敗：${esc(au.lastReason||"原因不明")}`;
  else if(au.enabled)status=`✓ 自動解鎖已啟用（${esc(au.backend||"OS keychain")}，綁這台裝置的 OS 帳號）：更新或重開 Meowse 免重輸主密碼。`;
  else status=`自動解鎖未啟用：每次更新或重開 Meowse 都要重輸主密碼（解鎖狀態只存記憶體）。啟用後主密碼由 ${esc(au.backend||"OS keychain")} 保管、綁這台裝置的 OS 帳號，之後免重輸。`;
  const btns=[];
  if(au.available&&d.unlocked&&!au.enabled)
    btns.push(`<button class="btn primary" id="vaultKeychainEnable">記住這台裝置自動解鎖</button>`);
  if(au.available&&d.unlocked&&au.enabled&&au.needsRepair)
    btns.push(`<button class="btn primary" id="vaultKeychainEnable">重新啟用自動解鎖（修復）</button>`);
  if(au.enabled)
    btns.push(`<button class="btn" id="vaultKeychainDisable">停用自動解鎖</button>`);
  if(au.available&&!d.unlocked&&!au.enabled)
    btns.push(`<span class="muted small">輸入主密碼解鎖後即可啟用。</span>`);
  return `<div class="card" style="margin:8px 0"><p class="small" style="margin:0">${status}</p>${
    btns.length?`<div class="row" style="margin-top:8px">${btns.join("")}</div>`:""}</div>`;
}
/*P5*/
/* 首次建立/解鎖成功後主動詢問一次（預設建議啟用、需同意；
   選取消記 declined，之後不再主動問，設定頁仍可啟用）。
   已啟用但上次失敗時改問是否重新啟用修復。 */
async function maybePromptVaultAutoUnlock(au){
  if(!au||(!au.shouldPrompt&&!(au.needsRepair&&!au.declined)))return;
  const repair=!au.shouldPrompt;
  const yes=await confirmDialog(
    repair?"重新啟用自動解鎖？":"記住這台裝置，之後自動解鎖？",
    (repair?`上次自動解鎖失敗：${au.lastReason||"原因不明"}\n\n`:"")+
    `啟用後，主密碼會由作業系統保管（${au.backend||"OS keychain"}，綁這台裝置目前的 OS 帳號），之後更新或重開 Meowse 都不用再輸入主密碼。\n\n`+
    `代價：能登入這個 OS 帳號的人，也能讓 Meowse 解鎖憑證庫（條目權限「先問我」仍會跳核准卡）。共用電腦請選取消。\n\n`+
    `選「取消」之後不再主動詢問，隨時可在設定＞資料啟用。`,
    repair?"重新啟用":"啟用自動解鎖");
  try{
    const r=await post("/api/v12/vault/keychain",yes?{enable:true}:{decline:true});
    toast(r.message);
  }catch(e){toast(e.message,"error")}
}
/*P5*/
function bindVaultSection(){
  const create=$("#vaultCreate");
  if(create)create.onclick=async()=>{
    try{const r=await post("/api/v12/vault/create",{passphrase:$("#vaultPass").value});
      toast(r.message);guard(renderSetPane());
      await maybePromptVaultAutoUnlock(r.autoUnlock);guard(renderSetPane())}
    catch(e){toast(e.message,"error")}};
  const unlock=$("#vaultUnlock");
  if(unlock)unlock.onclick=async()=>{
    try{const r=await post("/api/v12/vault/unlock",{passphrase:$("#vaultPass").value});
      toast(r.message);guard(renderSetPane());
      await maybePromptVaultAutoUnlock(r.autoUnlock);guard(renderSetPane())}
    catch(e){toast(e.message,"error")}};
  const lock=$("#vaultLock");
  if(lock)lock.onclick=async()=>{await post("/api/v12/vault/lock",{});guard(renderSetPane())};
  const kcOn=$("#vaultKeychainEnable");
  if(kcOn)kcOn.onclick=async()=>{
    try{const r=await post("/api/v12/vault/keychain",{enable:true});
      toast(r.message);guard(renderSetPane())}
    catch(e){toast(e.message,"error")}};
  const kcOff=$("#vaultKeychainDisable");
  if(kcOff)kcOff.onclick=async()=>{
    if(!await confirmDialog("停用自動解鎖？",
      "停用後會清除作業系統保管的主密碼，之後每次更新或重開 Meowse 都要手動輸入主密碼。隨時可在這裡再啟用。",
      "停用"))return;
    try{const r=await post("/api/v12/vault/keychain",{enable:false});
      toast(r.message);guard(renderSetPane())}
    catch(e){toast(e.message,"error")}};
  const add=$("#vaultAdd");
  if(add)add.onclick=async()=>{
    try{await post("/api/v12/vault/entries",{
      name:$("#vaultName").value.trim(),kind:$("#vaultKind").value,
      value:$("#vaultValue").value,permission:$("#vaultPerm").value});
      toast("條目已存入加密庫");guard(renderSetPane())}
    catch(e){toast(e.message,"error")}};
  $$("#setBody [data-vaultdel]").forEach(b=>b.onclick=async()=>{
    if(await confirmDialog("刪除憑證條目？",b.dataset.vaultdel,t("delete"))){
      await del("/api/v12/vault/entries/"+encodeURIComponent(b.dataset.vaultdel));
      guard(renderSetPane())}});
  const zipBtn=$("#chatZipBtn");
  if(zipBtn)zipBtn.onclick=()=>{
    const inp=mkEl("input");inp.type="file";inp.accept=".zip";
    inp.onchange=async()=>{
      const f=inp.files[0];if(!f)return;
      const buf=await f.arrayBuffer();
      let bin="";const bytes=new Uint8Array(buf);
      for(let i=0;i<bytes.length;i+=8192)bin+=String.fromCharCode(...bytes.subarray(i,i+8192));
      try{
        const r=await post("/api/v12/import/chat-zip",{data:btoa(bin)});
        $("#chatZipOut").textContent=r.message;toast("匯入完成");
      }catch(e){$("#chatZipOut").textContent="匯入失敗："+e.message}
    };
    inp.click();
  };
}
function showLockScreen(){
  if($("#lockOverlay"))return;
  const div=mkEl("div");
  div.id="lockOverlay";
  div.style.cssText="position:fixed;inset:0;background:var(--bg);z-index:200;display:flex;align-items:center;justify-content:center";
  setHtml(div,`<div class="card" style="max-width:360px;width:92vw;text-align:center">
    <h2>🔒 ${t("lockTitle")}</h2>
    <p class="muted small">閒置鎖定已啟動，輸入憑證庫主密碼解鎖。</p>
    <div class="field"><input id="lockPass" type="password" placeholder="${t("masterPass")}" autocomplete="current-password"></div>
    <button class="btn primary" id="lockUnlock" style="width:100%">${t("unlock")}</button>
    <p id="lockErr" class="small" style="color:var(--danger)"></p></div>`);
  appendTo(docBody(),div);
  $("#lockUnlock").onclick=async()=>{
    try{
      const r=await post("/api/v12/security/unlock",{passphrase:$("#lockPass").value});
      div.remove();toast("已解鎖");guard(loadStatus());
      await maybePromptVaultAutoUnlock(r.autoUnlock);
    }catch(e){$("#lockErr").textContent=e.message}
  };
  $("#lockPass").focus();
}

function setHelp(body){
  setHtml(body,`
    <h3>說明與支援</h3>
    <div class="card">
      <div class="list-row"><span class="grow"><strong>回報問題</strong><br>
        <span class="muted small">把問題寫成訊息交給喵斯診斷（會附上檢查結果）</span></span>
        <button class="btn" id="reportBtn">回報</button></div>
      <div class="list-row"><span class="grow"><strong>檢查哪裡卡住</strong><br>
        <span class="muted small">AI 引擎、模型、連接器、瀏覽器、工具包是否就緒；卡住時給你下一步</span></span>
        <button class="btn" id="helpDoctor">檢查</button></div>
      <div class="list-row"><span class="grow"><strong>鍵盤快捷鍵</strong></span>
        <button class="btn" onclick="closeSettings();showShortcuts()">查看</button></div>
      <div id="helpOut" style="margin-top:10px"></div>
    </div>
    <p class="muted small">本地版無雲端客服中心；文件在專案 docs/（parity、ui-parity、mcp、browser）。</p>`);
  $("#reportBtn").onclick=()=>{closeSettings();switchView("chat");
    input.value="我要回報一個問題：";input.focus()};
  $("#helpDoctor").onclick=async()=>{
    const out=$("#helpOut");setHtml(out,skeleton());
    try{const d=await get("/api/doctor");setHtml(out,doctorHtml(d)+fixStepsHtml(d));bindFixButtons(out)}
    catch(e){setHtml(out,errorCard(e.message));bindRetry(out,()=>$("#helpDoctor").click())}};
}
function setLegal(body){
  setHtml(body,`
    <h3>法務資訊</h3>
    <div class="card">
      <p class="small">Meowse 是本地開源工具（MIT），與 Meta / Muse 無隸屬關係；介面與功能形狀依 Muse 公開文件對齊，名字與頭像為 Meowse 自有。</p>
      <p class="small">模型推理由你自己的 Pi provider 提供，適用該 provider 的條款與隱私政策。資料只存本機資料目錄；對外傳送（寄信、發布、付款）一律先經你核准，付款由你接管。</p>
      <p class="muted small">雲端專屬功能（帳號 connectors、Wallet、原生 push、公開分享連結等）本地做不到，逐項原因見 docs/ui-parity.zh-TW.md 與 docs/parity.zh-TW.md。</p>
    </div>`);
}
