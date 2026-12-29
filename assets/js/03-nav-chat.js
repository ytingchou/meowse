/* ============ navigation (rail / bottom bar) ============ */
function orderedTabs(){
  const order=(state.config.tabOrder&&state.config.tabOrder.length)?state.config.tabOrder:TABS.map(t=>t[0]);
  const visible=TABS.filter(t=>!((t[0]==="feed"||t[0]==="ideas")&&!adv("feedIdeas")));
  const tabs=order.map(id=>visible.find(t=>t[0]===id)).filter(Boolean);
  for(const t of visible)if(!tabs.includes(t))tabs.push(t);
  tabs.sort((a,b)=>(a[0]==="chat"?-1:b[0]==="chat"?1:0));
  return tabs;
}
/* v0.19.2 徽章語意對齊 Muse：Chat 徽章＝對話未讀總和（不含目前對話）；
   收件匣未讀獨立掛在頭像/收件匣入口，點入直達，不再冒充對話未讀。 */
function chatUnreadCount(){
  return state.chats.reduce((n,c)=>n+(c.id!==state.chatId?(c.unread||0):0),0);
}
function unreadBadge(){
  const n=chatUnreadCount();
  return n?`<span class="badge" aria-label="對話未讀 ${n}">${n>99?"99+":n}</span>`:"";
}
function inboxUnreadCount(){return (state.status&&state.status.unreadInbox)||0}
function renderInboxBadge(){
  const el=$("#inboxBadge");if(!el)return;
  const n=inboxUnreadCount();
  setHtml(el,n?`<span class="badge" style="position:static" aria-label="收件匣未讀 ${n}">${n>99?"99+":n}</span>`:"");
  const btn=$("#avatarBtn");
  if(btn)btn.setAttribute("aria-label",n?`開啟狀態面板，收件匣有 ${n} 則未讀`:"開啟狀態面板");
}
function renderNav(){
  renderInboxBadge();
  const tabs=orderedTabs();
  const pinned=state.spaces.filter(f=>f.pinned).slice(0,6);
  setHtml($("#rail"),
    `<button class="rail-btn ${state.view==="chat"?"active":""}" data-nav="chat" title="Chat" aria-label="Chat" ${state.view==="chat"?'aria-current="page"':""}>${icon("chat")}<span>Chat</span>${unreadBadge()}</button>
     <button class="rail-btn" id="railSearch" title="搜尋（Cmd+K）" aria-label="搜尋">${icon("search")}<span>搜尋</span></button>
     <button class="rail-btn" id="railInbox" title="收件匣" aria-label="收件匣">${icon("inbox")}<span>收件匣</span>${inboxUnreadCount()?`<span class="badge" aria-label="收件匣未讀 ${inboxUnreadCount()}">${inboxUnreadCount()>99?"99+":inboxUnreadCount()}</span>`:""}</button>`+
    tabs.filter(t=>t[0]!=="chat").map(t=>`<button class="rail-btn ${state.view===t[0]?"active":""}" data-nav="${t[0]}" title="${t[1]}" aria-label="${t[1]}" ${state.view===t[0]?'aria-current="page"':""}>${icon(t[2])}<span>${t[1]}</span></button>`).join("")+
    `<div class="rail-sep"></div><div class="rail-spaces">
       <button class="rail-btn ${state.view==="browser"?"active":""}" data-nav="browser" title="${t("browser")}（Space）" aria-label="${t("browser")}" ${state.view==="browser"?'aria-current="page"':""}>${icon("globe")}<span>${t("browser")}</span></button>`+
       pinned.map(f=>`<button class="rail-btn" data-space="${esc(f.path)}" title="${esc(f.name)}" aria-label="開啟空間 ${esc(f.name)}">${icon("pin")}<span>${esc(f.name.slice(0,4))}</span></button>`).join("")+
    `</div><div class="rail-spacer"></div>
     <button class="rail-btn" id="railSettings" title="設定" aria-label="設定">${icon("gear")}<span>設定</span></button>
     <button class="rail-btn" id="railMenu" title="${t("menu")}" aria-label="${t("menu")}" aria-haspopup="menu">${icon("menu")}<span>更多</span></button>`);
  $$("#rail [data-nav]").forEach(b=>b.onclick=()=>switchView(b.dataset.nav));
  $$("#rail [data-space]").forEach(b=>b.onclick=()=>{switchView("library");guard(previewSpace(b.dataset.space))});
  $("#railSearch").onclick=openPalette;
  const ri=$("#railInbox");if(ri)ri.onclick=()=>openInbox();
  const rs=$("#railSettings");if(rs)rs.onclick=()=>openSettings("general");
  $("#railMenu").onclick=e=>{e.stopPropagation();
    if(openMenuEl){closeMenu();return}
    const r=e.currentTarget.getBoundingClientRect();
    showMenu(r.right+6,r.top-90,[
      {label:"設定",icon:"gear",fn:()=>openSettings("general")},
      {label:"鍵盤快捷鍵",icon:"clock",fn:showShortcuts},
      {label:"回報問題",icon:"chat",fn:()=>openSettings("help")},
    ])};
  setHtml($("#bottomBar"),tabs.slice(0,5).map(t=>
    `<button class="rail-btn ${state.view===t[0]?"active":""}" data-nav="${t[0]}">${icon(t[2])}<span>${t[1]}</span>${t[0]==="chat"?unreadBadge():""}</button>`).join("")+
    `<button class="rail-btn" id="moreBtn" aria-label="更多分頁與設定">${icon("more")}<span>更多</span></button>`);
  $$("#bottomBar [data-nav]").forEach(b=>b.onclick=()=>switchView(b.dataset.nav));
  $("#moreBtn").onclick=showMoreSheet;
}
function showMoreSheet(){
  modal(`<div class="row"><h2 class="grow" style="margin:0">更多</h2>
    <button class="icon-btn" id="moreClose" aria-label="關閉">${icon("x",18)}</button></div>
    <h4 class="muted">分頁</h4>`+
    orderedTabs().map(t=>`<div class="set-row"><span class="grow">${t[1]}</span>
      <button class="btn" data-move="${t[0]}:-1">上移</button><button class="btn" data-move="${t[0]}:1">下移</button></div>`).join("")+
    `<h4 class="muted">空間</h4>
     <div class="set-row"><span class="grow">收件匣${inboxUnreadCount()?`（${inboxUnreadCount()} 則未讀）`:""}</span><button class="btn" id="moreInbox">開啟</button></div>
     <div class="set-row"><span class="grow">瀏覽器</span><button class="btn" id="moreBrowser">開啟</button></div>`+
    state.spaces.filter(f=>f.pinned).map(f=>`<div class="set-row"><span class="grow">${esc(f.name)}</span>
      <button class="btn" data-mspace="${esc(f.path)}">開啟</button></div>`).join("")+
    `<div class="row" style="margin-top:14px"><button class="btn" onclick="closeModal();openSettings('general')">設定</button>
     <button class="btn" onclick="closeModal();showShortcuts()">鍵盤快捷鍵</button></div>`);
  $("#moreClose").onclick=closeModal;
  $$("#modalBox [data-move]").forEach(b=>b.onclick=async()=>{
    const [id,d]=b.dataset.move.split(":");if(id==="chat")return toast("Chat 分頁固定在第一個，其他分頁可以移動");
    const order=orderedTabs().map(t=>t[0]);const i=order.indexOf(id),j=i+ +d;
    if(j<1||j>=order.length)return;[order[i],order[j]]=[order[j],order[i]];
    state.config.tabOrder=order;await guard(put("/api/config",{tabOrder:order}));renderNav();showMoreSheet();});
  $("#moreBrowser").onclick=()=>{closeModal();switchView("browser")};
  const mi=$("#moreInbox");if(mi)mi.onclick=()=>{closeModal();openInbox()};
  $$("#modalBox [data-mspace]").forEach(b=>b.onclick=()=>{closeModal();switchView("library");guard(previewSpace(b.dataset.mspace))});
}
function switchView(v){
  /* v0.20.1 切換分頁時關閉 modal/more sheet，避免殘留遮罩 */
  if($("#modalOverlay").classList.contains("open"))closeModal();
  state.view=v;
  $$(".view").forEach(el=>el.classList.toggle("active",el.id==="view-"+v));
  $("#chatPanel").classList.toggle("hidden",v!=="chat"&&innerWidth>820);
  $("#chatPanel").classList.remove("open");$("#drawerScrim").classList.remove("open");
  renderNav();
  if(v==="today")guard(loadToday());
  if(v==="feed")guard(loadFeed()); if(v==="ideas")guard(loadIdeas());
  if(v==="goals")guard(loadGoals()); if(v==="library")guard(loadLibrary());
  if(v==="browser")guard(loadBrowser());
  if(v==="chat"){later(()=>$("#input").focus(),30);
    /* 切回對話檢視後依實際版面重算回到底部按鈕（隱藏期間 dist 不準） */
    raf(()=>scrollFollowPaint())}
}
/* ============ chats / side chats ============ */
let chatsSeq=0;
async function loadChats(){
  const seq=++chatsSeq;
  const r=await get("/api/chats?limit=100&offset=0");
  if(seq!==chatsSeq)return; /* 舊回應不可覆蓋新清單（藍點/未讀殘留） */
  state.chats=r.items||r;state.chatsTotal=r.total??state.chats.length;
  renderChatList();renderNav();
}
async function loadMoreChats(){
  const r=await get(`/api/chats?limit=100&offset=${state.chats.length}`);
  state.chats=state.chats.concat(r.items||[]);
  state.chatsTotal=r.total??state.chats.length;renderChatList();
}
/*chat-menu-start*/
/* 對話 ⋯ menu：主對話固定在最上區、不封存、不刪除，只留重新命名；
   不適用項目直接不顯示（不要顯示了再 toast 擋）。side chat 保留完整項目。 */
function chatMenuItems(c){
  const rename={label:"重新命名",icon:"file",fn:async()=>{
    const t=await promptDialog("重新命名對話","新標題",c.title);
    if(t&&t.trim()){await patch("/api/chats/"+c.id,{title:t.trim()});loadChats()}}};
  if(c.isMain)return [rename];
  return [
    {label:c.pinned?"取消釘選":"釘選",icon:"pin",fn:async()=>{await patch("/api/chats/"+c.id,{pinned:!c.pinned});loadChats()}},
    rename,
    {label:"設為主對話",icon:"check",fn:async()=>{await patch("/api/chats/"+c.id,{isMain:true});loadChats()}},
    {label:c.archived?"取消封存":"封存",icon:"library",fn:async()=>{await patch("/api/chats/"+c.id,{archived:!c.archived});loadChats()}},
    "---",
    {label:"刪除",icon:"trash",danger:true,fn:async()=>{
      if(await confirmDialog("刪除對話？",`「${c.title}」將被刪除，無法復原。`,"刪除")){
        await del("/api/chats/"+c.id);if(state.chatId===c.id)state.chatId=null;await loadChats();await ensureChat();}}},
  ];
}
/*chat-menu-end*/
function renderChatList(){
  const q=($("#chatTitleSearch").value||"").toLowerCase();
  const list=state.chats.filter(c=>!q||c.title.toLowerCase().includes(q));
  const main=list.filter(c=>c.isMain),side=list.filter(c=>!c.isMain&&!c.archived),arch=list.filter(c=>c.archived&&!c.isMain);
  const item=c=>`<div class="chat-item ${c.id===state.chatId?"active":""}" data-chat="${c.id}" role="button" tabindex="0">
    ${c.running?'<span class="dot running" title="處理中"></span>':""}
    <span class="t">${c.pinned&&!c.isMain?icon("pin",12)+" ":""}${esc(c.title)}${c.hasDraft?' <span class="muted">· 草稿</span>':""}
    ${c.updatedAt?`<span class="muted small" style="display:block">${fmtTime(c.updatedAt)}</span>`:""}</span>
    ${c.unread&&c.id!==state.chatId?`<span class="unread-dot" aria-label="未讀 ${c.unread}">${c.unread>99?"99+":c.unread}</span>`:""}
    <button class="menu-btn" data-cmenu="${c.id}" aria-label="對話選單">${icon("more",16)}</button></div>`;
  setHtml($("#chatList"),
    (main.length?`<div class="panel-head" style="padding-left:6px">主對話</div>`+main.map(item).join(""):"")+
    `<div class="panel-head" style="padding-left:6px;margin-top:10px">Side chats</div>`+
    (side.length?side.map(item).join(""):`<div class="muted" style="padding:4px 10px">${q?"搜尋無結果":"還沒有其他對話"}</div>`)+
    (arch.length?`<details style="margin-top:10px"><summary class="panel-head" style="padding-left:6px;cursor:pointer">已封存（${arch.length}）</summary>`+arch.map(item).join("")+"</details>":"")+
    (state.chatsTotal>state.chats.length&&!q
      ?`<button class="btn" id="loadMoreChats" style="margin:10px">載入更多對話（${state.chats.length} / ${state.chatsTotal}）</button>`:""));
  const lmb=$("#loadMoreChats");if(lmb)lmb.onclick=()=>guard(loadMoreChats());
  $$("#chatList [data-chat]").forEach(el=>{
    el.onclick=e=>{if(e.target.closest("[data-cmenu]"))return;guard(openChat(el.dataset.chat));switchView("chat")};
    el.onkeydown=e=>{
      if(e.key==="Enter"||e.key===" "){e.preventDefault();guard(openChat(el.dataset.chat));switchView("chat")}
    };
  });
  $$("#chatList [data-cmenu]").forEach(b=>b.onclick=e=>{
    e.stopPropagation();const c=state.chats.find(x=>x.id===b.dataset.cmenu);const r=b.getBoundingClientRect();
    showMenu(r.left-140,r.bottom+4,chatMenuItems(c));
  });
}
fxOn($("#chatTitleSearch"),"input",renderChatList);
async function ensureChat(){
  if(state.chatId&&state.chats.some(c=>c.id===state.chatId))return;
  const main=state.chats.find(c=>c.isMain)||state.chats[0];
  if(main){await openChat(main.id);return}
  const c=await post("/api/chats",{title:"主對話",isMain:true});
  await loadChats();await openChat(c.id);
}
/* v0.16.1 標已讀：本地 badge 立即清零＋後端 last_read_at 落盤，
   修「對話看完切走後 badge 還顯示 1」（清單資料過期/回覆晚於開啟時間） */
function markChatRead(id){
  const c=state.chats.find(x=>x.id===id);
  if(c&&c.unread){c.unread=0;renderChatList();renderNav()}
  guard(post("/api/chats/"+id+"/read",{}).then(()=>refreshBadges()));
}
/* v0.22 對話狀態延續：每對話獨立保存捲動位置/附件/引用（切換不串話、
   重整可還原）；草稿文字另有 localStorage+後端雙存。附件 base64 太大
   （>2MB）只留記憶體並誠實提示，不假裝已保存。 */
function composerKey(id){return "meowse-composer-"+id}
function saveChatUi(){
  if(!state.chatId)return;
  const box=$("#messages");
  state.chatUi[state.chatId]={scrollTop:box?box.scrollTop:0,nearBottom:state.nearBottom,
    attachments:state.attachments,replyTo:state.replyTo};
  try{
    /* v0.24.7 捲動位置落 localStorage，重新整理也還原 */
    const payload=JSON.stringify({attachments:state.attachments,replyTo:state.replyTo,
      scrollTop:box?box.scrollTop:0,nearBottom:state.nearBottom});
    if(payload.length<2_000_000)store.set(composerKey(state.chatId),payload);
    else if(state.attachments.length)toast("附件太大，重新整理後需重新附加（草稿文字已保存）");
  }catch(e){}
}
function restoreChatUi(id){
  let saved=state.chatUi[id];
  if(!saved){try{saved=JSON.parse(store.get(composerKey(id))||"null")}catch(e){}}
  state.attachments=(saved&&saved.attachments)||[];
  state.replyTo=(saved&&saved.replyTo)||null;
  renderAttachments();renderReplyBar();
  return saved;
}
function renderReplyBar(){
  const bar=$("#replyBar");
  if(state.replyTo){bar.style.display="flex";
    setHtml(bar,`<span class="grow">引用：${esc(String(state.replyTo.quote||"").slice(0,80))}</span>
      <button class="btn" id="replyCancel">取消引用</button>`);
    $("#replyCancel").onclick=()=>{state.replyTo=null;bar.style.display="none";saveChatUi()};
  }else bar.style.display="none";
}
function renderQueue(queue){
  const q=$("#queueBar");if(!q)return;
  const st=(queue&&queue.steering)||[],fu=(queue&&queue.followUp)||[];
  const parts=[...st.length?[`已收到插話，調整方向中（${st.length}）`]:[],
               ...fu.length?[`已排隊，接著處理（${fu.length}）`]:[]];
  q.style.display=parts.length?"block":"none";q.textContent=parts.join("　");
}
let chatSeq=0;
async function openChat(id){
  saveDraftNow();saveChatUi();
  const seq=++chatSeq;
  state.chatId=id;state.msgShown=60;
  const chat=await get("/api/chats/"+id+"?msgLimit=60");
  if(seq!==chatSeq)return; /* 快速切換：晚到的舊對話不可蓋掉目前對話 */
  state.chat=chat;
  markChatRead(id);
  state.running=!!state.chat.running;
  /* 切回/重整：串流進度與佇列狀態由後端補齊，不從零開始 */
  state.streamText=state.chat.streamText||"";
  state.firstUnreadId=state.chat.firstUnreadId||"";
  const saved=restoreChatUi(id);
  renderChatList();renderMessages();restoreDraft();setRunning(state.running);
  renderQueue(state.chat.queue);
  /* v0.24.7 切回：還原舊位置暫停跟隨或貼底跟隨，先定位再畫串流 */
  if(saved&&!saved.nearBottom&&saved.scrollTop!=null){
    progScrollTop($("#messages"),saved.scrollTop);
    state.nearBottom=false;scrollFollowRestore(false);
  }else scrollFollowSnap();
  if(state.running)paintStream();else clearStreamBubble();
  if(!sse)connectSSE();
}
async function newChat(title,firstMsg){
  const c=await post("/api/chats",{title:title||"新對話"});
  await loadChats();switchView("chat");await openChat(c.id);
  if(firstMsg)await sendText(firstMsg);
  return c;
}
$("#newChatBtn").onclick=()=>guard(newChat());
/* ============ messages ============ */
/* v0.18 結果優先：步驟/thinking 不進 UI（後端保留供除錯） */
/* v0.11 widget bridge：sandbox iframe 狀態持久化（parent 驗證來源視窗） */
const widgetSaveTimers={};
function bindWidgets(){
  $$("iframe.widget-frame").forEach(frame=>{
    if(frame.dataset.bound)return;frame.dataset.bound="1";
    fxOn(frame,"load",()=>{
      let st={};try{st=JSON.parse(frame.dataset.widgetState||"{}")}catch(e){}
      try{frame.contentWindow.postMessage({meowse:"widget-init",state:st},"*")}catch(e){}
    });
  });
}
fxOn(window,"message",e=>{
  const d=e.data;
  if(!d||d.meowse!=="widget-state"||!d.state||typeof d.state!=="object")return;
  const frame=$$("iframe.widget-frame").find(f=>f.contentWindow===e.source);
  if(!frame||!state.chatId)return;
  const cardId=frame.dataset.widgetCard;
  if(!cardId)return;
  frame.dataset.widgetState=JSON.stringify(d.state);
  clearTimeout(widgetSaveTimers[cardId]);
  widgetSaveTimers[cardId]=later(()=>{
    post("/api/cards/widget/state",{chatId:state.chatId,cardId,state:d.state})
      .catch(err=>toast("這個小工具的變更沒存好，稍後再操作一次："+err.message,"error"));
  },300);
});
function cardHtmlRich(c){
  if(c.type==="document"){
    const fmt=(c.format||"").toUpperCase();
    const chk=c.check||{};
    const detail=chk.pages?chk.pages+" 頁":chk.slides?chk.slides+" 張投影片":chk.rows?chk.rows+" 列":chk.entries?chk.entries+" 個封裝檔案":"";
    return `<div class="card doc-card" style="margin:8px 0" role="group" aria-label="文件 ${esc(c.title||"")}">
      <div class="doc-icon" aria-hidden="true">${esc(fmt)}</div>
      <span class="grow"><strong>${esc(c.title||"文件")}</strong>
      <span class="pill ok">${t("docCheck")}</span><br>
      <span class="muted small">${esc(fmt)} · ${fmtNum(c.size||0)} B${detail?" · "+esc(detail):""} · Library</span></span>
      <a class="btn" href="${fileUrl(c.path)}" download aria-label="${t("download")} ${esc(c.title||"")}">${t("download")}</a>
      <button class="btn" data-doclib="${esc(c.path||"")}">${t("openInLibrary")}</button>
    </div>`;}
  if(c.type==="widget"){
    const initial=JSON.stringify(c.state||{}).replace(/</g,"\\u003c");
    const bridge='<meta http-equiv="Content-Security-Policy" content="default-src \'none\'; script-src \'unsafe-inline\'; style-src \'unsafe-inline\'; img-src data: blob:; font-src data:">'
      +'<script>window.meowseWidget={_state:'+initial+',_cbs:[],'
      +'getState:function(){return this._state},'
      +'setState:function(s){this._state=s;parent.postMessage({meowse:"widget-state",state:s},"*")},'
      +'onState:function(cb){this._cbs.push(cb)}};'
      +'addEventListener("message",function(e){if(e.data&&e.data.meowse==="widget-init"){'
      +'window.meowseWidget._state=e.data.state;'
      +'window.meowseWidget._cbs.forEach(function(cb){cb(e.data.state)})}});<\/script>';
    const srcdoc=bridge+(c.html||"");
    return `<div class="card" style="margin:8px 0">
        <div class="row"><strong class="grow">🧩 ${esc(c.title||"互動小工具")}</strong>
        <span class="pill">互動</span></div>
        <iframe class="widget-frame" sandbox="allow-scripts" title="${esc(c.title||"widget")}"
          data-widget-card="${esc(c.id||"")}" data-widget-state="${esc(JSON.stringify(c.state||{}))}"
          style="height:${Math.min(1200,Math.max(80,c.height||320))}px;margin-top:8px"
          srcdoc="${esc(srcdoc)}"></iframe>
      </div>`;}
  if(c.type==="letter")return `<article class="card letter-card" style="margin:8px 0">
        ${c.subtitle?`<div class="letter-kicker">${esc(c.subtitle)}</div>`:""}
        <h2>${esc(c.title||"簡報")}</h2>
        <div class="letter-date">${esc(c.date||"")}${c.date?" · ":""}Meowse Letter</div>
        ${c.body?`<div class="body">${md(c.body)}</div>`:""}
        ${(c.sections||[]).map(sec=>`${sec.heading?`<h3>${esc(sec.heading)}</h3>`:""}
          ${sec.body?`<div class="body">${md(sec.body)}</div>`:""}`).join("")}
      </article>`;
  if(c.type==="map"){
    const markers=(c.markers&&c.markers.length)?c.markers:[{lat:c.lat,lon:c.lon,label:c.title||""}];
    const lats=markers.map(m=>+m.lat),lons=markers.map(m=>+m.lon);
    let minLat=Math.min(...lats),maxLat=Math.max(...lats),minLon=Math.min(...lons),maxLon=Math.max(...lons);
    const padLat=Math.max((maxLat-minLat)*0.25,0.01),padLon=Math.max((maxLon-minLon)*0.25,0.01);
    minLat-=padLat;maxLat+=padLat;minLon-=padLon;maxLon+=padLon;
    const X=lon=>40+(lon-minLon)/(maxLon-minLon)*520;
    const Y=lat=>190-(lat-minLat)/(maxLat-minLat)*160;
    const grid=[0.2,0.4,0.6,0.8].map(f=>
      `<line x1="${40+f*520}" y1="20" x2="${40+f*520}" y2="200" stroke="var(--border)"/>`
      +`<line x1="40" y1="${20+f*180}" x2="560" y2="${20+f*180}" stroke="var(--border)"/>`).join("");
    const pins=markers.map(m=>`<g><circle cx="${X(+m.lon)}" cy="${Y(+m.lat)}" r="7" fill="var(--accent)"/>`
      +`<circle cx="${X(+m.lon)}" cy="${Y(+m.lat)}" r="2.5" fill="#fff"/>`
      +(m.label?`<text x="${X(+m.lon)+11}" y="${Y(+m.lat)+4}" font-size="13" fill="var(--text)">${esc(m.label)}</text>`:"")
      +`</g>`).join("");
    return `<div class="card" style="margin:8px 0">
        <div class="row"><strong class="grow">🗺 ${esc(c.title||"地圖")}</strong>
        <span class="pill">${(+c.lat).toFixed(5)}, ${(+c.lon).toFixed(5)}</span></div>
        <svg class="map-svg" viewBox="0 0 600 220" role="img" aria-label="${esc(c.title||"地圖")}" style="margin-top:8px">
          ${grid}${pins}
          <text x="46" y="214" font-size="11" fill="var(--muted)">${minLat.toFixed(3)}, ${minLon.toFixed(3)}</text>
          <text x="470" y="16" font-size="11" fill="var(--muted)">${maxLat.toFixed(3)}, ${maxLon.toFixed(3)}</text>
        </svg>
        ${c.note?`<div class="small" style="margin-top:6px">${esc(c.note)}</div>`:""}
        <div class="muted small" style="margin-top:4px">本地繪製示意圖（離線可看）；街道圖開外部連結。</div>
        <div class="row" style="margin-top:8px">
          <a class="btn" href="${esc(c.osmUrl||"#")}" target="_blank" rel="noopener">OpenStreetMap</a>
          <a class="btn" href="${esc(c.googleUrl||"#")}" target="_blank" rel="noopener">Google 地圖</a>
        </div>
      </div>`;}
  if(c.type==="voice")return `<div class="card" style="margin:8px 0">
        <div class="row"><strong class="grow">🎙 ${esc(c.name||"語音訊息")}</strong>
        <span class="pill warn">${esc(c.transcriptStatus||"未轉錄")}</span></div>
        ${c.transcript?`<div class="body" style="margin-top:8px">${esc(c.transcript)}</div>`:""}
        ${c.path?`<audio controls preload="metadata" src="${fileUrl(c.path)}" style="width:100%;margin-top:8px"></audio>
        <div class="muted small">音檔已存 Library：${esc(c.path)}</div>`:""}
      </div>`;
  return null;
}
function cardHtml(c){
  if(!c||!c.type)return"";
  const st={active:"進行中",done:"已完成",running:"執行中",stopped:"已停止",failed:"失敗",error:"失敗"};
  const pill=v=>`<span class="pill ${v==="done"?"ok":v==="failed"||v==="error"?"bad":""}">${esc(st[v]||v||"")}</span>`;
  if(c.type==="avatarPreview")return `<div class="card" style="margin:8px 0;text-align:center">
        <div class="row"><strong class="grow" style="text-align:left">新頭像預覽</strong></div>
        <span class="avatar" style="width:96px;height:96px;margin:12px auto" data-avstate="idle">${c.avatar&&c.avatar.image?`<img src="${esc(c.avatar.image)}" alt="">`:avatarSvg(c.avatar||{})}</span>
        <div class="row" style="justify-content:center;margin-top:8px">
        <button class="btn primary" data-avatarapply='${esc(JSON.stringify(c.avatar||{}))}'>套用新頭像</button>
        <button class="btn" data-avatarreset>還原預設</button></div>
      </div>`;
  if(c.type==="networkSend")return `<div class="card" style="margin:8px 0">
        <div class="row"><strong class="grow">🙋 分享給 ${esc(c.ownerName||"對方")} 的助理前先確認</strong></div>
        <div class="body" style="margin-top:6px">${esc(c.text||"")}</div>
        <div class="row" style="margin-top:10px">
        <button class="btn primary" data-netsend='${esc(JSON.stringify({connectionId:c.connectionId,kind:c.kind,text:c.text,clientMsgId:c.clientMsgId||""}))}'>確認傳送</button>
        <button class="btn" data-netcancel>取消</button></div>
      </div>`;
  if(c.type==="schedule")return `<div class="card" style="margin:8px 0">
        <div class="row"><strong class="grow">🕐 ${esc(c.name)}</strong>
        <span class="pill">排程</span></div>
        <div class="muted small">下次執行：${c.nextRun?fmtTime(c.nextRun):"事件觸發時"}</div>
        <div style="margin-top:8px"><button class="btn" data-schedcard="${esc(c.id)}">管理排程</button></div>
      </div>`;
  if(c.type==="goal")return `<div class="card" style="margin:8px 0">
        <div class="row"><strong class="grow">🎯 ${esc(c.title||"目標")}</strong>${pill(c.status||"active")}</div>
        ${c.detail?`<div class="muted small" style="margin-top:4px">${esc(c.detail)}</div>`:""}
        ${c.parentId?'<div class="muted small">子目標</div>':""}
        <div style="margin-top:8px"><button class="btn" data-goalcard="${esc(c.id||"")}">查看目標</button></div>
      </div>`;
  if(c.type==="tracking"){
    const overdue=c.status!=="done"&&c.dueAt&&c.dueAt<Date.now();
    return `<div class="card" style="margin:8px 0">
        <div class="row"><strong class="grow">📌 ${esc(c.title||"追蹤事項")}</strong>
        ${overdue?'<span class="pill bad">已逾期</span>':pill(c.status||"active")}</div>
        <div class="muted small">${c.dueAt?"期限："+fmtTime(c.dueAt):"無期限"}${c.goalId?" · 連結目標":""}</div>
        <div class="row" style="margin-top:8px">
        ${c.status!=="done"?`<button class="btn primary" data-trackdone="${esc(c.id||"")}">完成</button>`:""}
        <button class="btn" data-goalcard="">查看目標</button></div>
      </div>`;}
  if(c.type==="database")return `<div class="card" style="margin:8px 0">
        <div class="row"><strong class="grow">🗄 資料庫「${esc(c.name||"")}」</strong>
        <span class="pill">${c.tables||0} 張表</span></div>
        <div class="muted small" style="margin-top:4px">存在本機，可備份</div>
        <div style="margin-top:8px"><button class="btn" data-dbcard="${esc(c.name||"")}">在 Library 管理</button></div>
      </div>`;
  if(c.type==="space")return `<div class="card" style="margin:8px 0">
        <div class="row"><strong class="grow">🌐 Space「${esc(c.name||"")}」</strong>
        ${c.hasData?'<span class="pill ok">含資料層</span>':""}</div>
        <div style="margin-top:8px"><button class="btn" data-spacecard="${esc(c.path||"")}">開啟 Space</button></div>
      </div>`;
  if(c.type==="subagent")return `<div class="card" style="margin:8px 0">
        <div class="row"><strong class="grow">🤖 背景子任務</strong>${pill({running:"執行中",done:"完成",failed:"沒完成",stopped:"已停止",interrupted:"已中斷"}[c.status]||c.status||"執行中")}</div>
        ${c.status==="running"?'<div class="muted small" style="margin-top:4px">執行中…</div>':""}
        ${c.result?`<div class="muted small" style="margin-top:4px">${esc(String(c.result).slice(0,500))}</div>`:""}
        <div class="row" style="margin-top:8px">
        ${c.status==="running"?`<button class="btn danger" data-substop="${esc(c.id||"")}">停止</button>`:""}
        <button class="btn" data-schedcard="">查看進度</button></div>
      </div>`;
  if(c.type==="list")return `<div class="card struct-card" style="margin:8px 0">
        <div class="row"><strong class="grow">📋 ${esc(c.title||"清單")}</strong>
        <span class="pill">${(c.items||[]).length} 項</span></div>
        ${(c.items||[]).map(it=>`<div class="list-row">
          <span>${it.status==="done"?"☑":it.status==="failed"?"✗":it.status==="active"?"◐":"☐"}</span>
          <span class="grow">${esc(it.title||"")}${it.detail?`<br><span class="muted small">${esc(it.detail)}</span>`:""}</span>
          ${it.status?pill(it.status):""}</div>`).join("")}
      </div>`;
  if(c.type==="agenda")return `<div class="card struct-card" style="margin:8px 0">
        <div class="row"><strong class="grow">🗓 ${esc(c.title||"議程")}</strong>
        <span class="pill">${(c.items||[]).length} 項</span></div>
        ${(c.items||[]).map(it=>`<div class="list-row">
          <span class="pill">${esc(it.time||"")}</span>
          <span class="grow"><strong>${esc(it.title||"")}</strong>${it.detail?`<br><span class="muted small">${esc(it.detail)}</span>`:""}</span>
          </div>`).join("")}
      </div>`;
  if(c.type==="options")return `<div class="card struct-card options-card" style="margin:8px 0">
        <div class="row"><strong class="grow">❓ ${esc(c.question||c.title||"請選擇")}</strong>
        ${c.answered?'<span class="pill ok">已回答</span>':""}</div>
        <div style="margin-top:10px">${(c.options||[]).map(o=>
          `<button class="chip" data-cardopt="${esc(c.id||"")}" data-cardval="${esc(o.value||o.label||"")}"
            ${c.answered?"disabled":""}>${esc(o.label||o.value||"")}${c.answered&&c.answered===(o.value||o.label)?" ✓":""}</button>`).join("")}</div>
        ${c.answered?`<div class="muted small" style="margin-top:6px">你選了：${esc(c.answered)}</div>`:""}
      </div>`;
  const rich=cardHtmlRich(c);return rich===null?"":rich;
}
function msgSources(m){
  const c=m&&m.card;
  return (c&&Array.isArray(c.sources))?c.sources:[];
}
function citeBody(m){
  let html=md(m.text);
  const srcs=msgSources(m);
  if(srcs.length){
    html=html.replace(/\[(\d{1,2})\]/g,(all,n)=>{
      const i=+n-1;
      return srcs[i]?`<button class="cite" data-cite="${m.id}:${i}" title="${esc(srcs[i].title||srcs[i].url)}" aria-label="來源 ${n}">${n}</button>`:all;
    });
  }
  return html;
}
function sourcesHtml(m){
  const srcs=msgSources(m);
  if(!srcs.length)return"";
  return `<div class="sources">
    <button class="btn" data-sources="${m.id}" aria-expanded="false">View sources（${srcs.length}）</button>
    <div class="sources-panel" id="sources-${m.id}" hidden>
      ${srcs.map((src,i)=>`<div class="source-row">
        <span class="cite">${i+1}</span>
        <a href="${esc(src.url)}" target="_blank" rel="noopener">${esc(src.title||src.url)}</a>
        <div class="muted small" style="word-break:break-all">${esc(src.url)}${src.via?" · "+esc(src.via):""}${src.fetchedAt?" · "+fmtTime(src.fetchedAt):""}</div>
        ${src.snippet?`<div class="small">${esc(src.snippet)}</div>`:""}
      </div>`).join("")}
    </div></div>`;
}
/* v0.16 多泡泡分段：assistant 回覆依段落拆泡泡（code fence/表格不拆） */
function splitBubbles(text){
  const t=(text||"").trim();if(!t)return[""];
  if(t.length<240)return[t];
  const parts=[];let cur=[],fence=false;
  for(const para of t.split(/\n{2,}/)){
    if(para.includes("```"))fence=!fence;
    cur.push(para);
    const joined=cur.join("\n\n");
    if(!fence&&joined.length>=240){parts.push(joined);cur=[]}
  }
  if(cur.length)parts.push(cur.join("\n\n"));
  return parts.length?parts:[t];
}
const msgHtmlCache=new Map();
function msgEl(m){
  const cacheKey=m.id+"|"+(m.text||"").length+"|"+(m.reactions||[]).join("")+"|"+(state.expandedMsgs.has(m.id)?1:0)+"|"+(m.card?JSON.stringify(m.card).length:0)+"|"+(m.attachments||[]).length;
  const hit=msgHtmlCache.get(cacheKey);if(hit)return hit;
  const html=msgElRender(m);
  if(msgHtmlCache.size>3000)msgHtmlCache.clear();
  msgHtmlCache.set(cacheKey,html);return html;
}
function msgElRender(m){
  const isUser=m.role==="user";
  const opts=(isUser||(m.card&&m.card.type==="options"))?[]:parseOptions(m.text);
  const atts=(m.attachments||[]).map(a=>a.kind==="image"
    ?`<div style="margin:6px 0"><img src="${fileUrl(a.path)}" alt="${esc(a.name||"圖片")}" style="max-width:280px;max-height:220px;border-radius:12px;border:1px solid var(--border)">
      <div class="muted small">${esc(a.name||"")}</div></div>`
    :`<div class="attach-chip" style="margin:4px 4px 4px 0">${icon("file",15)} ${esc(a.name||"附件")}
      <span class="muted small">${fmtNum(a.size||0)} B</span></div>`).join("");
  /* v0.14 長訊息摺疊（>1500 字預設收合，展開狀態記在 state） */
  const long=(m.text||"").length>1500;
  const collapsed=long&&!state.expandedMsgs.has(m.id);
  const segs=isUser?[m.text||""]:splitBubbles(m.text);
  const segHtml=segs.map((seg,i)=>{
    const first=i===0,last=i===segs.length-1;
    const segMsg={...m,text:seg};
    return `<div class="bubble msg-seg">
      ${first&&m.replyQuote?`<div class="quote">${esc(m.replyQuote)}</div>`:""}
      <div class="${long&&last?"long-msg":""}${collapsed&&last?" collapsed":""}">
        <div class="body">${citeBody(segMsg)}</div>
        ${long&&last?`<button class="long-toggle" data-longtoggle="${m.id}">${collapsed?"展開全文":"收合"}</button>`:""}
      </div>
      ${last?atts:""}${last?cardHtml(m.card):""}${last?sourcesHtml(m):""}
      ${last&&opts.length?`<div>${opts.map(o=>`<button class="chip" data-opt="${esc(o)}">${esc(o)}</button>`).join("")}</div>`:""}
      ${last&&(m.reactions&&m.reactions.length)?`<div class="reactions">${m.reactions.map(r=>`<span>${esc(r)}</span>`).join("")}</div>`:""}
      ${last?`<div class="msg-meta">${fmtTime(m.ts)}</div>
      <div class="msg-actions">
        <button data-act="react">反應</button><button data-act="reply">引用回覆</button>
        <button data-act="copy">複製</button><button data-act="share">匯出訊息</button>
        ${isUser?'<button data-act="delete">刪除</button>':`<button data-act="speak">朗讀</button><button data-act="todo">存成待辦</button><button data-act="space">建 Space</button><button data-act="schedule">設排程</button>`}
      </div>`:""}
    </div>`;
  }).join("");
  return `<div class="msg ${isUser?"user":"assistant"}" data-msg="${m.id}">
    ${isUser?"":`${avatarHtml("sm")}`}
    <div class="segs">${segHtml}</div></div>`;
}
