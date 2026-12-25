/* ============ Settings dialog ============ */
const SET_PANES=[["general","setGeneral","gear"],["browser","setBrowser","globe"],["connectors","setConnectors","chat"],
  ["permissions","setPermissions","check"],["network","setNetwork","globe"],["share","setShare","ideas"],["data","setData","library"],["help","setHelp","ideas"],["legal","setLegal","file"]];
function openSettings(pane){
  state.setPane=pane||"general";
  $("#settingsOverlay").classList.add("open");
  renderSetNav();guard(renderSetPane());
}
function closeSettings(){$("#settingsOverlay").classList.remove("open")}
fxOn($("#settingsOverlay"),"click",e=>{if(e.target.id==="settingsOverlay")closeSettings()});
function renderSetNav(){
  /* v0.21 常用層：常用分頁置頂，其餘收在「全部設定」 */
  const common=["general","connectors","network","share"];
  const btn=([v,l,ic])=>`<button data-setpane="${v}" class="${state.setPane===v?"active":""}"
    ${state.setPane===v?'aria-current="page"':""}>${icon(ic,17)}${t(l)}</button>`;
  setHtml($("#setNav"),"<h2>"+t("settings")+"</h2>"
    +`<div class="set-nav-group">常用</div>`
    +SET_PANES.filter(([v])=>common.includes(v)).map(btn).join("")
    +`<div class="set-nav-group">全部設定</div>`
    +SET_PANES.filter(([v])=>!common.includes(v)).map(btn).join("")
    +`<div style="margin-top:16px"><button id="setClose">${icon("x",17)}${t("close")}</button></div>`);
  $$("#setNav [data-setpane]").forEach(b=>b.onclick=()=>{state.setPane=b.dataset.setpane;renderSetNav();guard(renderSetPane())});
  $("#setClose").onclick=closeSettings;
}
async function renderSetPane(){
  const seq=++state.setSeq;
  const body=$("#setBody");setHtml(body,skeleton());
  const pane=state.setPane;
  try{
    if(pane==="general")await setGeneral(body,seq);
    else if(pane==="browser")await setBrowser(body,seq);
    else if(pane==="connectors")await setConnectors(body,seq);
    else if(pane==="permissions")await setPermissions(body,seq);
    else if(pane==="network")await setNetwork(body,seq);
    else if(pane==="share")await setShare(body,seq);
    else if(pane==="data")setData(body,seq);
    else if(pane==="help")setHelp(body);
    else setLegal(body);
  }catch(e){
    if(seq!==state.setSeq)return;
    setHtml(body,errorCard(e.message));bindRetry(body,renderSetPane);
  }
}
function applyTheme(){
  const t=state.config.theme||state.identity.theme||"light";
  const dark=t==="dark"||(t==="system"&&matchMedia("(prefers-color-scheme: dark)").matches);
  docRoot().dataset.theme=dark?"dark":"light";
  if(state.config.accent)docRoot().style.setProperty("--accent",state.config.accent);
}
/* ============ v0.20 分享與範本 ============ */
function downloadJson(name,obj){
  const blob=new Blob([JSON.stringify(obj,null,2)],{type:"application/json"});
  const a=mkEl("a");a.href=URL.createObjectURL(blob);
  a.download=name;a.click();later(()=>URL.revokeObjectURL(a.href),4000);
}
function downloadText(name,text){
  const blob=new Blob([text],{type:"text/markdown;charset=utf-8"});
  const a=mkEl("a");a.href=URL.createObjectURL(blob);
  a.download=name;a.click();later(()=>URL.revokeObjectURL(a.href),4000);
}
async function pickPackageFile(){
  return new Promise(resolve=>{
    const input=mkEl("input");
    input.type="file";input.accept=".json,application/json";
    input.onchange=async()=>{
      const f=input.files&&input.files[0];
      if(!f){resolve(null);return}
      try{resolve(JSON.parse(await f.text()))}
      catch(e){toast("讀不到這個分享包，檔案可能損壞，請對方重新匯出再傳","error");resolve(null)}
    };
    input.oncancel=()=>resolve(null);
    input.click();
  });
}
const SHARE_SECTION_LABEL={appearance:"外觀",identity:"助理身分",feed:"Feed",proactive:"主動性",
  notifications:"通知",models:"模型",locale:"時區",permissions:"權限",browser:"瀏覽器權限（舊）",model:"模型與時區（舊）"};
const SHARE_SECTION_DESC={appearance:"主題、主題色",identity:"助理名字、個性、頭像",
  feed:"Feed 需求與偏好",proactive:"主動訊息開關與頻率",notifications:"通知分類與免打擾",
  models:"模型分工（深入/快速）",locale:"時區與語言",permissions:"權限與核准設定",
  browser:"舊版瀏覽器權限",model:"舊版模型與時區"};
/* v0.21 設定匯入逐區段勾選：回傳選取的 section 名稱陣列，取消回 null。
   注意後端 sections=[] 代表全部匯入，所以 0 選時按鈕停用、永不送出空陣列。 */
function sectionPickDialog(sections,detail){
  return new Promise(res=>{
    beginModal(res,null);
    const summary=name=>{
      const d=detail&&detail[name];
      if(!d||typeof d!=="object")return "";
      const n=Object.keys(d).length;
      return n?`（${n} 個設定值）`:""};
    modal(`<h2>匯入設定同步包</h2>
      <p class="muted small">勾選要匯入的區段，沒勾的維持你目前的設定。不含任何憑證。</p>
      <div class="row" style="margin:6px 0">
        <button class="btn" id="secAll">全選</button>
        <button class="btn" id="secNone">全不選</button>
        <span class="muted small" id="secCount" role="status" aria-live="polite"></span></div>
      <div>${sections.map(name=>`
        <label class="sec-check"><input type="checkbox" data-sec="${esc(name)}" checked
          aria-label="匯入${esc(SHARE_SECTION_LABEL[name]||name)}">
          <span class="grow"><strong>${esc(SHARE_SECTION_LABEL[name]||name)}</strong>${esc(summary(name))}<br>
          <span class="muted small">${esc(SHARE_SECTION_DESC[name]||"")}</span></span></label>`).join("")}
      </div>
      <div class="row" style="justify-content:flex-end;margin-top:18px">
        <button class="btn" id="secNo">取消</button>
        <button class="btn primary" id="secYes">匯入所選</button></div>`);
    const boxes=$$("#modalBox [data-sec]");
    const sync=()=>{
      const n=boxes.filter(b=>b.checked).length;
      $("#secCount").textContent=`已選 ${n} / ${boxes.length} 段`;
      $("#secYes").disabled=n===0;
      $("#secYes").textContent=n?`匯入所選（${n} 段）`:"匯入所選"};
    boxes.forEach(b=>b.onchange=sync);
    $("#secAll").onclick=()=>{boxes.forEach(b=>b.checked=true);sync()};
    $("#secNone").onclick=()=>{boxes.forEach(b=>b.checked=false);sync()};
    $("#secNo").onclick=()=>settleModal(null);
    $("#secYes").onclick=()=>settleModal(boxes.filter(b=>b.checked).map(b=>b.dataset.sec));
    sync();
    const first=boxes[0];if(first)first.focus();
  });
}
function shareHtml(tpl,pending,mcp,conns,connOptions){
  return `
    <h3>分享與範本</h3>
    <p class="muted small">範本一鍵建立、分享包匯出前自動掃描攔截密鑰、匯入先預覽確認。認證只存加密憑證庫，永遠不進分享包。</p>
    ${pending.pending&&pending.pending.length?`
    <h4>待匯入的分享包（${pending.pending.length}）</h4>
    <div class="card">${pending.pending.map(p=>`
      <div class="set-row"><span class="grow"><strong>${esc(p.label||"分享包")}</strong><br>
      <span class="muted small">來自 ${esc(p.from||"對方")} · ${esc(p.packageKind||"")} ${esc(p.packageName||"")}</span></span>
      <button class="btn primary" data-pending-import="${esc(p.id)}">預覽匯入</button>
      <button class="btn" data-pending-del="${esc(p.id)}">丟棄</button></div>`).join("")}
      <p class="muted small">對方助理傳來的分享包不會自動安裝，預覽確認後才匯入。</p></div>`:""}
    <h4>依情境選（推薦組合）</h4>
    <p class="muted small">你比較像哪一種？，下面直接給一組配好的範本，不用自己在列表裡拼。</p>
    <div class="scn-grid" role="group" aria-label="依情境選範本">
      ${[["manager","我是主管","會議、簡報與專案進度一次顧好"],
         ["engineer","我是工程師","待辦、專案與閱讀整理"],
         ["newbie","我是新手","先從每日簡報與習慣開始"]]
        .map(([k,l,d])=>`<button class="scn-card" data-scn="${k}" aria-pressed="false">
          <strong>${l}</strong><span>${d}</span></button>`).join("")}
    </div>
    <div id="scnRec"></div>
    <h4>Space 範本藝廊</h4>
    <p class="muted small">每個範本都能直接用，內含示範資料，可清除後換成你的。建立後也能在對話裡請喵斯改標題、顏色或內容。</p>
    <div class="tpl-grid">${tpl.spaces.map(s=>`
      <div class="tpl-card" style="--tpl:${esc(s.accent)}">
        <div class="tpl-head"><strong>${esc(s.name)}</strong></div>
        <p>${esc(s.tagline)}</p>
        <div class="tpl-chips">${s.features.map(f=>`<span>${esc(f)}</span>`).join("")}</div>
        <button class="btn primary" data-tpl-space="${esc(s.key)}">一鍵建立</button>
      </div>`).join("")}</div>
    <div class="card">
      <div class="set-row"><span class="grow"><strong>匯入 Space 分享包</strong><br>
      <span class="muted small">別人分享的 Space，先預覽再匯入，不覆寫既有 Space。</span></span>
      <button class="btn" id="shareSpaceImport">選擇分享包檔案</button></div>
      <div id="shareSpaceResult"></div>
    </div>
    ${shareBotHtml(tpl)}
    ${shareConnHtml(mcp,conns,connOptions)}
`;
}
/*P5*/
function shareConnHtml(mcp,conns,connOptions){
  return `    <h4>連接器分享</h4>
    <div class="card">
      <p class="muted small">把你建立的連接器分享給別人：分享包不含任何認證，對方匯入後在 UI 填自己的認證（存加密憑證庫、遮罩顯示），熱載入生效不用重啟。</p>
      ${(mcp.servers||[]).length?(mcp.servers||[]).map(s=>`
      <div class="set-row"><span class="grow"><strong>${esc(s.name)}</strong>
      <span class="muted small">${esc(s.transport||"")} · ${s.enabled?"已啟用":"已停用"}</span></span>
      <button class="btn" data-conn-export="${esc(s.name)}">匯出分享包</button>
      <button class="btn" data-conn-send="${esc(s.name)}" ${conns.length?"":"disabled"}>傳給對方助理</button></div>`).join("")
      :`<p class="muted">尚無連接器，先到「連接器」分頁新增。</p>`}
      <div class="set-row"><span class="grow"><strong>匯入連接器分享包</strong><br>
      <span class="muted small">先預覽權限與連線位址，確認後填認證匯入。</span></span>
      <button class="btn" id="shareConnImport">選擇分享包檔案</button></div>
      <div class="set-row"><span class="grow"><label>傳送對象</label></span>
      <select id="shareConnTarget">${connOptions}</select></div>
      <div id="shareConnResult"></div>
    </div>
    <h4>技能熱重載</h4>
    <div class="card">
      <div class="set-row"><span class="grow"><strong>重新載入技能</strong><br>
      <span class="muted small">改完 SKILL.md 後按這裡（或直接編輯檔案也會自動偵測）：進行中對話下一回合即生效，不用重啟、不用開新對話。載入錯誤會直接顯示。</span></span>
      <button class="btn primary" id="shareSkillReload">重新載入</button></div>
      <div id="shareSkillResult"></div>
    </div>
    <h4>設定同步與診斷</h4>
    <div class="card">
      <div class="set-row"><span class="grow"><strong>設定同步包</strong><br>
      <span class="muted small">匯出全部設定（不含憑證、token、Network 身分）；匯入時逐段預覽勾選。</span></span>
      <button class="btn" id="shareSettingsExport">匯出設定</button>
      <button class="btn" id="shareSettingsImport">匯入設定</button></div>
      <div class="set-row"><span class="grow"><strong>去敏診斷包</strong><br>
      <span class="muted small">版本、檢查摘要、最近錯誤類別；不含密鑰、對話原文與個人資料。回報問題時附上這個。</span></span>
      <button class="btn" id="shareDiagnostic">產生診斷包</button></div>
      <div id="shareMiscResult"></div>
    </div>
`;
}
/*P5*/
function shareBotHtml(tpl){
  return `    <h4>Bot／助理範本</h4>
    <div class="tpl-grid">${tpl.bots.map(b=>`
      <div class="tpl-card" style="--tpl:${esc(b.accent)}">
        <div class="tpl-head"><span class="tpl-emoji">${esc(b.emoji)}</span><strong>${esc(b.name)}</strong></div>
        <p>${esc(b.tagline)}</p>
        <p class="muted small">${esc(b.persona.personality)}</p>
        <div class="tpl-chips"><span>${b.skillCount} 個技能</span><span>${b.scheduleCount} 個排程</span>
        ${b.samplePrompts.map(p=>`<span>「${esc(p)}」</span>`).join("")}</div>
        <button class="btn primary" data-tpl-bot="${esc(b.key)}">套用這個助理</button>
      </div>`).join("")}</div>
    <div class="card">
      <div class="set-row"><span class="grow"><strong>匯出我的 Bot 範本</strong><br>
      <span class="muted small">人設＋技能＋排程打包；不含密鑰、記憶、對話與個人資料，匯出前掃描。</span></span>
      <button class="btn" id="shareBotExport">匯出</button>
      <button class="btn" id="shareBotImport">匯入 Bot 包</button></div>
      <div id="shareBotResult"></div>
    </div>
    <h4>排程範本</h4>
    <div class="tpl-grid">${tpl.schedules.map(s=>`
      <div class="tpl-card" style="--tpl:var(--accent)">
        <div class="tpl-head"><strong>${esc(s.name)}</strong></div>
        <p>${esc(s.description)}</p>
        <div class="tpl-chips"><span>${esc(s.expr)}</span><span>輸出：${esc({feed:"Feed",inbox:"收件匣",chat:"對話",ideas:"Ideas"}[s.target]||s.target)}</span></div>
        <div class="row"><input class="tpl-expr" data-expr-for="${esc(s.key)}" value="${esc(s.expr)}" aria-label="排程時間（cron）">
        <button class="btn primary" data-tpl-sched="${esc(s.key)}">一鍵套用</button></div>
      </div>`).join("")}</div>
`;
}
function bindShareScenarios(tpl){
  /* v0.21 情境推薦組合：以範本 key 對應，後端清單沒有的自動略過不假裝 */
  const SCENARIOS={
    manager:{label:"主管組合",spaces:["meeting-notes","daily-brief","project-board"],
      bots:["meeting-secretary"],schedules:["meeting-reminder","daily-wrap"]},
    engineer:{label:"工程師組合",spaces:["todo-focus","project-board","reading-shelf"],
      bots:["project-driver"],schedules:["focus-plan","overdue-patrol"]},
    newbie:{label:"新手組合",spaces:["daily-brief","habit-garden","todo-focus"],
      bots:["morning-editor"],schedules:["daily-wrap"]}};
  const scnItems=sc=>{
    const items=[];
    for(const k of sc.spaces){const t=tpl.spaces.find(x=>x.key===k);
      if(t)items.push({kind:"space",key:k,name:t.name,desc:t.tagline,act:"建立"})}
    for(const k of sc.bots){const t=tpl.bots.find(x=>x.key===k);
      if(t)items.push({kind:"bot",key:k,name:t.name+"（助理範本）",desc:t.tagline,act:"套用"})}
    for(const k of sc.schedules){const t=tpl.schedules.find(x=>x.key===k);
      if(t)items.push({kind:"schedule",key:k,name:t.name+"（排程）",desc:t.description,act:"套用",expr:t.expr})}
    return items};
  const scnApply=async(it)=>{
    if(it.kind==="space")return post("/api/v20/spaces/create",{template:it.key});
    if(it.kind==="bot")return post("/api/v20/bot/apply-template",{key:it.key,applyPersona:true});
    return post("/api/v20/schedule-templates/apply",{key:it.key,expr:it.expr})};
  $$("#setBody [data-scn]").forEach(b=>b.onclick=()=>{
    $$("#setBody [data-scn]").forEach(x=>x.setAttribute("aria-pressed",String(x===b)));
    const sc=SCENARIOS[b.dataset.scn],items=scnItems(sc),box=$("#scnRec");
    setHtml(box,`<div class="scn-rec"><div class="set-row" style="border:0">
      <span class="grow"><strong>${esc(sc.label)}</strong><br>
      <span class="muted small">逐項建立，或一次全部建立；助理範本會套用人設，同名技能/排程跳過不覆寫。</span></span>
      <button class="btn primary" id="scnAll">一次建立全部（${items.length}）</button></div>
      ${items.map((it,i)=>`<div class="set-row"><span class="grow"><strong>${esc(it.name)}</strong><br>
        <span class="muted small">${esc(it.desc||"")}</span></span>
        <span class="muted small" data-scn-state="${i}"></span>
        <button class="btn" data-scn-item="${i}">${it.act}</button></div>`).join("")}</div>`);
    const mark=(i,txt)=>{const el=box.querySelector(`[data-scn-state="${i}"]`);
      if(el)el.textContent=txt;
      const btn=box.querySelector(`[data-scn-item="${i}"]`);
      if(btn&&txt.startsWith("✓"))btn.disabled=true};
    items.forEach((it,i)=>{
      box.querySelector(`[data-scn-item="${i}"]`).onclick=()=>guard((async()=>{
        if(it.kind==="bot"&&!await confirmDialog("套用這個助理範本？",
          "會套用人設（名稱/個性/頭像）、匯入技能並建立排程；同名跳過不覆寫。","套用"))return;
        mark(i,"處理中…");
        try{const r=await scnApply(it);mark(i,"✓ 已完成");toast(r.message||"已完成")}
        catch(e){mark(i,"✗ "+e.message)}
      })())});
    $("#scnAll").onclick=()=>guard((async()=>{
      if(!await confirmDialog("一次建立全部推薦？",
        `${sc.label}共 ${items.length} 項，含助理範本人設套用；失敗的項目會逐項標示，不會假裝成功。`,"全部建立"))return;
      let ok=0;
      for(let i=0;i<items.length;i++){
        mark(i,"處理中…");
        try{await scnApply(items[i]);mark(i,"✓ 已完成");ok++}
        catch(e){mark(i,"✗ "+e.message)}
      }
      toast(`推薦組合完成 ${ok} / ${items.length} 項`,ok===items.length?"info":"error");
    })());
    box.scrollIntoView({behavior:"smooth",block:"nearest"});
  });
}
function bindShareTemplates(){
  $$("#setBody [data-tpl-space]").forEach(b=>b.onclick=()=>guard((async()=>{
    const r=await post("/api/v20/spaces/create",{template:b.dataset.tplSpace});
    toast(r.message);closeSettings();state.libSection="spaces";
    switchView("library");await loadLibrary();guard(previewSpace(r.path));
  })()));
  $$("#setBody [data-tpl-bot]").forEach(b=>b.onclick=()=>guard((async()=>{
    if(!await confirmDialog("套用這個助理範本？",
      "會套用人設（名稱/個性/頭像）、匯入技能並建立排程；同名技能與排程跳過不覆寫。","套用"))return;
    const r=await post("/api/v20/bot/apply-template",{key:b.dataset.tplBot,applyPersona:true});
    toast(r.message);guard(renderSetPane());
  })()));
  $$("#setBody [data-tpl-sched]").forEach(b=>b.onclick=()=>guard((async()=>{
    const expr=$(`#setBody [data-expr-for="${b.dataset.tplSched}"]`).value.trim();
    const r=await post("/api/v20/schedule-templates/apply",{key:b.dataset.tplSched,expr});
    toast(r.message);
  })().catch(e=>toast(e.message,"error"))));
}
async function importSharePackage(pkg,result){
    if(!pkg){toast("分享包內容為空或已損壞，未匯入","error");return false}
    try{
      if(pkg.kind==="meowse-space"){
        const pv=await post("/api/v20/spaces/preview",{package:pkg});
        if(!await confirmDialog("匯入這個 Space？",
          `名稱：${pv.name||"未命名"}；大小 ${Math.round(pv.htmlBytes/1024)} KB；${pv.includesRecords?`含 ${pv.recordCount} 筆資料`:"不含資料（只有版面設定）"}。${(pv.warnings||[]).join(" ")}`,"匯入"))return;
        const r=await post("/api/v20/spaces/import",{package:pkg});
        toast(r.message);closeSettings();state.libSection="spaces";
        switchView("library");await loadLibrary();guard(previewSpace(r.path));
      }else if(pkg.kind==="meowse-connector"){
        const pv=await post("/api/v20/connector/preview",{package:pkg});
        const fields=pv.credentialFields||[];
        const warn=(pv.warnings||[]).length?`\n注意：${pv.warnings.join("；")}`:"";
        if(!await confirmDialog("匯入這個連接器？",
          `名稱：${pv.name}\n連線：${pv.transport} ${pv.endpoint}\n參數：${(pv.args||[]).join(" ")||"（無）"}\n工具權限：${JSON.stringify(pv.toolPermissions||{})}\n背景執行：${pv.allowBackground?"允許":"不允許"}${warn}`,"繼續填認證"))return;
        const credentials={};
        for(const f of fields){
          const v=await promptDialog(`填入認證：${f.label||f.key}`,
            `${f.scope==="header"?"Header":"環境變數"} ${f.key}${f.required?"（必填）":"（選填）"}，只存加密憑證庫`,
            "",{type:"password"});
          if(v===null)return false;
          if(v)credentials[f.key]=v;
        }
        const r=await post("/api/v20/connector/import",
          {package:pkg,credentials,enable:false,test:false});
        toast(r.message);result("#shareConnResult",
          `<p class="muted small">${esc(r.message)}。確認權限後到「連接器」分頁啟用並測試連線。</p>`);
      }else if(pkg.kind==="meowse-bot"){
        const pv=await post("/api/v20/bot/preview",{package:pkg});
        const choice=await choiceDialog("匯入 Bot 範本？",
          `人設：${pv.personaName||pv.name||"未命名"}；技能 ${pv.skillCount??(pkg.skills||[]).length} 個；排程 ${pv.scheduleCount??(pkg.schedules||[]).length} 個（匯入後預設停用）。取消＝什麼都不匯入。`,
          [{label:"只匯入技能/排程",value:"plain"},
           {label:"匯入並套用人設",value:"persona",primary:true}]);
        if(!choice)return false;
        const r=await post("/api/v20/bot/import",{package:pkg,applyPersona:choice==="persona"});
        toast(r.message);
        result("#shareBotResult",`<p class="muted small">${esc(r.message)}技能匯入 ${(r.importedSkills||[]).length}、跳過 ${(r.skippedSkills||[]).length}；排程建立 ${(r.createdSchedules||[]).length}、跳過 ${(r.skippedSchedules||[]).length}。</p>`);
      }else if(pkg.kind==="meowse-settings"){
        const pv=await post("/api/v20/settings/preview",{package:pkg});
        const picked=await sectionPickDialog(pv.sections||[],pv.detail);
        if(!picked||!picked.length)return false;
        const r=await post("/api/v20/settings/import",{package:pkg,sections:picked});
        toast(r.message);
      }else{
        toast("這個檔案不是 Meowse 分享包（類型："+(pkg.kind||"無")+"）","error");
        return false;
      }
      return true;
    }catch(e){toast(e.message,"error");return false}
}
async function setShare(body,seq){
  const [tpl,pending,net,mcp]=await Promise.all([
    get("/api/v20/templates"),
    get("/api/v20/share/pending").catch(()=>({pending:[]})),
    get("/api/network").catch(()=>({connections:[]})),
    get("/api/mcp").catch(()=>({servers:[]})),
  ]);
  if(seq!==undefined&&seq!==state.setSeq)return;
  const conns=(net.connections||[]).filter(c=>!c.blocked);
  const connOptions=conns.length?conns.map(c=>
    `<option value="${esc(c.id)}">${esc(c.ownerName||"對方")} 的助理（${esc(c.assistantName||"")}）</option>`).join("")
    :`<option value="">尚無連線（先到「連線」建立）</option>`;
  setHtml(body,shareHtml(tpl,pending,mcp,conns,connOptions));
  const result=(id,html)=>{const el=$(id);if(el)setHtml(el,html)};
  bindShareScenarios(tpl);
  const errHtml=e=>`<p class="muted small" style="color:var(--danger)">${esc(e.message||e)}</p>`;
  bindShareTemplates();
  $("#shareSpaceImport").onclick=()=>guard(pickPackageFile().then(pkg=>importSharePackage(pkg,result)));
  $("#shareConnImport").onclick=()=>guard(pickPackageFile().then(pkg=>importSharePackage(pkg,result)));
  $("#shareBotImport").onclick=()=>guard(pickPackageFile().then(pkg=>importSharePackage(pkg,result)));
  $("#shareSettingsImport").onclick=()=>guard(pickPackageFile().then(pkg=>importSharePackage(pkg,result)));
  $$("#setBody [data-pending-import]").forEach(b=>b.onclick=()=>guard((async()=>{
    try{
      const r=await post("/api/v20/share/pending/get",{id:b.dataset.pendingImport});
      if(!r.package){toast("待匯入分享包內容不完整，請丟棄後請對方重傳","error");return}
      const done=await importSharePackage(r.package,result);
      if(done){
        await post("/api/v20/share/pending/delete",{id:b.dataset.pendingImport}).catch(()=>{});
        guard(renderSetPane());
      }
    }catch(e){toast(e.message,"error")}
  })()));
  $$("#setBody [data-pending-del]").forEach(b=>b.onclick=()=>guard((async()=>{
    try{await post("/api/v20/share/pending/delete",{id:b.dataset.pendingDel});toast("已丟棄待匯入分享包")}
    catch(e){toast(e.message,"error")}
    guard(renderSetPane());
  })()));
  $$("#setBody [data-conn-export]").forEach(b=>b.onclick=()=>guard((async()=>{
    const r=await post("/api/v20/connector/export",{name:b.dataset.connExport});
    downloadJson(`meowse-connector-${b.dataset.connExport}.json`,r.package);
    toast(r.message);
  })().catch(e=>result("#shareConnResult",errHtml(e)))));
  $$("#setBody [data-conn-send]").forEach(b=>b.onclick=()=>guard((async()=>{
    const target=$("#shareConnTarget").value;
    if(!target){toast("先建立助理連線","error");return}
    if(!await confirmDialog("傳送連接器分享包？",
      `把「${b.dataset.connSend}」的定義（不含認證）傳給對方助理；對方需預覽確認並填自己的認證才會匯入。`,"傳送"))return;
    const r=await post("/api/v20/connector/export",{name:b.dataset.connSend});
    await post("/api/v20/share/network",{connectionId:target,package:r.package,approved:true,
      label:`連接器「${b.dataset.connSend}」分享包`});
    toast("已傳送給對方助理");
  })().catch(e=>result("#shareConnResult",errHtml(e)))));
  $("#shareBotExport").onclick=()=>guard((async()=>{
    const r=await post("/api/v20/bot/export",{includeSkills:true,includeSchedules:true});
    downloadJson("meowse-bot-template.json",r.package);toast(r.message);
  })().catch(e=>result("#shareBotResult",errHtml(e))));
  $("#shareSettingsExport").onclick=()=>guard((async()=>{
    const r=await get("/api/v20/settings/export");
    downloadJson("meowse-settings.json",r.package);toast(r.message);
  })().catch(e=>result("#shareMiscResult",errHtml(e))));
  $("#shareDiagnostic").onclick=()=>guard((async()=>{
    const r=await get("/api/v20/diagnostic");
    downloadJson("meowse-diagnostic.json",r.diagnostic);
    downloadText("meowse-diagnostic.md",r.markdown);
    toast(r.message);
    result("#shareMiscResult",`<pre class="code" style="white-space:pre-wrap">${esc(r.markdown)}</pre>`);
  })().catch(e=>result("#shareMiscResult",errHtml(e))));
  $("#shareSkillReload").onclick=()=>guard((async()=>{
    const r=await post("/api/skills/reload",{});
    toast(r.message,r.ok?"info":"error");
    result("#shareSkillResult",
      `<p class="muted small">${esc(r.message)}（共 ${r.count} 個技能、啟用 ${r.enabled}）</p>`
      +(r.errors&&r.errors.length?r.errors.map(e=>
        `<p class="muted small" style="color:var(--danger)">技能「${esc(e.name)}」：${esc(e.error)}</p>`).join(""):""));
  })().catch(e=>result("#shareSkillResult",errHtml(e))));
}
