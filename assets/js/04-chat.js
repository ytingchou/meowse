function homeHtml(){
  const ov=state.overview;const name=state.identity.assistantName||"喵斯";
  const td=(ov&&ov.today)||{};
  const chips=td.chips&&td.chips.length?td.chips:
    [{label:"給我今日晨報",text:"給我今日晨報：先講今天最重要的事，再列待辦與風險。",send:true},
     {label:"整理我的目標進度",text:"整理我的目標進度，指出最該推進的一個。",send:true}];
  const due=(td.dueTracking||[]).map(t=>`<div class="list-row"><span class="grow">${esc(t.title)}
      ${t.effectiveStatus==="overdue"?'<span class="pill bad">逾期</span>':""}<br>
      <span class="muted small">${t.dueAt?"期限 "+fmtTime(t.dueAt):""}</span></span>
      <button class="btn" data-today-done="${esc(t.id)}">完成</button></div>`).join("");
  const goals=(td.activeGoals||[]).map(g=>`<div class="list-row"><span class="grow">${esc(g.title)}</span>
      <span class="muted small">${g.logCount||0} 筆進度</span></div>`).join("");
  const sched=(td.upcomingSchedules||[]).map(x=>`<div class="list-row"><span class="grow">${esc(x.name)}</span>
      <span class="muted small">${fmtTime(x.nextRun)}</span></div>`).join("");
  const recent=(td.recentChats||[]).filter(c=>c.messageCount>0).map(c=>
    `<div class="list-row"><span class="grow"><strong>${esc(c.title)}</strong>${c.hasDraft?' <span class="pill warn">草稿</span>':""}<br>
      <span class="muted small">${esc(c.snippet||"")}</span></span>
      <button class="btn" data-today-chat="${esc(c.id)}">繼續</button></div>`).join("");
  return `<div style="padding:24px 4px 4px">
    <div style="font-size:26px;font-weight:650">${esc(ov?ov.greeting:"你好")}，我是<span data-identity-name>${esc(name)}</span></div>
    <h2 style="margin:6px 0 4px;font-size:19px">今天要做什麼</h2>
    <p class="muted" style="margin:0 0 12px">${esc(td.summary||"有什麼我可以幫忙的？")}</p>
    <div>${chips.map((c,i)=>`<button class="chip" data-today-chip="${i}">${esc(c.label)}</button>`).join("")}
    ${td.pendingApprovals?`<button class="chip" data-openapprovals>有 ${td.pendingApprovals} 件待核准，查看</button>`:""}</div>
    <div class="today-grid">
      <div class="card"><h3>接下來 3 天的待辦</h3>${due||'<p class="muted small">3 天內沒有到期事項。</p>'}
        <button class="btn" data-today-go="goals" style="margin-top:8px">看全部目標與追蹤</button></div>
      <div class="card"><h3>待核准</h3>${td.pendingApprovals
        ?`<p class="small">有 ${td.pendingApprovals} 件等你決定。</p><button class="btn primary" data-openapprovals>查看核准</button>`
        :'<p class="muted small">沒有待核准的事。</p>'}
        <h3 style="margin-top:14px">接下來的排程</h3>${sched||'<p class="muted small">尚無即將執行的排程。</p>'}</div>
      <div class="card"><h3>繼續上次對話</h3>${recent||'<p class="muted small">還沒有對話，點「新對話」開始。</p>'}</div>
      <div class="card"><h3>目標進度</h3>${goals||'<p class="muted small">尚無進行中的目標。</p>'}
        <div class="row" style="margin-top:10px;flex-wrap:wrap">
          <button class="btn" data-home-tpl="spaces">Space 範本藝廊</button>
          <button class="btn" data-home-tpl="share">Bot／排程範本</button></div></div>
    </div>
  </div>`;
}
function bindHome(root){
  if(!root)return;
  const chips=(((state.overview||{}).today||{}).chips)||[];
  root.querySelectorAll("[data-today-chip]").forEach(b=>b.onclick=()=>{
    const c=chips[+b.dataset.todayChip];if(!c)return;
    switchView("chat");
    if(c.send)guard(sendText(c.text));
    else{input.value=c.text;autoGrow();input.focus();scheduleDraftSave()}});
  root.querySelectorAll("[data-today-chat]").forEach(b=>b.onclick=()=>{
    switchView("chat");guard(openChat(b.dataset.todayChat))});
  root.querySelectorAll("[data-today-go]").forEach(b=>b.onclick=()=>switchView(b.dataset.todayGo));
  root.querySelectorAll("[data-today-done]").forEach(b=>b.onclick=()=>guard((async()=>{
    await post(`/api/tracking/${b.dataset.todayDone}/complete`,{});
    toast("追蹤事項已完成");state.overview=await get("/api/overview").catch(()=>state.overview);
    if(state.view==="today")guard(loadToday());else renderMessages(true)})()));
  root.querySelectorAll("[data-openapprovals]").forEach(b=>b.onclick=()=>openStatusPanel("approvals"));
  root.querySelectorAll("[data-home-tpl]").forEach(b=>b.onclick=()=>{
    if(b.dataset.homeTpl==="spaces"){state.libSection="spaces";switchView("library")}
    else openSettings("share")});
}
async function loadToday(){
  const box=$("#todayInner");setHtml(box,skeleton());
  try{state.overview=await get("/api/overview")}catch(e){
    setHtml(box,errorCard(e.message));bindRetry(box,loadToday);return}
  setHtml(box,homeHtml());bindHome(box);
}
/*pending-send-start*/
/* v0.24.9 pending 送出判定（純邏輯，可抽出真跑）：訊息已在對話
   （樂觀訊息或伺服器訊息 clientId 命中）=confirmed，不可跳
   「上次送出未確認」；不在場=unconfirmed（真斷線照跳）；
   pending 屬別對話=none。清除只清自己的鍵，並行送出不互刪。 */
function pendingSendState(pending,chatId,messages){
  if(!pending||pending.chatId!==chatId)return "none";
  return (messages||[]).some(m=>m.clientId===pending.clientMsgId)
    ?"confirmed":"unconfirmed";
}
function readPendingSend(){
  try{return JSON.parse(store.get("meowse-pending-send")||"null")}catch(e){return null}
}
function clearPendingSend(clientMsgId){
  const p=readPendingSend();
  if(p&&p.clientMsgId===clientMsgId)
    try{store.remove("meowse-pending-send")}catch(e){}
}
/*pending-send-end*/
function resumeInfo(){
  if(!state.chat||state.resumeDismissed.has(state.chatId))return null;
  const pending=readPendingSend();
  const pendingState=pendingSendState(pending,state.chatId,state.chat.messages);
  /* 已送達的 stale pending 自癒清除，避免之後訊息分頁外又誤跳 */
  if(pendingState==="confirmed")clearPendingSend(pending.clientMsgId);
  if(pendingState==="unconfirmed")
    return {kind:"pending",title:"上次送出未確認",
      desc:`「${pending.text.slice(0,60)}」可能沒送達。按「繼續」會重送一次，不會重複執行，已送達也不會重複。`};
  if(state.chat.turnState==="interrupted")
    return {kind:"interrupted",title:"你上次做到這裡（回合中斷）",
      desc:"上一輪在完成前中斷（重啟或引擎錯誤），訊息已保留、不會自動重送。按繼續我會接著做。"};
  const draft=(state.chat.draft||"").trim();
  if(draft&&state.chat.messages.length&&input&&input.value.trim()===draft)
    return {kind:"draft",title:"你上次做到這裡（草稿未送）",
      desc:`草稿已還原到輸入框：「${draft.slice(0,60)}」`};
  return null;
}
function resumeHtml(){
  const r=resumeInfo();if(!r)return"";
  return `<div class="resume-card" role="status"><h3>${esc(r.title)}</h3>
    <p class="muted small" style="margin:0 0 10px">${esc(r.desc)}</p>
    <div class="row"><button class="btn primary" data-resume="${r.kind}">繼續</button>
    <button class="btn" data-resume-skip>略過</button></div></div>`;
}
function bindResume(){
  $$("#msgWrap [data-resume]").forEach(b=>b.onclick=()=>guard((async()=>{
    const kind=b.dataset.resume;state.resumeDismissed.add(state.chatId);
    if(kind==="draft"){renderMessages(true);input.focus();return}
    if(kind==="pending"){
      const pending=readPendingSend();
      if(pending&&pending.chatId===state.chatId){await post(`/api/chats/${state.chatId}/messages`,
        {text:pending.text,mode:"auto",behavior:"prompt",clientMsgId:pending.clientMsgId,tabId:state.tabId});
        clearPendingSend(pending.clientMsgId);
        toast("已確認送達（不會重複執行）");await openChat(state.chatId);return}
    }
    renderMessages(true);
    await sendText("請繼續上次未完成的事：先用一句話摘要做到哪，再接著完成。");
  })()));
  $$("#msgWrap [data-resume-skip]").forEach(b=>b.onclick=()=>{
    state.resumeDismissed.add(state.chatId);
    /* 只清屬於目前對話的 pending，別對話的未確認送出不可被略過誤刪 */
    const pending=readPendingSend();
    if(pending&&pending.chatId===state.chatId)clearPendingSend(pending.clientMsgId);
    renderMessages(true)});
}
/* v0.22 對話情境 chip：依時間/星期/最近對話推薦下一步（後端 overview 產生） */
function renderChipBar(){
  const bar=$("#chipBar");if(!bar)return;
  const chips=((state.overview||{}).today||{}).chips||[];
  const show=state.view==="chat"&&state.chat&&state.chat.messages.length&&!state.running
    &&input&&!input.value.trim()&&chips.length;
  setHtml(bar,show?chips.slice(0,3).map((c,i)=>
    `<button class="chip" data-chip="${i}">${esc(c.label)}</button>`).join(""):"");
  bar.querySelectorAll("[data-chip]").forEach(b=>b.onclick=()=>{
    const c=chips[+b.dataset.chip];if(!c)return;
    if(c.send)guard(sendText(c.text));
    else{input.value=c.text;autoGrow();input.focus();scheduleDraftSave();renderChipBar()}
  });
}
function renderMessages(keepScroll){
  const wrap=$("#msgWrap");
  const box=$("#messages");
  const prevH=box.scrollHeight, prevTop=box.scrollTop;
  if(!state.chat||!state.chat.messages.length){setHtml(wrap,homeHtml())}
  else{
    /* 分頁渲染（非真虛擬化）：只渲染最近 msgShown 則（content-visibility 跳過畫面外繪製），
       往上捲或按鈕載入更早訊息 */
    const total=state.chat.msgTotal??state.chat.messages.length;
    const shown=state.chat.messages.slice(-state.msgShown);
    const hidden=(state.chat.msgStart??0)+(state.chat.messages.length-shown.length);
    /* v0.14 日期分隔線（跨日顯示 今天/昨天/日期） */
    let lastDay="";
    const withDates=shown.map(m=>{
      const unreadSep=(state.firstUnreadId&&m.id===state.firstUnreadId)
        ?'<div class="date-sep"><span>以下為未讀</span></div>':"";
      const d=m.ts?new Date(m.ts):null;
      const day=d?d.toDateString():"";
      let sep="";
      if(day&&day!==lastDay){
        lastDay=day;
        const today=new Date().toDateString();
        const yest=new Date(Date.now()-86400000).toDateString();
        const label=day===today?"今天":day===yest?"昨天":
          d.toLocaleDateString("zh-TW",{year:"numeric",month:"long",day:"numeric",weekday:"short"});
        sep=`<div class="date-sep"><span>${label}</span></div>`;
      }
      return sep+unreadSep+msgEl(m);
    }).join("");
    setHtml(wrap,resumeHtml()
      +(hidden>0?`<div class="virt-bar"><button class="btn" id="loadEarlier">載入更早訊息（還有 ${hidden} 則）</button></div>`:"")
      +withDates);
    const btn=$("#loadEarlier");
    if(btn)btn.onclick=()=>guard(prependEarlier());
  }
  /* 核准卡只屬於它的對話（chatId 空=全域）：切換對話不可把別的對話的卡帶過來，
     重繪後也要重新綁定，否則按鈕是死的 */
  for(const h of state.helps.values())
    if(!h.chatId||h.chatId===state.chatId)insertHtml(wrap,"beforeend",helpHtml(h.chatId,h.help));
  bindMsgActions();bindWidgets();bindResume();bindHelpCards();renderChipBar();bindHome($("#msgWrap"));
  if(keepScroll){progScrollTop(box,prevTop+(box.scrollHeight-prevH));scrollFollowPaint()}
  else{const v=scrollFollowView();
    /* 跟隨中才捲到底；使用者上捲看舊訊息時重繪不搶捲動（v0.24.7） */
    if(v.following&&v.auto)scrollFollowSnap();
    else{progScrollTop(box,prevTop);scrollFollowPaint()}}
}
/* v0.22.1 長對話：往上載入只 prepend 新節點，不全量重繪既有訊息 */
async function prependEarlier(){
  if(!state.chat)return;
  const box=$("#messages"),wrap=$("#msgWrap");
  let older=[];
  if(state.chat.msgHasMore){
    const r=await get(`/api/chats/${state.chatId}?msgLimit=60&msgBefore=${state.chat.msgStart}`);
    older=r.messages;state.chat.messages=older.concat(state.chat.messages);
    state.chat.msgStart=r.msgStart;state.chat.msgHasMore=r.msgHasMore;
    state.msgShown+=older.length;
  }else{
    const start=Math.max(0,state.chat.messages.length-state.msgShown-60);
    older=state.chat.messages.slice(start,state.chat.messages.length-state.msgShown);
    state.msgShown+=older.length;
  }
  if(!older.length)return;
  const prevH=box.scrollHeight,prevTop=box.scrollTop;
  const holder=mkEl("div");
  setHtml(holder,older.map(m=>msgEl(m)).join(""));
  const bar=wrap.querySelector(".virt-bar");
  const anchor=bar?bar.nextSibling:wrap.firstChild;
  bindMsgActions(holder);
  while(holder.firstChild)wrap.insertBefore(holder.firstChild,anchor);
  const total=state.chat.msgTotal??state.chat.messages.length;
  const hidden=(state.chat.msgStart??0)+Math.max(0,state.chat.messages.length-state.msgShown);
  if(bar){if(hidden>0)bar.querySelector("button").textContent=`載入更早訊息（還有 ${hidden} 則）`;else bar.remove()}
  progScrollTop(box,prevTop+(box.scrollHeight-prevH));scrollFollowPaint();
}
let virtScrollBusy=false;
fxOn(document,"DOMContentLoaded",()=>{
  const box=$("#messages");
  const jump=$("#jumpBottom");
  if(jump)jump.onclick=()=>{scrollFollow.jump();if(finePointer())input.focus()};
  if(!box)return;
  lastScrollTop=box.scrollTop;
  scrollFollow.paint();
  /* 使用者上捲（滾輪/觸控/鍵盤/捲軸）立即暫停跟隨、不搶捲動 */
  fxOn(box,"wheel",e=>{if(e.deltaY<0)scrollFollowUserUp()},{passive:true});
  let touchY=null;
  fxOn(box,"touchstart",e=>{touchY=e.touches[0].clientY},{passive:true});
  fxOn(box,"touchmove",e=>{
    if(touchY===null)return;
    if(e.touches[0].clientY-touchY>6){scrollFollowUserUp();touchY=e.touches[0].clientY}
  },{passive:true});
  fxOn(box,"touchend",()=>{touchY=null},{passive:true});
  fxOn(box,"pointerdown",e=>{
    /* 拖捲軸：點在捲動區右緣捲軸帶即視為主動接管捲動 */
    if(e.clientX>box.getBoundingClientRect().right-24)scrollFollowUserUp();
  },{passive:true});
  /* 版面高度變化：跟隨中保持貼底，未跟隨重算按鈕/恢復 */
  let resizeRaf=0;
  fxObserveResize(box,()=>{
    if(resizeRaf)return;
    resizeRaf=raf(()=>{resizeRaf=0;const v=scrollFollow.view();
      if(v.following&&v.auto)scrollFollow.snap();
      else scrollFollow.onScrollPos(
        Math.max(0,box.scrollHeight-box.scrollTop-box.clientHeight),0)});
  });
  /* 圖片載入增高：跟隨中保持貼底，未跟隨只重算按鈕不搶捲 */
  fxOn(box,"load",e=>{
    if(!e.target||e.target.tagName!=="IMG")return;
    const v=scrollFollow.view();
    if(v.following&&v.auto)scrollFollow.snap();else scrollFollow.paint();
  },true);
  fxOn(document,"keydown",e=>{
    if(state.view!=="chat")return;
    const t=e.target;
    if(t&&(t.tagName==="INPUT"||t.tagName==="TEXTAREA"||t.tagName==="SELECT"||t.isContentEditable))return;
    if(e.key==="PageUp"||e.key==="Home"||e.key==="ArrowUp")scrollFollowUserUp();
  });
  fxOn(box,"scroll",()=>{
    const top=box.scrollTop;
    const dist=Math.max(0,box.scrollHeight-top-box.clientHeight);
    const dir=top>lastScrollTop+1?1:top<lastScrollTop-1?-1:0;
    /* 程式化捲動不誤判上捲；拖捲軸上捲由方向偵測暫停 */
    if(dir<0&&Date.now()>=progScrollUntil)scrollFollow.userUp();
    lastScrollTop=top;
    state.nearBottom=dist<140;
    scrollFollow.onScrollPos(dist,dir);
    if(virtScrollBusy||top>240)return;
    if(!state.chat||state.msgShown>=state.chat.messages.length)return;
    virtScrollBusy=true;
    raf(async()=>{await prependEarlier();
      later(()=>virtScrollBusy=false,80)});
  },{passive:true});
});
function bindMsgActions(root){
  const scope=root||document;
  scope.querySelectorAll("[data-longtoggle]").forEach(b=>b.onclick=()=>{
    const id=b.dataset.longtoggle;
    if(state.expandedMsgs.has(id))state.expandedMsgs.delete(id);
    else state.expandedMsgs.add(id);
    renderMessages(true);});
  scope.querySelectorAll("[data-copy-code]").forEach(b=>b.onclick=async()=>{
    const pre=b.parentElement.nextElementSibling;
    if(pre){await writeClipboard(pre.textContent);toast("程式碼已複製")}});
  scope.querySelectorAll("img[data-zoom], .bubble img").forEach(img=>{
    img.style.cursor="zoom-in";
    img.onclick=()=>modal(`<img src="${img.src}" alt="${esc(img.alt||"圖片")}" style="max-width:100%;border-radius:12px">
      <div class="row" style="justify-content:flex-end;margin-top:12px">
      <a class="btn" href="${img.src}" download>下載</a>
      <button class="btn primary" onclick="closeModal()">關閉</button></div>`);});
  scope.querySelectorAll("[data-sources]").forEach(b=>b.onclick=()=>{
    const panel=byId("sources-"+b.dataset.sources);
    if(panel){panel.hidden=!panel.hidden;b.setAttribute("aria-expanded",String(!panel.hidden))}});
  scope.querySelectorAll("[data-cite]").forEach(b=>b.onclick=()=>{
    const [mid]=b.dataset.cite.split(":");
    const panel=byId("sources-"+mid);
    if(panel){panel.hidden=false;panel.scrollIntoView({behavior:"smooth",block:"nearest"})}});
  $$("#msgWrap [data-avatarapply]").forEach(b=>b.onclick=()=>guard((async()=>{
    const r=await post("/api/avatar/apply",{avatar:JSON.parse(b.dataset.avatarapply)});
    applyIdentity({...state.identity,avatar:r.avatar});avatarPop();toast("新頭像已套用")})()));
  $$("#msgWrap [data-avatarreset]").forEach(b=>b.onclick=()=>guard((async()=>{
    const r=await post("/api/avatar/apply",{reset:true});
    applyIdentity({...state.identity,avatar:r.avatar});toast("已還原預設頭像")})()));
  $$("#msgWrap [data-netsend]").forEach(b=>b.onclick=()=>guard((async()=>{
    const d=JSON.parse(b.dataset.netsend);
    await post("/api/network/send",{...d,approved:true});
    b.textContent="已傳送";b.disabled=true;toast("已送到對方助理")})()));
  $$("#msgWrap [data-netcancel]").forEach(b=>b.onclick=()=>{b.textContent="已取消";b.disabled=true});
  $$("#msgWrap [data-schedcard]").forEach(b=>b.onclick=()=>openStatusPanel("activity"));
  $$("#msgWrap [data-goalcard]").forEach(b=>b.onclick=()=>switchView("goals"));
  $$("#msgWrap [data-doclib]").forEach(b=>b.onclick=()=>{state.libSection="documents";switchView("library")});
  $$("#msgWrap [data-dbcard]").forEach(b=>b.onclick=()=>{
    if(!adv("databases")){toast("資料庫入口已收進進階功能，開啟後就能查看");openSettings("general");return}
    state.libSection="databases";state.libDetail=null;state.libDbPending=b.dataset.dbcard;switchView("library")});
  $$("#msgWrap [data-spacecard]").forEach(b=>b.onclick=()=>{state.libSection="spaces";switchView("library");guard(loadLibrary()).then(()=>previewSpace(b.dataset.spacecard))});
  $$("#msgWrap [data-substop]").forEach(b=>b.onclick=async()=>{
    const r=await post(`/api/subagents/${b.dataset.substop}/stop`,{});
    toast(r.message||"子任務已停止");guard(openChat(state.chatId))});
  $$("#msgWrap [data-trackdone]").forEach(b=>b.onclick=async()=>{
    await post(`/api/tracking/${b.dataset.trackdone}/complete`,{});
    toast("追蹤事項已完成");guard(openChat(state.chatId))});
  $$("#msgWrap [data-suggest]").forEach(b=>b.onclick=()=>guard(sendText(b.dataset.suggest)));
  $$("#msgWrap [data-openapprovals]").forEach(b=>b.onclick=()=>openStatusPanel("approvals"));
  $$("#msgWrap [data-home-tpl]").forEach(b=>b.onclick=()=>{
    if(b.dataset.homeTpl==="spaces"){state.libSection="spaces";switchView("library")}
    else openSettings("share");
  });
  $$("#msgWrap [data-opt]").forEach(b=>b.onclick=()=>{
    /* 選項 chips 點過即停用同組，避免重複送出 */
    b.parentElement.querySelectorAll("[data-opt]").forEach(x=>{x.disabled=true});
    b.textContent+=" ✓";
    guard(sendText(b.dataset.opt))});
  $$("#msgWrap [data-cardopt]").forEach(b=>b.onclick=()=>guard((async()=>{
    b.disabled=true;
    const r=await post("/api/cards/options/answer",
      {chatId:state.chatId,cardId:b.dataset.cardopt,value:b.dataset.cardval});
    toast("已送出："+r.value);guard(openChat(state.chatId));
  })()));
  $$("#msgWrap .msg").forEach(el=>{
    const m=state.chat&&state.chat.messages.find(x=>x.id===el.dataset.msg);if(!m)return;
    el.querySelectorAll("[data-act]").forEach(b=>b.onclick=e=>guard(msgAction(m,b.dataset.act,e)));
    /* swipe to reply (mobile) + long-press menu */
    let sx=null,lp=null;
    fxOn(el,"touchstart",e=>{sx=e.touches[0].clientX;
      lp=later(()=>msgMenu(m,e.touches[0].clientX,e.touches[0].clientY),550)},{passive:true});
    fxOn(el,"touchmove",e=>{
      if(sx===null)return;
      const dx=e.touches[0].clientX-sx;
      if(dx>8){clearTimeout(lp);
        el.style.transform=`translateX(${Math.min(dx,72)}px)`;
        el.style.transition="none";
        let ic=el.querySelector(".swipe-reply-icon");
        if(!ic){ic=mkEl("span");ic.className="swipe-reply-icon";
          ic.textContent="↩";appendTo(el,ic)}
        ic.style.opacity=String(Math.min(1,dx/56));
        if(dx>56&&canVibrate())vibrate(10);
      }
      if(dx>72){sx=null;el.style.transform="";setReply(m)}
    },{passive:true});
    fxOn(el,"touchend",()=>{clearTimeout(lp);sx=null;
      el.style.transition="transform .18s";el.style.transform=""});
    fxOn(el,"contextmenu",e=>{e.preventDefault();msgMenu(m,e.clientX,e.clientY)});
    /* 雙擊 assistant 訊息切換 ❤️（Muse Android 手勢的 web 版） */
    if(m.role!=="user")fxOn(el,"dblclick",e=>{
      if(e.target.closest("button,a,pre,table"))return;
      guard(toggleReaction(m,"❤️"))});
  });
  bindHelpCards();
}
function msgMenu(m,x,y){
  const tray=showMenu(x,y-8,[
    {label:"Reply 引用回覆",fn:()=>setReply(m)},
    {label:"Copy 複製",fn:()=>msgAction(m,"copy")},
    {label:"Select 選取文字",fn:()=>{const sel=getSelection();sel.removeAllRanges();
      const el=$(`[data-msg="${m.id}"] .body`);if(el){const r=mkRange();r.selectNodeContents(el);sel.addRange(r)}}},
    {label:"Share 分享（匯出）",fn:()=>msgAction(m,"share")},
    ...(msgSources(m).length?[{label:"View sources 查看來源",fn:()=>{
      const panel=byId("sources-"+m.id);
      if(panel){panel.hidden=false;panel.scrollIntoView({behavior:"smooth",block:"nearest"})}}}]:[]),
    ...(m.role==="user"?[{label:"Delete 刪除",danger:true,fn:()=>msgAction(m,"delete")}]:[]),
  ]);
  const tr=mkEl("div");tr.className="reaction-tray";
  setHtml(tr,["❤️","👍","😂","🎉","🐱"].map(e=>`<button data-r="${e}">${e}</button>`).join(""));
  tray.prepend(tr);
  tr.querySelectorAll("button").forEach(b=>b.onclick=()=>{closeMenu();guard(toggleReaction(m,b.dataset.r))});
}
async function toggleReaction(m,emoji){
  /* 反應即時：先樂觀更新 DOM，失敗才回滾重繪（不全量 render 跳捲） */
  const before=[...(m.reactions||[])];
  m.reactions=before.includes(emoji)?before.filter(x=>x!==emoji):[...before,emoji];
  paintReactions(m);
  try{
    const r=await post(`/api/chats/${state.chatId}/messages/${m.id}/reaction`,{emoji});
    m.reactions=r.reactions;paintReactions(m);
  }catch(e){m.reactions=before;paintReactions(m);toast(e.message,"error")}
}
function paintReactions(m){
  const el=$(`[data-msg="${m.id}"] .bubble`);
  if(!el)return;
  let box=el.querySelector(".reactions");
  if(!m.reactions||!m.reactions.length){if(box)box.remove();return}
  if(!box){box=mkEl("div");box.className="reactions";
    const meta=el.querySelector(".msg-meta");
    if(meta)el.insertBefore(box,meta);else appendTo(el,box)}
  setHtml(box,m.reactions.map(r=>`<span>${esc(r)}</span>`).join(""));
}
function setReply(m){
  state.replyTo={id:m.id,quote:m.text.slice(0,140)};
  renderReplyBar();saveChatUi();
  $("#input").focus();
}
async function msgAction(m,act,e){
  if(act==="copy"){await writeClipboard(m.text);toast("已複製")}
  else if(act==="reply")setReply(m);
  else if(act==="react"){const r=e.target.getBoundingClientRect();msgMenu(m,r.left,r.top)}
  else if(act==="share"){
    if(canShare()){try{await shareVia({text:m.text});return}catch(err){}}
    const blob=new Blob([m.text],{type:"text/markdown"});
    const a=mkEl("a");a.href=URL.createObjectURL(blob);a.download="meowse-message.md";a.click();
    toast("已匯出訊息（本地分享，無公開連結）");
  }
  else if(act==="delete"){
    if(await confirmDialog("刪除這則訊息？","刪除後無法復原。訊息不能編輯。","刪除")){
      await del(`/api/chats/${state.chatId}/messages/${m.id}`);
      state.chat.messages=state.chat.messages.filter(x=>x.id!==m.id);renderMessages();toast("已刪除");
    }
  }
  else if(act==="speak"){
    const u=new SpeechSynthesisUtterance(m.text.replace(/[#*`>]/g,""));
    const voiceName=store.get("ttsVoice")||"";
    const rate=parseFloat(store.get("ttsRate")||"1")||1;
    u.lang=voiceName&&voiceName.length<=12?voiceName:"zh-TW";u.rate=Math.min(2,Math.max(0.5,rate));
    const v=speechSynthesis.getVoices().find(x=>x.name===voiceName||x.lang===voiceName);
    if(v)u.voice=v;
    speechSynthesis.speak(u)}
  else if(act==="track"){await post(`/api/chats/${state.chatId}/track`,{text:m.text.slice(0,200)});toast("已加入 Goals 追蹤")}
  else if(act==="todo"){
    const first=m.text.replace(/[#*>`]/g,"").split("\n").map(x=>x.trim()).find(Boolean)||"待辦";
    const r=await formDialog("存成待辦",[
      {name:"title",label:"標題",value:first.slice(0,80)},
      {name:"due",label:"期限（選填）",type:"datetime-local"}],
      "存成待辦","會出現在 Goals 的追蹤事項與首頁待辦。");
    if(!r||!r.title.trim())return;
    try{await post("/api/tracking",{title:r.title.trim(),detail:m.text.slice(0,2000),
      dueAt:r.due?new Date(r.due).getTime():null,chatId:state.chatId||""});
      toast("已存成待辦（Goals 可查看）")}
    catch(e){toast("存待辦失敗："+e.message,"error")}
  }
  else if(act==="space"){
    const first=m.text.replace(/[#*>`]/g,"").split("\n").map(x=>x.trim()).find(Boolean)||"結果";
    const r=await formDialog("建 Space",[{name:"title",label:"Space 名稱",value:first.slice(0,60)}],
      "建立","內容會存成 Library 裡的 Space 文件，之後可繼續編輯。");
    if(!r||!r.title.trim())return;
    const slug=r.title.trim().replace(/[^\w\u4e00-\u9fff-]+/g,"-").replace(/^-+|-+$/g,"")||"result";
    const path=`workspace/spaces/${slug}-${new Date().toISOString().slice(0,16).replace(/[-:T]/g,"")}.md`;
    try{await post("/api/spaces/file",{path,content:`# ${r.title.trim()}\n\n${m.text}\n`});
      toast("Space 已建立");state.libSection="spaces";switchView("library");
      guard(loadLibrary()).then(()=>previewSpace(path))}
    catch(e){toast("建 Space 失敗："+e.message,"error")}
  }
  else if(act==="schedule"){
    const first=m.text.replace(/[#*>`]/g,"").split("\n").map(x=>x.trim()).find(Boolean)||"排程";
    const r=await formDialog("設排程",[
      {name:"name",label:"排程名稱",value:first.slice(0,60)},
      {name:"time",label:"每天幾點執行",type:"time",value:"08:30"},
      {name:"prompt",label:"要做的事",type:"textarea",rows:3,value:m.text.slice(0,500)}],
      "建立排程","每天固定時間執行，結果回這個對話；之後可在狀態面板調整。");
    if(!r||!r.name.trim())return;
    const expr=cronFromSimple("daily",r.time||"08:30",1);
    if(!expr)return toast("時間格式不正確","error");
    try{await post("/api/schedules",{name:r.name.trim(),prompt:r.prompt,kind:"cron",expr,
      target:"chat",chatId:state.chatId||"",mode:"auto"});
      toast("排程已建立（每天 "+(r.time||"08:30")+"）")}
    catch(e){toast("設排程失敗："+e.message,"error")}
  }
}
/*scroll-follow-start*/
/* v0.24.7 捲動跟隨狀態機（純邏輯，node 真跑；規格見 docs/scroll-follow.zh-TW.md） */
const SCROLL_STICK_PX=80;
const SCROLL_SHOW_PX=240;
function makeScrollFollow(env){
  let following=true,unseen=0,streaming=false;
  function view(){
    const dist=env.dist(),hasNew=unseen>0||streaming;
    return{following,unseen,streaming,auto:env.auto(),
      show:dist>SCROLL_SHOW_PX||(hasNew&&dist>SCROLL_STICK_PX),
      label:unseen>0?`↓ ${unseen} 則新訊息`:streaming?"↓ 新回覆":"↓ 回到最新"};
  }
  function paint(){env.paint(view())}
  function clearNew(){unseen=0;streaming=false}
  return{
    view,paint,
    userUp(){following=false;paint()},
    onScrollPos(dist,dir){
      /* 捲回底部附近（向下或靜止）自動恢復；向上捲動途中不誤判 */
      if(dist<=SCROLL_STICK_PX&&dir>=0){following=true;clearNew()}
      paint()},
    send(){
      if(env.auto()){following=true;clearNew()}else following=false;
      paint();return following&&env.auto()},
    jump(){following=true;clearNew();
      /* 近距離平滑、遠距離直接跳（長對話不長距離平滑捲） */
      env.toBottom(env.dist()<=env.viewport()*1.5);paint()},
    snap(){following=true;clearNew();env.toBottom(false);paint()},
    restore(nearBottom){following=!!nearBottom;clearNew();paint()},
    settled(){streaming=false;paint()},
    contentGrown(kind){
      if(following&&env.auto())env.toBottom(false);
      else if(kind==="stream")streaming=true;
      else{unseen+=1;streaming=false}
      paint()},
  };
}
/*scroll-follow-end*/
/* 接線：progScrollUntil 守衛防程式化捲動誤判；paint 簽名去重不重複寫 DOM */
let progScrollUntil=0,lastScrollTop=0,jumpPaintSig="";
function progScrollTop(box,top){
  progScrollUntil=Date.now()+150;fxScrollTop(box,top);lastScrollTop=top}
const scrollFollow=makeScrollFollow({
  dist:()=>{const b=$("#messages");
    return b?Math.max(0,b.scrollHeight-b.scrollTop-b.clientHeight):0},
  viewport:()=>{const b=$("#messages");return b?b.clientHeight:0},
  auto:()=>!state.config||state.config.autoScrollFollow!==false,
  toBottom:smooth=>{const b=$("#messages");if(!b)return;
    progScrollUntil=Date.now()+(smooth?700:150);
    fxScrollToBottom(b,smooth&&!reducedMotion());
    state.nearBottom=true;lastScrollTop=b.scrollTop},
  paint:paintJumpBottom,
});
function paintJumpBottom(view){
  const j=$("#jumpBottom");if(!j)return;
  const sig=(view.show?"1":"0")+"|"+view.label;
  if(sig===jumpPaintSig)return;jumpPaintSig=sig;
  j.style.display=view.show?"block":"none";
  j.textContent=view.label;
  j.setAttribute("aria-label",view.label.replace("↓ ",""));
  j.classList.toggle("has-new",view.unseen>0||view.streaming);
}
function scrollFollowView(){return scrollFollow.view()}
function scrollFollowSnap(){scrollFollow.snap()}
function scrollFollowSend(){return scrollFollow.send()}
function scrollFollowContent(kind){scrollFollow.contentGrown(kind)}
function scrollFollowRestore(near){scrollFollow.restore(near)}
function scrollFollowPaint(){scrollFollow.paint()}
function scrollFollowSettled(){scrollFollow.settled()}
function scrollFollowUserUp(){
  /* 平滑跳底進行中使用者接管：停在原地，不繼續搶捲動 */
  const b=$("#messages");
  if(b&&progScrollUntil-Date.now()>200){
    fxScrollTop(b,b.scrollTop);progScrollUntil=0;lastScrollTop=b.scrollTop}
  scrollFollow.userUp();
}
function scrollBottom(){scrollFollow.snap()}
/* streaming bubble */
let streamRaf=0;
function paintStream(){
  if(streamRaf)return;
  streamRaf=raf(()=>{streamRaf=0;paintStreamNow()});
}
function paintStreamNow(){
  /* done/error/停止已先處理完（running=false）時，pending rAF 不可
     把「···處理中」泡泡畫回來（狀態列閒置、對話內殘留處理中） */
  if(!state.running)return;
  let el=$("#streamMsg");
  if(!el){insertHtml($("#msgWrap"),"beforeend",
    `<div class="msg assistant" id="streamMsg">${avatarHtml("sm","working")}
     <div class="bubble"><div class="body" id="streamBody"></div></div></div>`);el=$("#streamMsg")}
  setHtml($("#streamBody"),state.streamText?splitBubbles(state.streamText).map(seg=>`<div class="body seg-body">${md(seg)}</div>`).join('<hr class="seg-sep">'):
    '<span class="activity"><span class="typing"><i></i><i></i><i></i></span>處理中…</span>');
  /* 串流跟隨（paintStream 已 rAF 節流）；上捲後只提示新回覆 */
  scrollFollowContent("stream");
}
function clearStreamBubble(){
  /* 取消尚未觸發的 rAF，否則它會在清除後重建處理中泡泡 */
  if(streamRaf){cancelAnimationFrame(streamRaf);streamRaf=0}
  const el=$("#streamMsg");if(el)el.remove();state.streamText=""}
let runTimer=0;
function fmtElapsed(ms){const sec=Math.floor(ms/1000);return sec<60?sec+" 秒":Math.floor(sec/60)+" 分 "+(sec%60)+" 秒"}
function renderRunBar(){
  const bar=$("#runBar");if(!bar)return;
  if(!state.running||!state.runningSince){bar.style.display="none";return}
  const el=Date.now()-state.runningSince;
  bar.style.display="flex";
  setHtml(bar,`<span>處理中 · 已 ${fmtElapsed(el)}${el>180000?"（比平常久）":""}</span>
    <button class="btn" id="nudgeBtn" style="min-height:32px;padding:2px 12px">催進度</button>
    <span class="muted small">不用等它做完，Enter 插話、Alt+Enter 排隊下一件事</span>`);
  $("#nudgeBtn").onclick=()=>guard(nudgeProgress());
}
async function nudgeProgress(){
  const el=state.runningSince?fmtElapsed(Date.now()-state.runningSince):"未知";
  let subs=[];
  try{subs=await get("/api/subagents")}catch(e){}
  const runningSubs=(subs||[]).filter(x=>x.status==="running");
  const q=state.chat&&state.chat.queue||{};
  modal(`<h2>目前進度</h2>
    <p class="muted">這一輪已處理 ${esc(el)}。${state.streamText?`已產出約 ${state.streamText.length} 字，正在繼續。`:"還在思考或執行工具，尚未產出文字。"}</p>
    <p class="muted">插話待調整：${(q.steering||[]).length} 則 · 排隊下一件：${(q.followUp||[]).length} 則 · 背景子任務執行中：${runningSubs.length} 個</p>
    ${runningSubs.map(x=>`<p class="small">· ${esc(String(x.task).slice(0,60))}（${esc(x.progress||"執行中…")}）</p>`).join("")}
    <p class="muted small">催進度不會中斷工作：助理會在下一個空檔先回報階段、已完成與還剩什麼，再繼續做。</p>
    <div class="row" style="justify-content:flex-end;margin-top:16px">
      <button class="btn" onclick="closeModal()">知道了</button>
      <button class="btn primary" id="nudgeSend">請助理回報進度</button></div>`);
  $("#nudgeSend").onclick=async()=>{closeModal();
    await sendText("進度如何？先回報目前階段、已完成什麼、還剩什麼，不要中斷正在做的工作，回報完繼續。","steer")};
}
function setRunning(r){
  if(r&&!state.running)state.runningSince=Date.now();
  if(!r)state.runningSince=0;
  state.running=r;syncAvatarState();
  clearInterval(runTimer);
  if(r){renderRunBar();runTimer=every(renderRunBar,1000)}else renderRunBar();
  /* v0.14 處理中仍可對話：composer 永遠可輸入；有輸入文字時送出鈕是
     插話送出（steer），沒輸入時才是停止，避免打字後點按誤停任務 */
  const hasText=!!(input.value.trim()||state.attachments.length);
  /* v0.19.2 送出/停止分離（對齊 Muse）：送出鈕永遠是送出，執行中另有停止鈕 */
  $("#composer").classList.toggle("running",!!r);
  setHtml($("#sendBtn"),icon("send"));
  $("#sendBtn").disabled=!hasText;
  $("#sendBtn").title=r?"插話送出":"送出";
  $("#sendBtn").setAttribute("aria-label",r?"插話送出":"送出");
  const stopBtn=$("#stopBtn");if(stopBtn)setHtml(stopBtn,icon("stop"));
  $("#composerHint").textContent=r?"處理中：Enter 插話調整方向 · Alt+Enter 排隊接著做 · 可切換其他對話繼續聊":"Enter 送出 · Shift+Enter 換行";
  input.placeholder=r?"插話或排隊下一件事…":t("placeholder");
}
/* v0.16.4 清單藍點與 running 同步：running 事件/done/停止都即時更新
   清單條目，不靠 loadChats 偶然刷新（舊版 done 重複訊息分支不刷新，
   藍點殘留） */
function markListRunning(id,r){
  const c=state.chats.find(x=>x.id===id);
  if(c&&!!c.running!==!!r){c.running=!!r;renderChatList()}
}
/* v0.14 頭像名字下方即時狀態列（後端依優先序算 headline，SSE 推送） */
function renderStatusLine(){
  const svc=state.status&&state.status.service;
  const h=svc&&svc.headline;
  const el=$("#statusLine");if(!el)return;
  if(!h){$("#statusLineText").textContent="閒置";el.className="";return}
  /* v0.21 白話對映：後端 headline 術語在前端轉白話（誠實標示不變） */
  const net=svc.network;
  $("#statusLineText").textContent=(h.label||"閒置")
    .replace("示範模式（非真 Pi）","示範模式（未接 AI 引擎）")
    .replace("示範模式","示範模式")
    +(net&&net.total?` · 連線 ${net.online}/${net.total}${net.offline?"（"+net.offline+" 離線）":""}`:"");
  el.className=h.level||"";
  el.title=h.detail||"";
  state.statusTab=h.tab||"activity";
  syncAvatarState();
}
/* help / approval cards */
function helpHtml(chatId,help){
  const opts=help.options||[];
  return `<div class="help-card" data-help="${help.id}" data-chat="${chatId||""}">
    <h3>🙋 ${esc(help.title||"需要你幫忙")}</h3>
    ${help.message?`<div class="body">${md(help.message)}</div>`:""}
    ${help.scopeLabel?`<div class="muted small" style="margin-top:6px">一律允許的範圍：${esc(help.scopeLabel)}（僅此範圍，可在設定＞權限撤銷）</div>`:""}
    ${help.method==="confirm"?`<div class="row" style="margin-top:12px">
        <button class="btn primary" data-help-act="allow">允許這次</button>
        ${help.scope?`<button class="btn" data-help-act="always">以後同類都允許</button>`:""}
        <button class="btn danger" data-help-act="deny">拒絕</button></div>`
      :help.method==="select"?`<div style="margin-top:10px">${opts.map(o=>`<button class="chip" data-help-opt="${esc(o)}">${esc(o)}</button>`).join("")}</div>`
      :`<div class="row" style="margin-top:10px"><input class="grow" data-help-input placeholder="${esc(help.placeholder||"輸入…")}" value="${esc(help.prefill||"")}">
        <button class="btn primary" data-help-act="submit">送出</button><button class="btn" data-help-act="cancel">取消</button></div>`}
  </div>`;
}
function bindHelpCards(){
  $$("[data-help]").forEach(card=>{
    const id=card.dataset.help,chatId=card.dataset.chat;
    card.querySelectorAll("[data-help-act]").forEach(b=>b.onclick=()=>guard(answerHelp(chatId,id,b.dataset.helpAct,card)));
    card.querySelectorAll("[data-help-opt]").forEach(b=>b.onclick=()=>guard(answerHelp(chatId,id,"opt",card,b.dataset.helpOpt)));
  });
}
async function answerHelp(chatId,id,act,card,value){
  const body={chatId,helpId:id};
  if(act==="allow")body.confirmed=true;
  else if(act==="always"){body.confirmed=true;body.alwaysAllow=true}
  else if(act==="deny")body.confirmed=false;
  else if(act==="cancel")body.cancelled=true;
  else if(act==="opt")body.value=value;
  else if(act==="submit")body.value=card.querySelector("[data-help-input]").value;
  try{await post("/api/help",body)}
  catch(e){state.helps.delete(id);card.remove();
    toast("這張卡已失效（逾時或已在別處回覆），已移除","error");
    if($("#statusPanel").classList.contains("open"))guard(renderStatusPanel());return}
  state.helps.delete(id);card.remove();toast("已回覆");
  if($("#statusPanel").classList.contains("open"))guard(renderStatusPanel());
}
function showHelp(chatId,help){
  const dup=state.helps.has(help.id);
  state.helps.set(help.id,{chatId,help});
  if(chatId===state.chatId&&!$(`[data-help="${help.id}"]`)){
    insertHtml($("#msgWrap"),"beforeend",helpHtml(chatId,help));bindHelpCards();scrollFollowContent("message")}
  if(dup)return;
  /* 正在看這個對話：核准卡本身可見，不再跳 toast 打斷 */
  const viewing=chatId===state.chatId&&!docHidden()&&state.view==="chat";
  if(!viewing)toast("需要你幫忙："+(help.title||"核准"),"",()=>openStatusPanel("approvals"));
  renderNav();
}
/* composer */
const input=$("#input");
function autoGrow(){
  const tall=$("#composer").classList.contains("tall");
  input.style.height="auto";
  input.style.height=Math.min(input.scrollHeight,tall?innerHeight*0.5:180)+"px";
  /* 長輸入摺疊/展開：超過 300 字出現展開鈕 */
  $("#expandBtn").style.display=input.value.length>300?"flex":"none";
}
$("#expandBtn").onclick=()=>{$("#composer").classList.toggle("tall");autoGrow();input.focus()};
fxOn(input,"input",()=>{autoGrow();scheduleDraftSave();setRunning(state.running);renderChipBar()});
fxOn(input,"keydown",e=>{
  /* IME 組字中不送出（含舊瀏覽器 keyCode 229） */
  if(e.isComposing||e.keyCode===229)return;
  if(e.key==="Enter"&&e.altKey){e.preventDefault();guard(sendFromInput("followUp"))}
  else if(e.key==="Enter"&&!e.shiftKey){e.preventDefault();guard(sendFromInput())}
});
$("#sendBtn").onclick=()=>guard(sendFromInput());
setHtml($("#stopBtn"),icon("stop"));
$("#stopBtn").onclick=()=>guard(stopStreaming());
