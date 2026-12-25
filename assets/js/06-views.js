/* ============ Feed ============ */
async function loadFeed(){
  const box=$("#feedInner");setHtml(box,"<h1>Feed</h1>"+skeleton());
  try{
    const [feed,cfg]=await Promise.all([get("/api/feed"),get("/api/config")]);
    state.feed=feed;state.config={...state.config,...cfg};
    renderFeed();
  }catch(e){setHtml(box,"<h1>Feed</h1>"+errorCard(e.message));bindRetry(box,loadFeed)}
}
function renderFeed(){
  const brief=state.config.feedPrompt||"";
  setHtml($("#feedInner"),`
    <h1>Feed</h1><p class="muted">${t("feedSub")}</p>
    <div class="card">
      <div class="kicker">你的需求</div>
      <p style="margin:6px 0">${brief?esc(brief):'<span class="muted">'+t("feedBriefEmpty")+'</span>'}</p>
      <div class="row"><button class="btn" id="feedEdit">${t("edit")}</button>
      <button class="btn primary" id="feedGen">${t("generate")}</button>
      <span class="grow"></span>
      <input id="feedSearch" type="search" placeholder="${t("searchPosts")}" aria-label="Feed" style="max-width:200px"></div>
      <div id="feedEditBox" style="display:none;margin-top:12px">
        <textarea id="feedBrief" rows="3" style="width:100%" placeholder="例如：每天整理 AI／半導體重點與我的目標進度，短、附來源。">${esc(brief)}</textarea>
        <div class="row" style="margin-top:8px"><button class="btn primary" id="feedSave">${t("saveGenerate")}</button>
        <button class="btn" id="feedCancel">${t("cancel")}</button></div>
      </div>
    </div>
    <div id="feedList"></div>`);
  const draw=q=>{
    const list=state.feed.filter(f=>!q||(f.title+f.body).toLowerCase().includes(q.toLowerCase()));
    setHtml($("#feedList"),list.length?list.slice(0,state.feedShown).map(f=>`
      <article class="card feed-card" data-feed="${f.id}">
        <div class="kicker">${esc(f.kicker||f.category||"短帖")}</div>
        <h2>${esc(f.title)}</h2>
        <div class="body">${md(f.body)}</div>
        <div class="muted small">${fmtTime(f.ts)}${f.why?" · "+esc(f.why):""}</div>
        ${f.citationNote?`<div class="muted small">${t("citationNote")}：${esc(f.citationNote)}</div>`:""}
        <div class="card-actions">
          ${f.ideaId?`<button data-fact="runidea" style="color:var(--accent-text);font-weight:600">${t("runIdea")}</button>`:""}
          <button data-fact="love" class="${f.loved?"loved":""}">${icon("heart",16)} 喜歡</button>
          <button data-fact="discuss">${icon("chat",16)} ${t("discuss")}</button>
          <button data-fact="why">為什麼</button>
          <span class="grow"></span>
          <button data-fact="delete">${icon("trash",16)} ${t("delete")}</button>
        </div>
      </article>`).join("")
      +(list.length>state.feedShown?`<div class="virt-bar"><button class="btn" id="feedMore">載入更多（還有 ${list.length-state.feedShown} 則）</button></div>`:"")
      :emptyState("還沒有帖子","寫好你的需求後按「產生」。"));
    const fm=$("#feedMore");if(fm)fm.onclick=()=>{state.feedShown+=30;draw(q)};
    $$("#feedList [data-feed]").forEach(card=>{
      const f=state.feed.find(x=>x.id===card.dataset.feed);
      card.querySelectorAll("[data-fact]").forEach(b=>b.onclick=()=>guard(feedAction(f,b.dataset.fact)));
    });
  };
  draw("");
  fxOn($("#feedSearch"),"input",e=>draw(e.target.value));
  $("#feedEdit").onclick=()=>{$("#feedEditBox").style.display="block";$("#feedBrief").focus()};
  $("#feedCancel").onclick=()=>$("#feedEditBox").style.display="none";
  $("#feedSave").onclick=async()=>{
    await put("/api/config",{feedPrompt:$("#feedBrief").value.trim()});
    toast("需求已儲存，正在產生新帖…");await post("/api/feed/generate",{});guard(loadFeed());
  };
  $("#feedGen").onclick=async()=>{await post("/api/feed/generate",{});toast("已在背景產生，完成後出現")};
}
async function feedAction(f,act){
  if(act==="runidea"){
    await patch("/api/ideas/"+f.ideaId,{status:"done"});
    await newChat(f.title.slice(0,30),`執行這個想法：${f.title}\n\n${f.body}`)}
  else if(act==="love"){await patch("/api/feed/"+f.id,{loved:!f.loved});f.loved=!f.loved;renderFeed()}
  else if(act==="discuss"){await post(`/api/feed/${f.id}/discuss`,{});
    await newChat("討論："+f.title.slice(0,24),
    `我們來討論這則短帖：\n\n**${f.title}**\n\n${f.body}`)}
  else if(act==="why")toast(f.why||"依你的需求與記憶產生");
  else if(act==="delete"){
    if(await confirmDialog("刪除這則帖子？","刪除後，之後會少寫類似主題。","刪除")){
      await del("/api/feed/"+f.id);state.feed=state.feed.filter(x=>x.id!==f.id);renderFeed();}
  }
}
/* ============ Ideas ============ */
async function loadIdeas(){
  const box=$("#ideasInner");setHtml(box,"<h1>Ideas</h1>"+skeleton());
  try{state.ideas=await get("/api/ideas");renderIdeas()}
  catch(e){setHtml(box,"<h1>Ideas</h1>"+errorCard(e.message));bindRetry(box,loadIdeas)}
}
function renderIdeas(){
  const now=Date.now();
  const open=state.ideas.filter(i=>i.status==="open"&&(!i.expiresAt||i.expiresAt>now));
  const done=state.ideas.filter(i=>i.status!=="open");
  setHtml($("#ideasInner"),`
    <div class="row"><div class="grow"><h1>Ideas</h1>
    <p class="muted">${t("ideasSub")}</p></div>
    <button class="btn" id="ideasGen">產生建議</button></div>
    <div id="ideaList">${open.length?open.map(i=>`
      <article class="card idea-card" data-idea="${i.id}">
        <div class="kicker">建議</div>
        <h2 style="font-size:19px;margin:4px 0 6px">${esc(i.title)}</h2>
        <div class="body">${md(i.body)}</div>
        ${i.rationale?`<p class="muted small">理由：${esc(i.rationale)}</p>`:""}
        ${(i.sources&&i.sources.length)?`<p class="muted small">來源：${i.sources.map(x=>esc(x.title||x.url||"")).join("、")}</p>`:""}
        ${i.runSubagentId?`<p class="muted small" data-subprogress="${esc(i.runSubagentId)}">執行中…</p>`:""}
        <div class="card-actions">
          <button data-iact="run" style="color:var(--accent-text);font-weight:600">執行</button>
          <button data-iact="goal">變成目標</button>
          <span class="grow"></span>
          <button data-iact="skip">略過</button>
        </div>
      </article>`).join(""):emptyState("目前沒有建議卡","按「產生建議」讓喵斯想幾個。")}
    </div>
    ${done.length?`<h3 class="muted" style="margin-top:28px">已處理</h3>`+done.map(i=>
      `<div class="list-row"><span class="grow">${esc(i.title)}</span><span class="pill">${i.status==="done"?"已執行":"已略過"}</span></div>`).join(""):""}
    <div class="card"><strong>記下自己的想法</strong>
      <div class="field"><input id="ideaTitle" placeholder="標題"></div>
      <div class="field"><textarea id="ideaBody" rows="2" placeholder="說明（選填）"></textarea></div>
      <button class="btn" id="ideaAdd">新增</button></div>`);
  $("#ideasGen").onclick=async()=>{await post("/api/ideas/generate",{});toast("已在背景策展建議")};
  $("#ideaAdd").onclick=async()=>{
    const t=$("#ideaTitle").value.trim();if(!t)return toast("先填標題","error");
    await post("/api/ideas",{title:t,body:$("#ideaBody").value});guard(loadIdeas())};
  $$("#ideaList [data-idea]").forEach(card=>{
    const idea=state.ideas.find(x=>x.id===card.dataset.idea);
    card.querySelectorAll("[data-iact]").forEach(b=>b.onclick=()=>guard(ideaAction(idea,b.dataset.iact)));
    let sx=null;
    fxOn(card,"touchstart",e=>sx=e.touches[0].clientX,{passive:true});
    fxOn(card,"touchmove",e=>{if(sx===null)return;
      const dx=e.touches[0].clientX-sx;card.style.transform=`translateX(${dx}px)`;
      card.style.opacity=String(1-Math.min(Math.abs(dx)/220,.6))},{passive:true});
    fxOn(card,"touchend",e=>{if(sx===null)return;
      const dx=e.changedTouches[0].clientX-sx;sx=null;
      card.style.transform="";card.style.opacity="";
      if(dx>90)guard(ideaAction(idea,"run"));else if(dx<-90)guard(ideaAction(idea,"skip"))});
  });
}
async function ideaAction(idea,act){
  if(act==="run"){
    await patch("/api/ideas/"+idea.id,{status:"done"});
    await newChat(idea.title.slice(0,30),`執行這個想法：${idea.title}\n\n${idea.body}`);
  }else if(act==="goal"){
    await post("/api/goals",{title:idea.title,detail:idea.body});
    await patch("/api/ideas/"+idea.id,{status:"done"});
    toast("已變成目標");switchView("goals");
  }else if(act==="skip"){
    await patch("/api/ideas/"+idea.id,{status:"skipped"});guard(loadIdeas());
  }
}
/* ============ Goals ============ */
async function loadGoals(){
  const box=$("#goalsInner");setHtml(box,"<h1>Goals</h1>"+skeleton());
  try{
    [state.goals,state.tracking]=await Promise.all([get("/api/goals"),get("/api/tracking")]);
    renderGoals();
  }catch(e){setHtml(box,"<h1>Goals</h1>"+errorCard(e.message));bindRetry(box,loadGoals)}
}
function trackingRow(t){
  const eff=t.effectiveStatus||t.status;
  const label=eff==="done"?"已完成":eff==="overdue"?"已逾期":"進行中";
  return `<div class="list-row" data-tracking="${esc(t.id)}">
    <span class="grow"><strong>${esc(t.title)}</strong>
    <span class="pill ${eff==="done"?"ok":eff==="overdue"?"bad":""}">${label}</span><br>
    <span class="muted small">${t.dueAt?"期限："+fmtTime(t.dueAt):"無期限"}${t.detail?" · "+esc(t.detail):""}</span></span>
    ${t.status!=="done"?`<button class="btn primary" data-tact="complete">完成</button>`:""}
    <button class="btn" data-tact="delete" aria-label="刪除追蹤">${icon("trash",15)}</button></div>`;
}
function goalCard(g,sub){
  const logs=g.logs||[];
  return `<article class="card goal-card ${sub?"subgoal":""}" data-goal="${g.id}" draggable="true">
    <div class="row"><strong class="grow" style="font-size:16.5px">${esc(g.title)}</strong>
      ${g.muted?'<span class="pill">已靜音提醒</span>':""}
      <span class="pill ${g.status==="done"?"ok":""}">${g.status==="done"?"已完成":"進行中"}</span>
      <button class="btn" data-gact="up" aria-label="上移目標" title="上移">↑</button>
      <button class="btn" data-gact="down" aria-label="下移目標" title="下移">↓</button></div>
    ${g.detail?`<p class="muted" style="margin:6px 0">${esc(g.detail)}</p>`:""}
    ${logs.length?`<div class="small" style="margin-top:8px">${logs.slice(-4).map((l,li)=>
      `<div class="list-row"><span class="muted">${fmtTime(l.ts)}</span><span class="grow">${esc(String(l.text).slice(0,300))}${l.editedAt?' <span class="pill">已編輯</span>':""}</span>
      <button class="btn" data-logedit="${logs.length-Math.min(4,logs.length)+li}" aria-label="${t("editLog")}">${icon("edit",14)}</button>
      <button class="btn" data-logdel="${logs.length-Math.min(4,logs.length)+li}" aria-label="${t("deleteLog")}">${icon("trash",14)}</button></div>`).join("")}</div>`:""}
    <div class="card-actions">
      <button data-gact="log">加進度</button>
      <button data-gact="sub" class="goal-secondary">新增子目標</button>
      <button data-gact="briefing" class="goal-secondary">產生簡報</button>
      <button data-gact="checkin" class="goal-secondary">Check-in 排程</button>
      <button data-gact="mute" class="goal-secondary">${g.muted?"取消靜音":"靜音提醒"}</button>
      <button data-gact="more" class="goal-more" aria-label="更多目標操作">${icon("more",16)} 更多</button>
      <span class="grow"></span>
      <button data-gact="toggle">${g.status==="done"?"重開":"完成"}</button>
      <button data-gact="delete" aria-label="刪除目標">${icon("trash",15)}</button>
    </div></article>`;
}
function renderGoals(){
  const tops=state.goals.filter(g=>!g.parentId)
    .filter(g=>state.goalFilter==="all"||g.status===(state.goalFilter==="active"?"active":"done"))
    .sort((a,b)=>(a.sortOrder||0)-(b.sortOrder||0));
  setHtml($("#goalsInner"),`
    <div class="row"><div class="grow"><h1>Goals</h1>
    <p class="muted">${t("goalsSub")}</p></div>
    <div class="seg">${[["active",t("active")],["done",t("done")],["all",t("all")]].map(([v,l])=>
      `<button data-gfilter="${v}" class="${state.goalFilter===v?"active":""}">${l}</button>`).join("")}</div></div>
    <div id="goalList">${tops.length?tops.map(g=>goalCard(g)+
      state.goals.filter(x=>x.parentId===g.id).map(x=>goalCard(x,true)).join("")).join("")
      :emptyState("還沒有目標","在聊天裡說「幫我建立目標…」，或在下方新增。")}</div>
    <h3 style="margin-top:28px">${t("tracking")}</h3>
    <p class="muted">${t("trackingSub")}</p>
    <div class="card" id="trackingList">
      ${state.tracking.length?state.tracking.map(trackingRow).join("")
        :emptyState("尚無追蹤事項","在聊天裡說「追蹤這件事，期限…」，或在下方新增。")}
      <div class="field"><label>${t("newTracking")}</label><input id="trackTitle" placeholder="${t("newTracking")}"></div>
      <div class="field"><label>${t("dueOptional")}</label><input id="trackDue" type="datetime-local"></div>
      <button class="btn" id="trackAdd">${t("addTracking")}</button>
    </div>
    <div class="card"><strong>${t("newGoal")}</strong>
      <div class="field"><input id="goalTitle" placeholder="${t("goalTitle")}"></div>
      <div class="field"><textarea id="goalDetail" rows="2" placeholder="${t("goalDetail")}"></textarea></div>
      <button class="btn primary" id="goalAdd">${t("createGoal")}</button></div>`);
  $$("#goalsInner [data-gfilter]").forEach(b=>b.onclick=()=>{state.goalFilter=b.dataset.gfilter;renderGoals()});
  $("#trackAdd").onclick=async()=>{
    const t=$("#trackTitle").value.trim();if(!t)return toast("先填追蹤標題","error");
    const due=$("#trackDue").value?new Date($("#trackDue").value).getTime():null;
    await post("/api/tracking",{title:t,dueAt:due});guard(loadGoals())};
  $$("#trackingList [data-tracking]").forEach(row=>{
    const t=state.tracking.find(x=>x.id===row.dataset.tracking);
    row.querySelectorAll("[data-tact]").forEach(b=>b.onclick=async()=>{
      if(b.dataset.tact==="complete"){await post(`/api/tracking/${t.id}/complete`,{});toast("已完成")}
      else if(await confirmDialog("刪除追蹤事項？",t.title,"刪除"))await del("/api/tracking/"+t.id);
      guard(loadGoals())});
  });
  $("#goalAdd").onclick=async()=>{
    const t=$("#goalTitle").value.trim();if(!t)return toast("先填標題","error");
    await post("/api/goals",{title:t,detail:$("#goalDetail").value});guard(loadGoals())};
  $$("#goalList [data-goal]").forEach(card=>{
    const g=state.goals.find(x=>x.id===card.dataset.goal);
    card.querySelectorAll("[data-gact]").forEach(b=>b.onclick=e=>guard(goalAction(g,b.dataset.gact,e)));
    card.querySelectorAll("[data-logedit]").forEach(b=>b.onclick=async()=>{
      const idx=+b.dataset.logedit;const text=await promptDialog(t("editLog"),"進度內容",g.logs[idx].text,{textarea:true,rows:3});
      if(text!==null){await patch(`/api/goals/${g.id}/log/${idx}`,{text});guard(loadGoals())}});
    card.querySelectorAll("[data-logdel]").forEach(b=>b.onclick=async()=>{
      if(await confirmDialog(t("deleteLog")+"？",g.logs[+b.dataset.logdel].text,t("delete"))){
        await del(`/api/goals/${g.id}/log/${b.dataset.logdel}`);guard(loadGoals())}});
    fxOn(card,"dragstart",()=>card.classList.add("dragging"));
    fxOn(card,"dragend",()=>card.classList.remove("dragging"));
    fxOn(card,"dragover",e=>e.preventDefault());
    fxOn(card,"drop",async e=>{
      e.preventDefault();
      const drag=$(".goal-card.dragging");if(!drag||drag===card)return;
      const from=state.goals.find(x=>x.id===drag.dataset.goal);
      const order=tops.map(x=>x.id);
      order.splice(order.indexOf(from.id),1);
      order.splice(order.indexOf(g.id),0,from.id);
      for(let i=0;i<order.length;i++)await patch("/api/goals/"+order[i],{sortOrder:i});
      guard(loadGoals());
    });
  });
}
async function moveGoal(g,dir){
  const siblings=state.goals.filter(x=>(x.parentId||null)===(g.parentId||null))
    .sort((a,b)=>(a.sortOrder||0)-(b.sortOrder||0));
  const i=siblings.findIndex(x=>x.id===g.id),j=i+dir;
  if(i<0||j<0||j>=siblings.length)return;
  [siblings[i],siblings[j]]=[siblings[j],siblings[i]];
  for(let k=0;k<siblings.length;k++)await patch("/api/goals/"+siblings[k].id,{sortOrder:k});
  guard(loadGoals());
}
async function goalAction(g,act,e){
  if(act==="up")return moveGoal(g,-1);
  if(act==="down")return moveGoal(g,1);
  if(act==="more"){
    const r=e&&e.currentTarget?e.currentTarget.getBoundingClientRect():{left:40,bottom:120};
    showMenu(Math.max(10,r.left-140),r.bottom+4,[
      {label:"新增子目標",fn:()=>guard(goalAction(g,"sub"))},
      {label:"產生簡報",fn:()=>guard(goalAction(g,"briefing"))},
      {label:"Check-in 排程",fn:()=>guard(goalAction(g,"checkin"))},
      {label:g.muted?"取消靜音":"靜音提醒",fn:()=>guard(goalAction(g,"mute"))},
      {label:"上移",fn:()=>guard(goalAction(g,"up"))},
      {label:"下移",fn:()=>guard(goalAction(g,"down"))},
    ]);return;
  }
  if(act==="log"){const t=await promptDialog("加進度","進度內容","",{textarea:true,rows:3,okLabel:"加入"});
    if(t&&t.trim()){await post(`/api/goals/${g.id}/log`,{text:t.trim()});guard(loadGoals())}}
  else if(act==="sub"){const t=await promptDialog("新增子目標","子目標標題","",{okLabel:"建立"});
    if(t&&t.trim()){await post("/api/goals",{title:t.trim(),parentId:g.id});guard(loadGoals())}}
  else if(act==="briefing"){await post(`/api/goals/${g.id}/briefing`,{});toast("簡報在背景產生，完成後附在目標日誌")}
  else if(act==="checkin"){
    const expr=await promptDialog("Check-in 排程","排程時間（cron 五欄：分 時 日 月 週）","0 9 * * 1",
      {hint:"例：0 9 * * 1 = 每週一 9:00；30 8 * * * = 每天 8:30；0 9 * * 1-5 = 平日 9:00。",okLabel:"建立排程"});
    if(expr&&expr.trim()){await post("/api/schedules",{name:"目標 check-in："+g.title,kind:"cron",expr:expr.trim(),
      prompt:`檢查目標「${g.title}」進度並提醒下一步。`,target:"inbox",goalId:g.id,mode:"fast"});
      toast("定期檢查已建立，在「即將到來」看得到")}}
  else if(act==="mute"){await patch("/api/goals/"+g.id,{muted:!g.muted});guard(loadGoals())}
  else if(act==="toggle"){await patch("/api/goals/"+g.id,{status:g.status==="done"?"active":"done"});guard(loadGoals())}
  else if(act==="delete"){
    if(await confirmDialog("刪除目標？","子目標與其 check-in 排程會一併刪除。","刪除")){
      await del("/api/goals/"+g.id);guard(loadGoals())}}
}
