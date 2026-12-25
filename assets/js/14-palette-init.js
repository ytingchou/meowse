/* ============ Cmd+K palette / shortcuts ============ */
let palItems=[],palSel=0;
function openPalette(){
  $("#palette").classList.add("open");
  const inp=$("#paletteInput");inp.value="";inp.focus();
  guard(updatePalette(""));
}
function closePalette(){$("#palette").classList.remove("open")}
fxOn($("#palette"),"click",e=>{if(e.target.id==="palette")closePalette()});
async function updatePalette(q){
  const items=[];
  const nav=[["chat","前往 Chat"],["feed","前往 Feed"],["ideas","前往 Ideas"],["goals","前往 Goals"],
    ["library","前往 Library"],["browser","前往瀏覽器"]];
  for(const [v,l] of nav)if(!q||l.includes(q))items.push({group:"導覽",icon:TABS.find(t=>t[0]===v)?.[2]||"globe",label:l,sub:"",
    fn:()=>switchView(v)});
  if(!q||"設定".includes(q)||"settings".includes(q.toLowerCase()))
    items.push({group:"導覽",icon:"gear",label:"開啟設定",sub:"",fn:()=>openSettings("general")});
  if(!q||"新對話".includes(q))
    items.push({group:"動作",icon:"plus",label:"新對話",sub:"",fn:()=>newChat()});
  if(inboxUnreadCount()&&(!q||"收件匣".includes(q)))
    items.push({group:"動作",icon:"inbox",label:`開啟收件匣（${inboxUnreadCount()} 則未讀）`,sub:"",fn:()=>openInbox()});
  if(q){
    /* v0.19.2 錯誤不吞：三路各自結算，失敗顯示可重試的錯誤列，其餘結果照常 */
    const [sr,gr,fr,mr]=await Promise.allSettled([
      get("/api/search?q="+encodeURIComponent(q)+"&limit=12"),
      get("/api/goals"),get("/api/spaces"),
      get("/api/memory/search?q="+encodeURIComponent(q))]);
    const failed=[["對話搜尋",sr],["目標",gr],["檔案",fr],["記憶",mr]].filter(([,r])=>r.status==="rejected");
    if(sr.status==="fulfilled"){
      const search=sr.value;
      if(search.indexing)items.push({group:"對話",icon:"search",label:"正在建立搜尋索引…",
        sub:"首次搜尋需建索引，完成後結果更完整",fn:()=>{}});
      for(const h of search.results||[])items.push({group:"對話",icon:"chat",label:h.chatTitle,
        sub:h.snippet,fn:async()=>{switchView("chat");await openChat(h.chatId);
          const el=$(`[data-msg="${h.msgId}"]`);
          if(el){el.scrollIntoView({behavior:"smooth",block:"center"});
            el.style.background="var(--accent-soft)";later(()=>el.style.background="",1600)}}});
    }
    if(gr.status==="fulfilled")
      for(const g of gr.value.filter(g=>g.title.toLowerCase().includes(q.toLowerCase())))
        items.push({group:"目標",icon:"goals",label:g.title,sub:"",fn:()=>switchView("goals")});
    if(fr.status==="fulfilled")
      for(const f of fr.value.filter(f=>(f.name+" "+f.path).toLowerCase().includes(q.toLowerCase())).slice(0,8))
        items.push({group:"Library 檔案",icon:"file",label:f.name,sub:f.path,fn:()=>{switchView("library");guard(previewSpace(f.path))}});
    if(mr.status==="fulfilled"){
      const hits=Array.isArray(mr.value)?mr.value:(mr.value.results||[]);
      if(mr.value.indexing)items.push({group:"記憶",icon:"search",label:"記憶索引建立中…",
        sub:"稍後再搜一次，結果更完整",fn:()=>{}});
      for(const h of hits.slice(0,6))
        items.push({group:"記憶",icon:"ideas",label:h.snippet||h.path,
          sub:(h.path||"")+(h.line?":"+h.line:""),
          fn:async()=>{openStatusPanel("identity");
            for(let i=0;i<20&&!$("#memEditor");i++)await new Promise(r=>later(r,150));
            guard(openMemoryFile(h.path))}});
    }
    for(const [name,r] of failed)
      items.push({group:"搜尋狀態",icon:"search",label:`${name}載入失敗，點此重試`,
        sub:String((r.reason&&r.reason.message)||r.reason||"未知錯誤"),
        fn:()=>{openPalette();const inp=$("#paletteInput");inp.value=q;guard(updatePalette(q))}});
    items.push({group:"動作",icon:"send",label:`送出訊息：「${q}」`,sub:"直接送到目前對話",
      fn:()=>{switchView("chat");sendText(q)}});
  }
  palItems=items;palSel=0;renderPalette();
}
function renderPalette(){
  if(!palItems.length){
    setHtml($("#paletteResults"),emptyState("沒有結果","換個關鍵字試試。"));return;
  }
  let lastGroup="";
  setHtml($("#paletteResults"),palItems.slice(0,50).map((it,i)=>{
    const head=it.group&&it.group!==lastGroup?`<div class="pal-group">${esc(it.group)}</div>`:"";
    lastGroup=it.group||lastGroup;
    return head+`<button class="pal-item ${i===palSel?"sel":""}" data-pal="${i}" role="option" aria-selected="${i===palSel}">${icon(it.icon,18)}
     <span class="grow" style="min-width:0"><span style="display:block;white-space:nowrap;overflow:hidden;text-overflow:ellipsis">${esc(it.label)}</span>
     ${it.sub?`<span class="sub">${esc(it.sub)}</span>`:""}</span></button>`;
  }).join(""));
  $$("#paletteResults [data-pal]").forEach(b=>b.onclick=()=>{closePalette();guard(palItems[+b.dataset.pal].fn())});
  const sel=$("#paletteResults .pal-item.sel");
  if(sel)sel.scrollIntoView({block:"nearest"});
}
let palTimer=null;
fxOn($("#paletteInput"),"input",e=>{
  clearTimeout(palTimer);palTimer=later(()=>guard(updatePalette(e.target.value.trim())),160)});
fxOn($("#paletteInput"),"keydown",e=>{
  if(e.key==="ArrowDown"){e.preventDefault();palSel=Math.min(palSel+1,palItems.length-1);renderPalette()}
  else if(e.key==="ArrowUp"){e.preventDefault();palSel=Math.max(palSel-1,0);renderPalette()}
  else if(e.key==="Enter"&&palItems[palSel]){closePalette();guard(palItems[palSel].fn())}
  else if(e.key==="Escape")closePalette();
});
function showShortcuts(){
  const rows=[["Cmd/Ctrl + K","全域搜尋（對話/檔案/記憶/目標）"],["Cmd/Ctrl + J","回到 Chat"],
    ["Cmd/Ctrl + Shift + K","對話內搜尋"],["Cmd/Ctrl + ,","設定"],
    ["Cmd/Ctrl + P","快速開啟檔案"],["Cmd/Ctrl + /","快捷鍵表"],
    ["Shift + Esc","聚焦訊息輸入框"],["Esc","停止串流 / 關閉對話框"],
    ["Enter","送出（執行中＝插話）"],["Alt + Enter","排隊（做完這輪接著做）"],
    ["Shift + Enter","換行"],["雙擊訊息","切換愛心反應"]];
  modal(`<h2>鍵盤快捷鍵</h2>`+rows.map(([k,v])=>
    `<div class="shortcut-row"><span>${v}</span><kbd>${k}</kbd></div>`).join("")+
    `<div class="row" style="justify-content:flex-end;margin-top:16px">
     <button class="btn primary" onclick="closeModal()">關閉</button></div>`);
}
fxOn(document,"keydown",e=>{
  const mod=e.metaKey||e.ctrlKey;
  if(mod&&e.key.toLowerCase()==="k"&&e.shiftKey){e.preventDefault();inChatSearch()}
  else if(mod&&e.key.toLowerCase()==="k"){e.preventDefault();openPalette()}
  else if(mod&&e.key.toLowerCase()==="j"){e.preventDefault();switchView("chat")}
  else if(mod&&e.key===","){e.preventDefault();openSettings("general")}
  else if(mod&&e.key.toLowerCase()==="p"){e.preventDefault();openPalette()}
  else if(mod&&e.key==="/"){e.preventDefault();showShortcuts()}
  else if(e.shiftKey&&e.key==="Escape"){e.preventDefault();switchView("chat");input.focus()}
  else if(e.key==="Tab"){
    // v0.10 無障礙：對話框 focus trap（Tab 在開啟的 overlay 內循環）
    const open=["#settingsOverlay","#modalOverlay","#palette"]
      .map(sel=>$(sel)).find(el=>el&&el.classList.contains("open"));
    if(open){
      const focusables=[...open.querySelectorAll(
        'button,input,select,textarea,a[href],[tabindex]:not([tabindex="-1"])')]
        .filter(el=>!el.disabled&&el.offsetParent!==null);
      if(focusables.length){
        const first=focusables[0],last=focusables[focusables.length-1];
        if(e.shiftKey&&activeEl()===first){e.preventDefault();last.focus()}
        else if(!e.shiftKey&&activeEl()===last){e.preventDefault();first.focus()}
      }
    }
  }
  else if(e.key==="Escape"){
    if($("#palette").classList.contains("open"))closePalette();
    else if($("#settingsOverlay").classList.contains("open"))closeSettings();
    else if($("#modalOverlay").classList.contains("open"))closeModal();
    else if(openMenuEl)closeMenu();
    else if($("#statusPanel").classList.contains("open"))closeStatusPanel();
    else if($("#chatPanel").classList.contains("open"))setDrawer(false);
    // v0.17.1：Library 詳情 Esc 返回列表（編輯/輸入中先不攔截）
    else if(state.view==="library"&&state.libDetail
      &&!/^(INPUT|TEXTAREA|SELECT)$/.test(activeEl()&&activeEl().tagName||""))
      closeLibDetail();
    else if(state.running)guard(stopStreaming());
  }
  // v0.17.1：Library 詳情左右鍵切換同分類上一個/下一個 item
  else if((e.key==="ArrowLeft"||e.key==="ArrowRight")
    &&state.view==="library"&&state.libDetail
    &&!$("#modalOverlay").classList.contains("open")
    &&!$("#settingsOverlay").classList.contains("open")
    &&!/^(INPUT|TEXTAREA|SELECT)$/.test(activeEl()&&activeEl().tagName||"")){
    e.preventDefault();
    libDetailStep(e.key==="ArrowLeft"?-1:1);
  }
});
let inChatHits=[],inChatIdx=0;
function inChatSearch(){
  switchView("chat");if(!state.chat)return;
  let bar=$("#inChatBar");
  if(!bar){bar=mkEl("div");bar.id="inChatBar";
    setHtml(bar,`<input id="inChatQ" class="grow" placeholder="在目前對話搜尋" aria-label="對話內搜尋">
      <span id="inChatCount" class="muted small"></span>
      <button class="btn" id="inChatPrev" aria-label="上一筆">↑</button>
      <button class="btn" id="inChatNext" aria-label="下一筆">↓</button>
      <button class="btn" id="inChatClose" aria-label="關閉搜尋">✕</button>`);
    $("#messages").prepend(bar);
    const run=()=>{
      const q=$("#inChatQ").value.trim().toLowerCase();
      $$("#msgWrap .search-hit").forEach(el=>el.classList.remove("search-hit"));
      inChatHits=q?state.chat.messages.filter(x=>(x.text||"").toLowerCase().includes(q)):[];
      inChatIdx=0;
      $("#inChatCount").textContent=q?(inChatHits.length?`1 / ${inChatHits.length}`:"0 筆"):"";
      if(inChatHits.length)jumpInChat(0);
    };
    fxOn($("#inChatQ"),"input",run);
    fxOn($("#inChatQ"),"keydown",e=>{
      if(e.key==="Enter"){e.preventDefault();jumpInChat(inChatIdx+(e.shiftKey?-1:1))}
      if(e.key==="Escape")$("#inChatClose").click();});
    $("#inChatPrev").onclick=()=>jumpInChat(inChatIdx-1);
    $("#inChatNext").onclick=()=>jumpInChat(inChatIdx+1);
    $("#inChatClose").onclick=()=>{bar.remove();
      $$("#msgWrap .search-hit").forEach(el=>el.classList.remove("search-hit"))};
  }
  $("#inChatQ").focus();$("#inChatQ").select();
}
function jumpInChat(i){
  if(!inChatHits.length)return;
  inChatIdx=((i%inChatHits.length)+inChatHits.length)%inChatHits.length;
  const m=inChatHits[inChatIdx];
  $("#inChatCount").textContent=`${inChatIdx+1} / ${inChatHits.length}`;
  /* 命中在未渲染區先展開 */
  const pos=state.chat.messages.indexOf(m);
  const need=state.chat.messages.length-pos;
  if(need>state.msgShown){state.msgShown=need;renderMessages(true)}
  $$("#msgWrap .search-hit").forEach(el=>el.classList.remove("search-hit"));
  const el=$(`[data-msg="${m.id}"]`);
  if(el){el.classList.add("search-hit");
    el.scrollIntoView({behavior:"smooth",block:"center"})}
}
/* mobile head / drawer */
setHtml($("#drawerBtn"),icon("menu"));
setHtml($("#mobileSearchBtn"),icon("search"));
setHtml($("#mobileSettingsBtn"),icon("gear"));
function setDrawer(open){
  $("#chatPanel").classList.toggle("open",open);
  $("#drawerScrim").classList.toggle("open",open);
  $("#drawerBtn").setAttribute("aria-expanded",String(open));}
$("#drawerBtn").setAttribute("aria-expanded","false");
$("#drawerBtn").onclick=()=>setDrawer(!$("#chatPanel").classList.contains("open"));
$("#drawerScrim").onclick=()=>setDrawer(false);
$("#mobileSearchBtn").onclick=openPalette;
$("#mobileSettingsBtn").onclick=()=>openSettings("general");
/* ============ init / onboarding ============ */
async function loadStatus(){
  state.status=await get("/api/status");
  state.identity=state.status.identity||state.identity;
  const cfg=await get("/api/config").catch(()=>({}));
  state.config={...cfg,theme:state.identity.theme||cfg.theme};
  applyTheme();
  $("#assistantName").textContent=state.identity.assistantName||"喵斯";
  renderHeaderAvatar();
  setTitle(`${state.identity.assistantName||"喵斯"} · Meowse`);
  const banner=$("#demoBanner");
  if(state.status.demo){
    banner.style.display="block";
    setHtml(banner,`⚠️ 示範模式：還沒接上 AI 引擎，下面的回覆只是示範、不是真的在做事。`+
      ` <button class="btn" id="demoFixBtn" style="min-height:36px;padding:4px 12px">一鍵檢查哪裡卡住</button>`);
    const fb=$("#demoFixBtn");if(fb)fb.onclick=()=>openFixDialog();
  }else banner.style.display="none";
  applyI18n();
  applyAdvancedUI();
  renderStatusLine();
  renderNav();
  /* v0.11 PWA：service worker 只快取 UI 殼（API 不快取）；加到主畫面提示 */
  if("serviceWorker" in navigator){
    registerSW("/sw.js").catch(()=>{});
  }
  fxOn(window,"beforeinstallprompt",e=>{
    e.preventDefault();state.installPrompt=e;
  });
  return state.status;
}
function showOnboarding(){
  /* v0.21 新手 5 分鐘收斂：主路徑只要一下「開始聊天」，
     或點一個範例問題直接送出；自訂名字/外觀摺疊成選填。
     術語白話化：不出現 Pi / extension，卡點給一鍵檢查入口。 */
  const demo=!!(state.status&&state.status.demo);
  modal(`<div style="text-align:center"><div style="font-size:52px" aria-hidden="true">🐱</div>
    <h2>歡迎來到 Meowse</h2>
    <p class="muted">資料存在這台電腦；聊天內容會送到你設定的模型服務處理。<br>不用先設定，直接開始聊就可以。</p></div>
    ${demo?`<div class="card" style="margin:12px 0"><strong>目前是示範模式</strong>
      <p class="muted small" style="margin:4px 0 8px">還沒接上 AI 引擎，回覆只是示範。先逛逛介面沒問題；想真的用，按下面檢查卡在哪一步。</p>
      <button class="btn" id="obFix">一鍵檢查哪裡卡住</button></div>`:""}
    ${demo?`<button class="btn primary" id="obFix2" style="width:100%;justify-content:center;min-height:48px;font-size:16px">先檢查哪裡卡住</button>
    <button class="btn" id="obDone" style="width:100%;justify-content:center;min-height:44px;margin-top:8px">先逛逛介面（示範回覆）</button>`
    :`<button class="btn primary" id="obDone" style="width:100%;justify-content:center;min-height:48px;font-size:16px">開始聊天</button>`}
    <p class="muted small" style="text-align:center;margin:14px 0 0">或點一個範例，直接問第一句：</p>
    <div class="ob-starters">
      ${["幫我整理今天的待辦","你能幫我做什麼？","幫我排一個每週回顧"].map(q=>
        `<button class="chip" data-ob-ask="${esc(q)}">${esc(q)}</button>`).join("")}
    </div>
    <details style="margin-top:16px"><summary class="muted small" style="cursor:pointer;min-height:40px;display:flex;align-items:center">自訂名字與外觀（可略過，之後在設定改）</summary>
      <div class="field"><label for="obName">助理名字</label><input id="obName" value="${esc(state.identity.assistantName||"喵斯")}"></div>
      <div class="field"><label for="obEmoji">頭像 emoji</label><input id="obEmoji" value="${esc(state.identity.assistantEmoji||"🐱")}"></div>
      <div class="field"><label for="obPersonality">個性</label><input id="obPersonality" value="${esc(state.identity.personality||"直接實用、先給結論、繁體中文")}"></div>
      <div class="field"><label for="obTheme">外觀</label><select id="obTheme">
        <option value="light">淺色</option><option value="dark">深色</option><option value="system">系統</option></select></div>
    </details>`);
  const finish=async(firstMsg)=>{
    await post("/api/onboarding",{assistantName:$("#obName").value,assistantEmoji:$("#obEmoji").value,
      personality:$("#obPersonality").value,theme:$("#obTheme").value});
    closeModal();
    await loadStatus();renderMessages();switchView("chat");
    if(firstMsg){guard(sendText(firstMsg))}
    else input.focus();
    toast(demo?"示範模式中：接上 AI 引擎後就能真的幫你做事":"設定完成，直接打字就能聊")};
  $("#obDone").onclick=()=>guard(finish(null));
  $$("#modalBox [data-ob-ask]").forEach(b=>b.onclick=()=>guard(finish(b.dataset.obAsk)));
  const fx=$("#obFix");if(fx)fx.onclick=()=>openFixDialog();
  const fx2=$("#obFix2");if(fx2)fx2.onclick=()=>openFixDialog();
}
async function init(){
  try{
    await loadStatus();
    state.overview=await get("/api/overview").catch(()=>null);
    state.spaces=await get("/api/spaces").catch(()=>[]);
    await loadChats();
    switchView("chat");
    await ensureChat();
    renderNav();
    if(state.status&&!state.status.onboarded)showOnboarding();
    /* screenshot / deep-link helpers: ?view=feed&panel=activity&settings=general */
    const q=new URLSearchParams(location.search);
    if(q.get("lib"))state.libSection=q.get("lib");
    if(q.get("view"))switchView(q.get("view"));
    if(q.get("panel"))openStatusPanel(q.get("panel"));
    if(q.get("settings"))openSettings(q.get("settings"));
    if(q.get("sources"))later(()=>{const b=$("[data-sources]");if(b)b.click()},450);
    if(location.hash==="#quick-chat"){switchView("chat");input.focus()}
  }catch(e){
    setHtml(docBody(),`<div class="empty" style="padding-top:18dvh">
      <div style="font-size:44px">🐱</div><h2>連不上 Meowse</h2>
      <p>${esc(e.message||String(e))}</p>
      <p class="muted">1. 確認 Meowse 已啟動<br>2. 從啟動視窗複製完整網址貼上開啟<br>3. 還是不行就重啟 Meowse</p>
      <button class="btn primary" onclick="location.reload()">重新連線</button></div>`);
  }
}
fxOn(window,"hashchange",()=>{
  if(location.hash==="#quick-chat"){switchView("chat");input.focus()}});
init();
