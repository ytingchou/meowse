function activityHtml(act,svc,selfImprove,upcomingOnly,schedRow,schedules){
  const upcoming=schedules.filter(s=>s.enabled);
  const inboxHtml=`
    <h4 id="inboxSection">收件匣${inboxUnreadCount()?`（${inboxUnreadCount()} 則未讀）`:""}</h4>
    ${(act.inbox&&act.inbox.length)?act.inbox.slice(0,10).map(i=>`
      <div class="list-row"><span class="grow"><strong>${esc(i.title)}</strong>${i.read?"":' <span class="pill warn">未讀</span>'}<br>
      <span class="small">${esc(String(i.body).slice(0,220))}</span></span>
      ${i.read?"":`<button class="btn" data-inboxread="${i.id}">已讀</button>`}</div>`).join("")
      :'<p class="muted">收件匣是空的</p>'}
    ${(act.inbox&&act.inbox.length>10)?`<p class="muted small">還有 ${act.inbox.length-10} 則未顯示（先處理上面 10 則，或全部標已讀）</p>`:""}
    <button class="btn" id="inboxReadAll">全部標已讀</button>
      `;
  const missedSched=schedules.filter(s=>s.missed>0);
  return `
    ${missedSched.length?`<div class="help-card"><h3>${missedSched.length} 個排程曾在 Meowse 未執行期間錯過</h3>
      <p class="muted small" style="margin:4px 0 8px">一次性排程已補跑一次（結果標示遲到）；週期排程已排到下一次，不會連續補跑。電腦關機期間排程不會執行，這是本地版的限制。</p>
      <div class="small">${missedSched.slice(0,5).map(s=>`${esc(s.name)}（錯過 ${s.missed} 次）`).join("、")}</div></div>`:""}
    ${svc&&svc.pendingApprovals?`<div class="help-card"><h3>有 ${svc.pendingApprovals} 件待你核准</h3><button class="btn primary" onclick="openStatusPanel('approvals')">查看</button></div>`:""}
    ${upcomingOnly?"":inboxHtml}
    ${svc?`<details><summary><h4 style="display:inline">服務狀態</h4></summary>
    <div class="card" style="margin:6px 0">
      <div class="row"><span class="grow"><strong>${esc(svc.headline.label)}</strong>
        <span class="muted small">v${esc(svc.version)} · ${svc.supervised?"supervisor 監控中":"無 supervisor（--no-supervisor）"}</span></span>
        <span class="pill ${svc.headline.level==="bad"?"bad":svc.headline.level==="warn"?"warn":"ok"}">${esc(svc.state)}</span></div>
      <p class="muted small" style="margin:6px 0">等待核准 ${svc.pendingApprovals} · 對話處理中 ${svc.chatsRunning} · 背景子任務 ${svc.subagentsRunning} · 排程 ${svc.schedulesRunning}${svc.patrolRunning?" · 巡邏中":""} · 未讀 ${svc.unreadInbox}<br>
      supervisor 重啟 ${svc.supervisor.restartCount||0} 次 · 崩潰 ${svc.supervisor.crashCount||0} 次${svc.supervisor.lastCrashReason?` · 上次崩潰：${esc(svc.supervisor.lastCrashReason)}`:""}<br>
      更新模式 ${esc(svc.update.mode||"notify")}${svc.update.updateAvailable?` · 有新版 v${esc(svc.update.lastLatest)}`:""}${svc.update.downloaded?" · 已下載待套用":""}${svc.update.pendingRestart?" · 已套用待重啟":""}${svc.update.lastError?`<br>⚠️ 更新檢查：${esc(svc.update.lastError)}`:""}</p>
      <div class="row"><button class="btn" id="svcRestart">重啟服務</button>
      <button class="btn" id="svcSettings">更新設定</button></div>
    </div></details>`:""}
    ${activitySchedHtml(upcoming,schedRow,selfImprove,upcomingOnly,act)}
    <h4>即將到來的排程</h4>
    ${upcoming.length?upcoming.map(schedRow).join(""):'<p class="muted">尚無啟用中的排程</p>'}
    <div class="row" style="margin-top:10px">
      <button class="btn" id="schedNew">新增排程</button>
      <button class="btn" id="schedTemplates">範本</button>
      <button class="btn" id="schedAll">全部排程</button>
    </div>
    <div id="schedBox"></div>
    ${selfImprove?`<h4>自我改進（每日整理）</h4>
    <div class="card" style="margin:6px 0">
      <div class="set-row" style="border:0;padding:2px 0"><span class="grow"><label>每日自我改進</label><br>
        <span class="muted small">規則式整理記憶/人物/目標/PROFILE/skill 建議，每項變更記 memory/NOTES.md（依主動設定，可關）</span></span>
        <label class="switch"><input type="checkbox" id="siEnabled" ${selfImprove.settings.selfImproveEnabled?"checked":""}><i></i></label></div>
      <div class="set-row" style="border:0;padding:2px 0"><span class="grow"><label>中斷補跑</label><br>
        <span class="muted small">程式重啟時執行中的排程標 interrupted 並補跑一次（關閉則只標示）</span></span>
        <label class="switch"><input type="checkbox" id="siRerun" ${selfImprove.settings.rerunInterrupted?"checked":""}><i></i></label></div>
      <div class="row" style="margin-top:8px">
        <button class="btn" id="siRun">立即整理</button>
        <button class="btn" id="siNotes">查看 NOTES 變更紀錄</button>
      </div>
      <div id="siOut" class="muted small" style="margin-top:8px"></div>
    </div>`:""}
    ${upcomingOnly?"":`
    <h4>${t("workflow")}</h4>
    <div id="wfBox"><p class="muted small">載入中…</p></div>
    <h4>背景子任務</h4>
    ${(act.subagents&&act.subagents.length)?act.subagents.slice(0,10).map(sa=>{
      const st={running:"執行中",done:"完成",failed:"沒完成",stopped:"已停止",interrupted:"已中斷"}[sa.status]||sa.status;
      const mins=Math.max(0,Math.round(((sa.finishedAt||Date.now())-sa.createdAt)/60000));
      const stale=sa.status==="running"&&Date.now()-sa.createdAt>30*60000;
      return `
      <div class="list-row"><span class="grow">${esc(sa.task.slice(0,80))}<br>
      <span class="muted small">${esc(st)} · ${fmtTime(sa.createdAt)} · ${mins} 分鐘${stale?" · ⚠️ 跑很久了，可能卡住，可停止後重跑":""}</span>
      ${sa.status==="running"?`<br><span class="small muted" data-subprogress="${sa.id}">${esc(sa.progress||"執行中…")}</span>`:""}
      ${sa.result?`<br><span class="small">${esc(sa.result.slice(0,200))}</span>`:""}</span>
      ${sa.status==="running"?`<button class="btn danger" data-stopsub="${sa.id}">停止</button>`:""}
      ${(sa.status==="failed"||sa.status==="interrupted")?`<button class="btn" data-retrysub="${sa.id}">重跑</button>`:""}</div>`}).join("")
      :'<p class="muted">尚無背景子任務</p>'}
    ${state.running?`<div class="list-row"><span class="grow">目前對話執行中</span>
      <button class="btn danger" id="stopChatBtn">停止</button></div>`:""}
    <h4>追蹤事項</h4>
    ${(act.tracking&&act.tracking.length)?act.tracking.slice(0,10).map(t=>`
      <div class="list-row"><span class="grow">${esc(t.title)}<br>
      <span class="muted small">${t.effectiveStatus==="overdue"?"已逾期":t.status==="done"?"已完成":"進行中"}${t.dueAt?" · 期限 "+fmtTime(t.dueAt):""}</span></span>
      ${t.status!=="done"?`<button class="btn" data-trackcomplete="${esc(t.id)}">完成</button>`:""}</div>`).join("")
      :'<p class="muted">尚無追蹤事項（Goals 頁新增）</p>'}
    <h4>通知歷史</h4>
    ${(act.notifications&&act.notifications.length)?act.notifications.slice(0,15).map(n=>`
      <div class="list-row"><span class="pill ${n.notifyLevel==="interrupt"?"warn":n.level==="error"?"bad":""}">${esc({approval:"核准",schedule:"排程",patrol:"巡邏",feed:"Feed",ideas:"Ideas",update:"更新",system:"系統"}[n.category]||n.category||"通知")}</span>
      <span class="grow">${esc(n.message||"")}${n.count>1?` <span class="muted">（合併 ×${n.count}）</span>`:""}<br>
      <span class="muted small">${fmtTime(n.ts)} · ${esc({interrupt:"即時打斷",normal:"一般",quiet:"安靜累積"}[n.notifyLevel]||"")}</span></span></div>`).join("")
      :'<p class="muted">尚無通知紀錄（本次啟動以來）</p>'}
    <h4>核准歷史</h4>
    ${(act.approvalHistory&&act.approvalHistory.length)?act.approvalHistory.slice(0,20).map(a=>
      `<div class="list-row"><span class="pill ${a.decision==="allow"?"ok":a.decision==="deny"?"bad":"warn"}">${esc(a.decision)}</span>
      <span class="grow">${esc(a.title||"")}<br>
      <span class="muted small">${fmtTime(a.ts)} · ${esc(a.source||"")}${a.scope?" · "+esc(a.scope):""}</span></span></div>`).join("")
      :'<p class="muted">尚無核准歷史</p>'}
    <h4>近期活動</h4>
    ${(act.activity&&act.activity.length)?act.activity.slice(0,20).map(a=>
      `<div class="list-row"><span class="muted">${fmtTime(a.ts)}</span><span class="grow">${esc(a.text)}</span></div>`).join("")
      :'<p class="muted">尚無活動紀錄</p>'}`}
  `;
}
/*P5*/
function activitySchedHtml(upcoming,schedRow,selfImprove,upcomingOnly,act){
  return ``;
}
function bindActivityService(schedules,schedRow,bindSched){
  const svcR=$("#svcRestart");
  if(svcR)svcR.onclick=async()=>{
    if(!await confirmDialog("重啟服務？","supervisor 會重新啟動 Meowse；進行中的對話串流會中斷，草稿與排程狀態保留。","重啟"))return;
    try{const r=await post("/api/service/restart",{});toast(r.message||"重啟中")}
    catch(e){toast(e.message,"error")}};
  const svcS=$("#svcSettings");
  if(svcS)svcS.onclick=()=>openSettings("general");
  const siE=$("#siEnabled"),siR=$("#siRerun");
  if(siE)siE.onchange=async()=>{await put("/api/self-improve/settings",{selfImproveEnabled:siE.checked});
    toast(siE.checked?"自我改進已開啟":"自我改進已關閉");guard(renderStatusPanel())};
  if(siR)siR.onchange=async()=>{await put("/api/self-improve/settings",{rerunInterrupted:siR.checked});
    toast(siR.checked?"中斷補跑已開啟":"中斷只標示不補跑")};
  const siRun=$("#siRun");
  if(siRun)siRun.onclick=async()=>{siRun.disabled=true;siRun.textContent="整理中…";
    const r=await post("/api/self-improve/run",{});
    $("#siOut").textContent=r.message||"完成";siRun.disabled=false;siRun.textContent="立即整理"};
  const siNotes=$("#siNotes");
  if(siNotes)siNotes.onclick=async()=>{
    const d=await get("/api/self-improve/notes");
    modal(`<h2>NOTES 變更紀錄</h2><p class="muted">memory/NOTES.md — 自我改進每項變更可查</p>
      <div class="body" style="max-height:60dvh;overflow-y:auto">${d.content?md(d.content):'<p class="muted">尚無紀錄（還沒跑過自我改進）</p>'}</div>`)};
  $("#schedAll").onclick=()=>{
    setHtml($("#schedBox"),"<h4>全部排程</h4>"+(schedules.length?schedules.map(schedRow).join(""):'<p class="muted">尚無排程</p>'));
    bindSched();
  };
  $("#schedTemplates").onclick=async()=>{
    let tpls=[];
    try{tpls=(await get("/api/v20/schedule-templates")).templates||[]}catch(e){toast(e.message,"error");return}
    setHtml($("#schedBox"),"<h4>排程範本</h4>"+tpls.map(t=>
      `<div class="list-row"><span class="grow"><strong>${esc(t.name)}</strong><br>
      <span class="muted small">${esc(t.description)} · ${esc(t.expr)}</span></span>
      <button class="btn" data-tpl="${esc(t.key)}">一鍵套用</button></div>`).join(""));
    $$("#spBody [data-tpl]").forEach(b=>b.onclick=async()=>{
      const r=await post("/api/v20/schedule-templates/apply",{key:b.dataset.tpl});toast(r.message);guard(renderStatusPanel())});
  };
}
function bindActivitySchedNew(){
  $("#schedNew").onclick=()=>{
    setHtml($("#schedBox"),`<div class="card">
      <div class="field"><label>名稱</label><input id="nsName"></div>
      <div class="field"><label>要做的事（prompt）</label><textarea id="nsPrompt" rows="2"></textarea></div>
      <div class="field"><label>類型</label><select id="nsKind">
        <option value="cron">cron（5 欄）</option><option value="interval">interval（30m / 2h）</option>
        <option value="once">once（2026-12-21 09:00）</option>
        <option value="hook">hook 事件（file:/proc:/net:，可加 window:/debounce: 前綴）</option></select></div>
      <div class="field"><label>簡易時間（選了自動填 cron）</label>
      <div class="row" style="flex-wrap:wrap">
        <select id="nsFreq" aria-label="頻率">
          <option value="">進階（手寫表達式）</option>
          <option value="daily">每天</option><option value="weekdays">平日</option>
          <option value="weekly">每週</option></select>
        <select id="nsWeekday" aria-label="星期" disabled>
          ${["週日","週一","週二","週三","週四","週五","週六"].map((l,i)=>`<option value="${i}" ${i===1?"selected":""}>${l}</option>`).join("")}
        </select>
        <input id="nsTime" type="time" value="08:30" aria-label="時間">
      </div></div>
      <div class="field"><label>表達式</label><input id="nsExpr" placeholder="30 8 * * *">
      <p class="muted small" id="nsHint" style="margin:4px 0 0"></p></div>
      <div class="field"><label>結果送到</label><select id="nsTarget">
        <option value="chat">回原對話</option><option value="feed">Feed</option><option value="inbox">收件匣</option></select></div>
      <p class="muted small">事件觸發會每 15 秒檢查一次，不是即時反應。</p>
      <button class="btn primary" id="nsCreate">建立排程</button></div>`);
    const NS_HINTS={
      cron:["30 8 * * *","cron 五欄（分 時 日 月 週）。例：30 8 * * * = 每天 8:30；0 9 * * 1 = 每週一 9:00；0 9 * * 1-5 = 平日 9:00。"],
      interval:["30m","每隔一段時間執行。例：30m = 每 30 分鐘；2h = 每 2 小時；1d = 每天。"],
      once:["2026-12-24 09:00","只執行一次。格式：YYYY-MM-DD HH:MM，例：2026-12-24 09:00。"],
      hook:["file:memory/notes.md:contains:完成","事件觸發。例：file:路徑:contains:關鍵字（檔案出現關鍵字）；proc:build.exe（程序結束）；net:127.0.0.1:8080（變可達）；可加 window:09:00-18:00;debounce:30; 前綴。"],
    };
    const nsSync=()=>{const h=NS_HINTS[$("#nsKind").value]||NS_HINTS.cron;
      $("#nsExpr").placeholder=h[0];$("#nsHint").textContent=h[1]};
    $("#nsKind").onchange=nsSync;nsSync();
    const nsSimple=()=>{
      const f=$("#nsFreq").value;
      $("#nsWeekday").disabled=f!=="weekly";
      if(!f)return;
      const expr=cronFromSimple(f,$("#nsTime").value,+$("#nsWeekday").value);
      if(expr){$("#nsKind").value="cron";nsSync();$("#nsExpr").value=expr}
    };
    ["nsFreq","nsWeekday","nsTime"].forEach(id=>$("#"+id).onchange=nsSimple);
    $("#nsCreate").onclick=async()=>{
      await post("/api/schedules",{name:$("#nsName").value||"未命名排程",prompt:$("#nsPrompt").value,
        kind:$("#nsKind").value,expr:$("#nsExpr").value,target:$("#nsTarget").value,
        chatId:state.chatId||"",mode:"auto"});
      toast("排程已建立");guard(renderStatusPanel())};
  };
}
async function renderActivity(body,upcomingOnly,seq){
  const [act,schedules,selfImprove,status]=await Promise.all([get("/api/activity"),get("/api/schedules"),
    get("/api/self-improve").catch(()=>null),get("/api/status").catch(()=>null)]);
  if(seq!==undefined&&seq!==state.spSeq)return;
  if(status){state.status=status;renderStatusLine()}
  const svc=status&&status.service;
  const schedRow=s=>`<div class="list-row" data-sched="${s.id}">
      <span class="grow"><strong>${esc(s.name)}</strong>
      ${s.blocked?'<span class="pill bad">已阻擋</span>':""}
      ${s.running?'<span class="pill warn">執行中</span>':""}
      ${s.interrupted?'<span class="pill warn">上次中斷</span>':""}<br>
      <span class="muted small">${s.kind==="hook"?"事件觸發時執行":"下次 "+fmtTime(s.nextRun)}${s.missed?` · <span class="pill warn">錯過 ${s.missed} 次</span>`:""}</span>
      ${s.blocked&&s.blockedReason?`<br><span class="small" style="color:var(--danger)">${esc(s.blockedReason)}</span>`:""}
      ${(s.runHistory&&s.runHistory.length)?`<br><span class="muted small">最近執行：${fmtTime(s.runHistory[0].ts)} ${esc(s.runHistory[0].status)}${s.runHistory[0].summary?" · "+esc(String(s.runHistory[0].summary).slice(0,90)):""}</span>`:""}
      </span>
      ${s.blocked?`<button class="btn primary" data-sact="unblock-run">解除並執行</button>
      <button class="btn" data-sact="unblock">解除</button>`:""}
      <button class="btn" data-sact="run">立即執行</button>
      <button class="btn" data-sact="menu" aria-label="排程選單">${icon("more",15)}</button></div>`;
  setHtml(body,activityHtml(act,svc,selfImprove,upcomingOnly,schedRow,schedules));
  const bindSched=()=>{
    $$("#spBody [data-sched]").forEach(row=>{
      const s=schedules.find(x=>x.id===row.dataset.sched);if(!s)return;
      row.querySelectorAll("[data-sact]").forEach(b=>b.onclick=e=>guard(schedAction(s,b.dataset.sact,e)));
    });
  };
  bindSched();
  bindActivityService(schedules,schedRow,bindSched);
  bindActivitySchedNew();
  $$("#spBody [data-trackcomplete]").forEach(b=>b.onclick=async()=>{
    await post(`/api/tracking/${b.dataset.trackcomplete}/complete`,{});
    toast("追蹤事項已完成");guard(renderStatusPanel())});
  $$("#spBody [data-stopsub]").forEach(b=>b.onclick=async()=>{
    const r=await post(`/api/subagents/${b.dataset.stopsub}/stop`,{});
    toast(r.message||"子任務已停止");guard(renderStatusPanel())});
  $$("#spBody [data-retrysub]").forEach(b=>b.onclick=async()=>{
    const sa=(act.subagents||[]).find(x=>x.id===b.dataset.retrysub);if(!sa)return;
    await post("/api/subagents",{task:sa.task,chatId:sa.chatId||state.chatId});
    toast("已重新派工，結果會回到對話與收件匣");guard(renderStatusPanel())});
  const sc=$("#stopChatBtn");if(sc)sc.onclick=()=>guard(stopStreaming());
  $$("#spBody [data-inboxread]").forEach(b=>b.onclick=async()=>{
    await patch("/api/inbox/"+b.dataset.inboxread,{read:true});guard(renderStatusPanel());guard(refreshBadges())});
  const ra=$("#inboxReadAll");if(ra)ra.onclick=async()=>{
    await post("/api/inbox/read-all",{});guard(renderStatusPanel());guard(refreshBadges())};
  guard(renderWorkflows());
}
async function renderWorkflows(){
  const box=$("#wfBox");if(!box)return;
  const d=await get("/api/v12/workflows").catch(()=>null);
  if(!d){setHtml(box,'<p class="muted small">workflow 載入失敗</p>');return}
  if(!adv("workflowEditor")){
    /* 編輯器收進進階：執行中/等核准的 run 照常可見可停，其餘不佔版面 */
    const active=(d.runs||[]).filter(r=>r.status==="running"||r.status==="waiting-approval");
    setHtml(box,(active.length?active.map(r=>`
    <div class="list-row"><span class="grow">${esc(r.name)}
      <span class="pill warn">${esc(r.status)}</span><br>
      <span class="muted small">${Object.entries(r.stepStates||{}).map(([k,v])=>`${esc(k)}:${esc(v.status)}`).join(" · ")}</span></span>
      <button class="btn danger" data-wfstop="${esc(r.id)}">Stop</button></div>`).join("")
      :'<p class="muted small">沒有執行中的工作流。編輯器在「設定＞一般＞進階功能」可開回。</p>'));
    $$("#wfBox [data-wfstop]").forEach(b=>b.onclick=async()=>{
      await post(`/api/v12/workflow-runs/${b.dataset.wfstop}/stop`,{});
      toast("已停止");guard(renderStatusPanel())});
    return;
  }
  setHtml(box,(d.defs.length?d.defs.map(w=>`
    <div class="list-row"><span class="grow"><strong>${esc(w.name)}</strong><br>
    <span class="muted small">${esc(w.description||"")} · ${w.steps.length} 步驟</span></span>
    <button class="btn primary" data-wfrun="${esc(w.id)}">執行</button></div>`).join("")
    :'<p class="muted small">尚無 workflow（在對話說「建立工作流…」或用 meowse_workflow_create 工具）</p>')
    +(d.runs.length?d.runs.slice(0,5).map(r=>`
    <div class="list-row"><span class="grow">${esc(r.name)}
      <span class="pill ${r.status==="done"?"ok":r.status==="failed"?"bad":"warn"}">${esc(r.status)}</span><br>
      <span class="muted small">${Object.entries(r.stepStates||{}).map(([k,v])=>`${esc(k)}:${esc(v.status)}`).join(" · ")}</span></span>
      ${r.status==="running"||r.status==="waiting-approval"?`<button class="btn danger" data-wfstop="${esc(r.id)}">Stop</button>`:""}
    </div>`).join(""):"")
    +`<div class="row" style="margin-top:8px"><button class="btn" id="wfNew">新增 workflow（JSON）</button></div>`);
  $$("#wfBox [data-wfrun]").forEach(b=>b.onclick=async()=>{
    const r=await post(`/api/v12/workflows/${b.dataset.wfrun}/run`,{chatId:state.chatId||""});
    toast(r.message);guard(renderStatusPanel())});
  $$("#wfBox [data-wfstop]").forEach(b=>b.onclick=async()=>{
    await post(`/api/v12/workflow-runs/${b.dataset.wfstop}/stop`,{});
    toast("已停止");guard(renderStatusPanel())});
  const nb=$("#wfNew");
  if(nb)nb.onclick=async()=>{
    const text=await promptDialog("新增 workflow","貼上 workflow JSON",
      JSON.stringify({name:"範例",steps:[{id:"s1",name:"查資料",kind:"prompt",prompt:"…"},{id:"s2",name:"核准",kind:"approval",dependsOn:["s1"]}]},null,2),
      {textarea:true,rows:10,mono:true,okLabel:"建立",hint:"步驟 kind 可用 prompt / approval；dependsOn 指定前置步驟。"});
    if(!text)return;
    let parsed;try{parsed=JSON.parse(text)}catch(e){return toast("格式有誤，檢查逗號與括號是否配對","error")}
    post("/api/v12/workflows",parsed).then(()=>{toast("workflow 已建立");guard(renderStatusPanel())})
      .catch(e=>toast(e.message,"error"));
  };
}
/* v0.20.1 排程簡易時間：每天/平日/每週＋時間 <-> cron（進階仍可手寫） */
function cronFromSimple(freq,time,weekday){
  const m=/^(\d{1,2}):(\d{2})$/.exec((time||"").trim());
  if(!m)return null;
  const hh=+m[1],mm=+m[2];
  if(hh>23||mm>59)return null;
  const dow=freq==="weekdays"?"1-5":freq==="weekly"?String(weekday??1):"*";
  return `${mm} ${hh} * * ${dow}`;
}
async function simpleScheduleEdit(s){
  const freq=await choiceDialog("簡易編輯排程時間",
    `「${s.name}」目前：${s.kind} ${s.expr}`,
    [{label:"每天",value:"daily"},{label:"平日（週一至五）",value:"weekdays"},
     {label:"每週",value:"weekly"},{label:"進階 cron",value:"cron"}]);
  if(!freq)return;
  if(freq==="cron"){
    const expr=await promptDialog("進階 cron","cron 五欄（分 時 日 月 週）",s.expr,
      {hint:"例：30 8 * * * = 每天 8:30；0 9 * * 1 = 每週一 9:00。"});
    if(!expr||!expr.trim())return;
    await patch("/api/schedules/"+s.id,{kind:"cron",expr:expr.trim()});
  }else{
    let weekday=1;
    if(freq==="weekly"){
      const wd=await choiceDialog("每週幾？","選擇星期",
        ["週日","週一","週二","週三","週四","週五","週六"].map((l,i)=>({label:l,value:i})));
      if(wd===null||wd===undefined)return;
      weekday=wd;
    }
    const time=await promptDialog("執行時間","時間（HH:MM，24 小時制）","08:30",{hint:"例：08:30、21:00。"});
    if(!time)return;
    const expr=cronFromSimple(freq,time,weekday);
    if(!expr)return toast("時間格式不正確（HH:MM）","error");
    await patch("/api/schedules/"+s.id,{kind:"cron",expr});
  }
  toast("排程時間已更新");guard(renderStatusPanel());
}
async function schedAction(s,act,e){
  if(act==="unblock"||act==="unblock-run"){
    const r=await post(`/api/schedules/${s.id}/unblock`,{runNow:act==="unblock-run"});
    toast(r.message||"已解除阻擋");guard(renderStatusPanel());return}
  if(act==="run"){await post(`/api/schedules/${s.id}/run`,{});toast("已在背景執行");return}
  const r=e.target.getBoundingClientRect();
  showMenu(r.left-150,r.bottom+4,[
    {label:"簡易編輯時間（每天/平日/每週）",icon:"clock",fn:()=>guard(simpleScheduleEdit(s))},
    {label:"在對話裡修改",icon:"chat",fn:()=>{
      switchView("chat");
      input.value=`修改排程「${s.name}」（id: ${s.id}，目前 ${s.kind} ${s.expr}）：請用 meowse_schedule_update 真的改成 `;
      autoGrow();input.focus();closeStatusPanel();}},
    {label:"執行歷史",icon:"clock",fn:async()=>{
      /* H5：列表只帶最近一筆，完整歷史點開才抓詳情 */
      let hist=s.runHistory||[];
      try{const d=await get("/api/schedules/"+encodeURIComponent(s.id));hist=d.runHistory||hist}catch(e){}
      modal(`<h2>${esc(s.name)} 執行歷史</h2>`+(hist.length
        ?hist.map(h=>`<div class="list-row"><span class="muted">${fmtTime(h.ts)}</span>
          <span class="grow">${esc(h.status)}<br><span class="small">${esc(h.summary||"")}</span></span></div>`).join("")
        :emptyState("尚無執行紀錄","這個排程還沒有跑過。")))}},
    {label:s.enabled?"暫停":"啟用",icon:"check",fn:async()=>{
      await patch("/api/schedules/"+s.id,{enabled:!s.enabled});guard(renderStatusPanel())}},
    {label:"Permissions",icon:"gear",fn:()=>openSettings("permissions")},
    "---",
    {label:"刪除排程",icon:"trash",danger:true,fn:async()=>{
      if(await confirmDialog("刪除排程？",s.name,"刪除")){
        await del("/api/schedules/"+s.id);guard(renderStatusPanel())}}},
  ]);
}
async function renderApprovals(body,seq){
  const d=await get("/api/approvals");
  if(seq!==undefined&&seq!==state.spSeq)return;
  const pending=d.pending||[];
  const history=d.history||[];
  const grants=d.alwaysAllow||[];
  const dec={allow:"允許",deny:"拒絕",timeout:"逾時拒絕",cleared:"清除紀錄",
    revoked:"撤銷授權",reset:"Reset",forget:"forget 遮罩"};
  setHtml(body,`<h4>待核准</h4>`+(pending.length
    ?pending.map(h=>helpHtml(h.chatId,h)).join("")
    :emptyState("目前沒有待核准事項","敏感動作會先跳核准卡，你核准後才執行。"))
    +`<h4>一律允許的授權（可撤銷）（${grants.length}）</h4>`
    +(grants.length?grants.map(g=>`<div class="list-row">
        <span class="grow"><strong>${esc(g.label||g.scope)}</strong><br>
        <span class="muted small">${esc(g.scope)} · ${fmtTime(g.createdAt)} · 來源 ${esc(g.source||"")}</span></span>
        <button class="btn danger" data-revokegrant="${esc(g.id)}">撤銷</button></div>`).join("")
      :'<p class="muted">尚無 一律允許的授權（可撤銷）（核准卡上可選，範圍明確）</p>')
    +`<h4>核准歷史（只增不刪，共 ${d.historyCount??history.length} 筆）</h4>`
    +(history.length?history.slice(0,50).map(a=>`<div class="list-row">
        <span class="pill ${a.decision==="allow"?"ok":a.decision==="deny"||a.decision==="timeout"?"bad":"warn"}">${esc(dec[a.decision]||a.decision)}</span>
        <span class="grow"><strong>${esc(a.title||"")}</strong><br>
        <span class="muted small">${fmtTime(a.ts)} · 來源 ${esc(a.source||"")}${a.scope?" · 範圍 "+esc(a.scope):""}</span>
        ${a.command?`<br><span class="small">${esc(String(a.command).slice(0,220))}</span>`:""}</span></div>`).join("")
      :'<p class="muted">尚無核准歷史</p>')
    +`<div class="row" style="margin-top:10px">
        <button class="btn danger" id="clearApprHistory">清除核准歷史（需確認，留紀錄）</button></div>`);
  bindHelpCards();
  $$("#spBody [data-revokegrant]").forEach(b=>b.onclick=async()=>{
    if(await confirmDialog("撤銷 Always allow？","之後同範圍動作會再跳核准卡。","撤銷")){
      await post("/api/approvals/always-allow/revoke",{id:b.dataset.revokegrant});
      toast("已撤銷授權");guard(renderStatusPanel())}});
  const clr=$("#clearApprHistory");
  if(clr)clr.onclick=async()=>{
    if(await confirmDialog("清除核准歷史？","清除後會留一筆清除紀錄，無法復原。","清除")){
      const r=await post("/api/approvals/history/clear",{confirm:"CLEAR"});
      toast(`已清除 ${r.cleared} 筆（留清除紀錄）`);guard(renderStatusPanel())}};
}
async function renderIdentity(body,seq){
  const files=await get("/api/memory/files");
  if(seq!==undefined&&seq!==state.spSeq)return;
  const core=["MEMORY.md","SOUL.md","IDENTITY.md"];
  setHtml(body,`
    <div style="text-align:center;padding:8px 0">
      <span class="avatar" style="width:64px;height:64px;margin:0 auto" data-avstate="idle" data-avatar-live="1">${avatarSpec().image?`<img src="${esc(avatarSpec().image)}" alt="">`:avatarSvg(avatarSpec())}</span>
      <div style="font-weight:650;font-size:17px;margin-top:6px" data-identity-name>${esc(state.identity.assistantName||"喵斯")}</div>
      <div class="muted small" data-identity-personality>${esc(state.identity.personality||"")}</div>
      <div class="row" style="justify-content:center;margin-top:8px">
        <button class="btn" id="idRename">改名字</button>
        <button class="btn" id="idAvatar">換頭像</button>
        <button class="btn" id="idShare">分享頭像</button>
      </div>
    </div>
    <h4>記憶檔案（點開編輯）</h4>
    ${files.map(f=>`<div class="list-row"><span class="grow">${esc(f.path)}
      ${core.includes(f.path)?' <span class="pill">核心</span>':""}<br>
      <span class="muted small">${fmtNum(f.size)} B</span></span>
      <button class="btn" data-memfile="${esc(f.path)}">編輯</button></div>`).join("")}
    <h4>搜尋記憶</h4>
    <div class="row"><input class="grow" id="memQ" type="search" placeholder="輸入關鍵字搜尋記憶">
    <button class="btn" id="memSearchBtn">搜尋</button></div>
    <div id="memResults"></div>
    <h4>記憶出處（可查可糾正）</h4>
    <div class="row"><input class="grow" id="claimQ" type="search" placeholder="關鍵字或出處編號（留空列最近）">
    <button class="btn" id="claimSearchBtn">查出處</button></div>
    <div id="claimResults"></div>
    <div id="memEditor"></div>`);
  $("#idRename").onclick=()=>guard((async()=>{
    const v=await promptDialog("改名字","助理的新名字（改完馬上生效，不用重新整理）",
      state.identity.assistantName||"喵斯");
    if(v===null||!v.trim())return;
    const r=await put("/api/identity",{assistantName:v.trim()});
    applyIdentity(r);toast(`好，從現在起叫我「${r.assistantName}」`);
    guard(renderStatusPanel());
  })());
  $("#idAvatar").onclick=()=>{switchView("chat");input.value="把你的頭像改成 ";input.focus();closeStatusPanel()};
  $("#idShare").onclick=async()=>{await writeClipboard(
    `${state.identity.assistantEmoji||"🐱"} ${state.identity.assistantName||"喵斯"}（Meowse 本地助理）`);toast("已複製頭像介紹")};
  $$("#spBody [data-memfile]").forEach(b=>b.onclick=()=>guard(openMemoryFile(b.dataset.memfile)));
  $("#claimSearchBtn").onclick=async()=>{
    const q=$("#claimQ").value.trim();
    const d=await get("/api/memory/claims?q="+encodeURIComponent(q));
    const claims=d.claims||[];
    setHtml($("#claimResults"),claims.length?claims.map(c=>
      `<div class="list-row"><span class="grow">
        <span class="pill ${c.status==="active"?"ok":"warn"}">${c.status==="active"?"生效中":"已被取代"}</span>
        ${esc(c.text)}<br>
        <span class="muted small">claim ${esc(c.id)} · ${esc(c.date||"")} · 來源 ${esc(c.source||"")}${c.sourceChatId?" · 對話 "+esc(c.sourceChatId):""} · ${esc(c.path||"")}
        ${c.supersedes?" · 更正自 "+esc(c.supersedes):""}${c.supersededBy?" · 被 "+esc(c.supersededBy)+" 取代":""}</span></span>
        ${c.status==="active"?`<button class="btn" data-claimcorrect="${esc(c.id)}">糾正</button>`:""}
      </div>`).join("")
      :'<p class="muted">查不到出處，舊記憶可能沒有記錄來源</p>');
    $$("#spBody [data-claimcorrect]").forEach(b=>b.onclick=async()=>{
      const text=await promptDialog("糾正記憶","更正後的事實","",{textarea:true,rows:3,note:"舊紀錄會保留出處鏈並標示已被取代。"});
      if(!text)return;
      await post("/api/memory/claims/correct",{claimId:b.dataset.claimcorrect,text});
      toast("已更正這則記憶");guard(renderStatusPanel())});
  };
  const runMemSearch=async()=>{
    const q=$("#memQ").value.trim();if(!q)return;
    const box=$("#memResults");setHtml(box,skeleton());
    const t0=performance.now();
    try{
      const resp=await get("/api/memory/search?q="+encodeURIComponent(q));
      const hits=Array.isArray(resp)?resp:(resp.results||[]);
      if(resp.indexing)toast("記憶索引建立中，結果可能不完整，稍後再搜一次");
      const ms=Math.max(1,Math.round(performance.now()-t0));
      const total=hits.length?(hits[0].totalMatches??hits.length):0;
      setHtml(box,hits.length?
        `<p class="muted small">找到 ${total} 處${hits[0].truncated?`，顯示前 ${hits.length} 處`:""} · ${ms} 毫秒 · 依相關程度排序</p>`
        +hits.map(h=>
        `<div class="list-row"><span class="grow"><span class="muted small">${esc(h.path)}:${h.line} · 命中詞 ${h.matchedTerms??"?"}/${h.totalTerms??"?"}</span><br>${esc(h.snippet)}</span></div>`).join("")
        :`<p class="muted">沒有命中（${ms} 毫秒）。換個關鍵字，或減少詞數再試；查不到就是記憶裡沒有，不會捏造。</p>`);
    }catch(e){setHtml(box,errorCard(e.message));bindRetry(box,runMemSearch)}
  };
  $("#memSearchBtn").onclick=()=>guard(runMemSearch());
  fxOn($("#memQ"),"keydown",e=>{if(e.key==="Enter")guard(runMemSearch())});
}
async function openMemoryFile(path){
  const d=await get("/api/memory/file?path="+encodeURIComponent(path));
  const box=$("#memEditor")||$("#spBody");
  setHtml(box,`<div class="card"><div class="lib-preview-head"><strong>${esc(path)}</strong><button class="icon-btn" data-libclose aria-label="關閉預覽">${icon("x",16)}</button></div>
    <textarea class="code" id="memText" style="margin-top:10px">${esc(d.content)}</textarea>
    <div class="row" style="margin-top:8px"><button class="btn primary" id="memSave">儲存</button></div></div>`);
  box.scrollIntoView({behavior:"smooth"});
  $("#memSave").onclick=async()=>{
    await put("/api/memory/file",{path,content:$("#memText").value});toast("已儲存 "+path)};
}
