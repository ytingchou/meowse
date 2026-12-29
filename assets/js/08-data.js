/* ============ v0.13 Databases（Library > 資料庫） ============
   v0.17.1：列表（一致卡片）→ 詳情頁與檔案詳情同版式
   （標題列/操作列/主區 schema+查詢/右側資訊欄/上一個下一個）。 */
async function renderDatabases(){
  const main=$("#libMain");
  setHtml(main,`<div class="lib-head"><h1>資料庫</h1></div><p class="muted">載入中…</p>`);
  let d;
  try{ d=await get("/api/databases"); }
  catch(e){ setHtml(main,`<div class="lib-head"><h1>資料庫</h1></div>
    <div class="card"><strong>SQLite 不可用</strong><p class="muted">${esc(e.message)}</p></div>`); return; }
  const sq=d.sqlite||{};
  state.libDbs=d.databases||[];
  state.libDbCount=state.libDbs.length;renderLibSide();
  if(!sq.available){
    setHtml(main,`<div class="lib-head"><h1>資料庫</h1></div>
      <div class="card"><strong>⚠️ SQLite 引擎不可用</strong>
      <p class="muted">${esc(sq.hint||"找不到系統 SQLite")}</p>
      <p class="muted small">嘗試過：${esc((sq.candidates||[]).join("、"))}。資料庫功能不會降級成假資料庫。</p></div>`);
    return;
  }
  // 對話卡指定開啟某個資料庫 → 直接進詳情
  if(state.libDbPending){
    const name=state.libDbPending;state.libDbPending="";
    if(state.libDbs.some(x=>x.name===name)){
      state.libDetail={type:"db",name};state.dbName=name;
      await renderLibDetail();return;
    }
  }
  const list=state.libDbs;
  setHtml(main,`
    <div class="lib-head"><h1>資料庫</h1>
      <span class="lib-count">${list.length} 項</span>
      <span class="pill ok" style="margin-left:auto">SQLite ${esc(sq.version||"")}</span></div>
    <p class="muted">本地 SQLite 資料庫，檔案在 <code>workspace/databases/*.db</code>（可見、可備份）。點選資料庫查看表格與查詢。</p>
    <div class="card"><div class="row">
      <input id="dbNewName" placeholder="新資料庫名稱（英數/-/_）" style="max-width:240px" aria-label="新資料庫名稱">
      <button class="btn primary" id="dbCreateBtn">建立資料庫</button>
      <span class="muted small">建表在詳情頁 SQL 框用 CREATE TABLE（Execute），或在對話請喵斯用 meowse_db_create 一併建表。</span>
    </div></div>
    ${list.length?`<div class="lib-grid">${list.map(db=>`
      <div class="lib-card" data-dbcard-open="${esc(db.name)}" title="${esc(db.path||db.name)}">
        <div class="thumb">${icon("db",30)}<span class="type-badge">資料庫</span></div>
        <div class="lib-body"><div class="name">${esc(db.name)}</div>
        <div class="meta">${db.tables} 張表 · ${fmtBytes(db.size)}</div>
        <div class="path">${esc(db.path||("workspace/databases/"+db.name+".db"))}</div></div>
      </div>`).join("")}</div>`
      :`<div class="empty"><strong>尚無資料庫</strong>建立第一個，或在對話說「幫我建一個記帳資料庫」。</div>`}`);
  if(state.libListScroll)main.scrollTop=state.libListScroll;
  $("#dbCreateBtn").onclick=()=>guard((async()=>{
    const name=$("#dbNewName").value.trim(); if(!name)return toast("請輸入名稱","error");
    const r=await post("/api/databases",{name});
    toast("已建立資料庫 "+r.name);
    state.libDetail={type:"db",name:r.name};state.dbName=r.name;
    await renderLibrary();
  })());
  $$("#libMain [data-dbcard-open]").forEach(c=>c.onclick=()=>{
    state.libListScroll=$("#libMain").scrollTop;
    state.libDetail={type:"db",name:c.dataset.dbcardOpen};state.dbName=c.dataset.dbcardOpen;
    guard(renderLibrary())});
}
async function renderDbDetailPage(name){
  const seq=++state.libDetailSeq;
  // 確保 sibling 清單最新（上一個/下一個、大小）
  if(!state.libDbs.some(x=>x.name===name)){
    try{const d=await get("/api/databases");state.libDbs=d.databases||[]}catch(_){}
  }
  const meta=state.libDbs.find(x=>x.name===name)||{name,tables:0,size:0,path:"workspace/databases/"+name+".db"};
  const idx=state.libDbs.findIndex(x=>x.name===name);
  setHtml($("#libMain"),
    libDetailHeadHtml(name,"資料庫",Math.max(idx,0),state.libDbs.length)+
    `<div class="lib-detail-actions">
      <button class="btn" id="dbActDiscuss">${icon("chat",15)}在對話中討論</button>
      <button class="btn" id="dbActRefresh">${icon("clock",15)}重新整理</button>
    </div>
    <div class="lib-detail-body">
      <div style="min-width:0;display:flex;flex-direction:column;gap:14px">
        <div class="lib-preview"><div class="lib-preview-pad" id="dbTablesBox">${skeleton()}</div></div>
        <div class="lib-preview"><div class="lib-preview-pad">
          <strong>SQL 查詢</strong>
          <p class="muted small" style="margin:4px 0 0">查詢框預設唯讀；寫入走 Execute，DROP／無 WHERE 的 DELETE 會強警告二次確認。</p>
          <textarea id="dbSql" class="code" style="width:100%;min-height:84px;margin-top:10px" aria-label="SQL"
            placeholder="SELECT * FROM 表格 LIMIT 50">${esc(state.dbSql||"")}</textarea>
          <div class="row" style="margin-top:8px">
            <button class="btn primary" id="dbQueryBtn">查詢（唯讀）</button>
            <button class="btn" id="dbExecBtn">Execute（寫入）</button>
            <button class="btn" id="dbExportBtn">${icon("download",15)}查詢結果匯出 CSV</button>
          </div>
          <div id="dbResult" style="margin-top:12px"></div>
        </div></div>
      </div>
      <aside class="lib-info">
        ${libInfoCardHtml([
          ["類型","SQLite 資料庫"],
          ["大小",esc(fmtBytes(meta.size))],
          ["資料表",esc(String(meta.tables))+" 張"],
          ["路徑",libPathHtml(meta.path||("workspace/databases/"+name+".db")),libCopyBtn(meta.path||("workspace/databases/"+name+".db"))],
        ])}
        <div class="lib-info-card"><h3>說明</h3>
          <div class="muted">參數綁定請在對話用 meowse_db_query／meowse_db_execute 的 params；這裡的 SQL 框直接寫 SQL。
          資料庫檔案可直接複製備份。</div></div>
      </aside>
    </div>`);
  wireLibDetailHead();wireLibCopy();
  $("#dbActDiscuss").onclick=()=>guard(newChat("討論資料庫",`我們來討論這個資料庫：${name}（workspace/databases/${name}.db）`));
  $("#dbActRefresh").onclick=()=>guard(renderLibrary());
  const downloadCsv=payload=>dbDownloadCsv(name,payload);
  const runQuery=async(sql)=>{
    state.dbSql=sql;
    const r=await post("/api/databases/query",{name,sql,params:[],limit:200});
    setHtml($("#dbResult"),dbResultHtml(r));
  };
  $("#dbQueryBtn").onclick=()=>guard(runQuery($("#dbSql").value));
  $("#dbExecBtn").onclick=()=>guard((async()=>{
    const sql=$("#dbSql").value; state.dbSql=sql;
    let r=await apiRaw("/api/databases/execute",{method:"POST",
      body:JSON.stringify({name,sql,params:[]})});
    let d=await r.json().catch(()=>({}));
    if(r.status===409&&d.danger){
      if(!await confirmDialog("⚠️ 危險操作",d.warning+" 確定要執行嗎？","確定執行"))return;
      r=await apiRaw("/api/databases/execute",{method:"POST",
        body:JSON.stringify({name,sql,params:[],confirmDanger:true})});
      d=await r.json().catch(()=>({}));
    }
    if(!r.ok)throw new Error(d.error||("HTTP "+r.status));
    setHtml($("#dbResult"),dbResultHtml(d));
    toast("執行完成");
    const keep=getHtml($("#dbResult"));
    await renderLibrary();
    const box=$("#dbResult");if(box)setHtml(box,keep);
  })());
  $("#dbExportBtn").onclick=()=>guard(downloadCsv({name,sql:$("#dbSql").value,params:[]}));
  await loadDbSchema(name,seq,downloadCsv,runQuery);
}
/*P5*/
function dbResultHtml(r){
  if(!r.rows||!r.rows.length)
    return `<p class="muted">完成：${r.changes!=null?"影響 "+r.changes+" 列":"0 列"}${r.lastInsertRowid?" · lastInsertRowid "+r.lastInsertRowid:""}</p>`;
  const cell=v=>v===null||v===undefined?'<span class="muted">NULL</span>'
    :(typeof v==="object"&&v.$blob!==undefined)?esc("blob "+v.bytes+"B")
    :esc(String(v));
  return `<div class="table-scroll" style="overflow:auto"><table class="md-table">
    <tr>${r.columns.map(c=>`<th>${esc(c)}</th>`).join("")}</tr>
    ${r.rows.map(row=>`<tr>${r.columns.map(c=>`<td>${cell(row[c])}</td>`).join("")}</tr>`).join("")}
    </table></div><p class="muted small">${r.rowCount} 列${r.truncated?"（已截斷）":""}</p>`;
}
/*P5*/
async function dbDownloadCsv(name,payload){
  const r=await apiRaw("/api/databases/export",{method:"POST",
    body:JSON.stringify(payload)});
  if(!r.ok){const d=await r.json().catch(()=>({}));throw new Error(d.error||("HTTP "+r.status))}
  const blob=await r.blob(); const a=mkEl("a");
  a.href=URL.createObjectURL(blob);
  a.download=(payload.table?name+"-"+payload.table:name+"-query")+".csv";
  a.click(); later(()=>URL.revokeObjectURL(a.href),4000);
}
/*P5*/
async function loadDbSchema(name,seq,downloadCsv,runQuery){
  // 表格/schema（主區）
  try{
    const schema=await get("/api/databases/schema?name="+encodeURIComponent(name));
    if(seq!==state.libDetailSeq)return;
    const tables=schema.tables||[];
    const box=$("#dbTablesBox");if(!box)return;
    setHtml(box,`<strong>資料表</strong>`+(tables.length?tables.map(t=>`
      <div style="margin-top:14px">
        <div class="row"><strong class="grow">${esc(t.name)}</strong>
          <span class="pill">${fmtNum(t.rowCount)} 筆</span>
          <button class="btn" data-dbcsv="${esc(t.name)}">${icon("download",14)}匯出 CSV</button>
          <button class="btn" data-dbbrowse="${esc(t.name)}">瀏覽</button></div>
        <div class="muted small" style="margin-top:4px">${t.columns.map(c=>esc(c.name)+" "+esc(c.type||"")+(c.primaryKey?" PK":"")+(c.notNull?" NOT NULL":"")).join(" · ")}</div>
      </div>`).join("")
      :'<p class="muted">尚無表格。用下方 SQL 框 CREATE TABLE（Execute），或請喵斯建表。</p>'));
    $$("#dbTablesBox [data-dbcsv]").forEach(b=>b.onclick=()=>guard(downloadCsv({name,table:b.dataset.dbcsv})));
    $$("#dbTablesBox [data-dbbrowse]").forEach(b=>b.onclick=()=>{
      const sql=`SELECT * FROM "${b.dataset.dbbrowse}" LIMIT 100`;
      $("#dbSql").value=sql; guard(runQuery(sql));
    });
  }catch(e){
    const box=$("#dbTablesBox");
    if(box)setHtml(box,`<strong>讀取 schema 失敗</strong><p class="muted">${esc(e.message)}</p>`);
  }
}
/* ============ Browser space ============ */
async function loadBrowser(){
  const box=$("#browserInner");setHtml(box,"<h1>瀏覽器</h1>"+skeleton());
  try{
    const b=await get("/api/browser");
    state.browser=b;renderBrowser(b);
  }catch(e){setHtml(box,"<h1>瀏覽器</h1>"+errorCard(e.message));bindRetry(box,loadBrowser)}
}
function renderBrowser(b){
  setHtml($("#browserInner"),`
    <h1>瀏覽器</h1>
    <p class="muted">本機 Chrome/Edge（CDP 直連、獨立 profile）。登入與付款由你在可見視窗接管，喵斯不存密碼、不代解 CAPTCHA。</p>
    <div class="card">
      <div class="row"><strong class="grow">狀態：${esc({running:"運行中",stopped:"未啟動",idle:"未啟動",error:"錯誤"}[b.state]||b.state)}</strong>
        <span class="pill ${b.running?"ok":b.state==="error"?"bad":""}">${b.running?"執行中":"未啟動"}</span>
        ${b.browser?`<span class="muted small">${esc(b.browser.kind||"")} ${esc(b.browser.version||"")}</span>`:""}</div>
      ${b.lastError?`<p style="color:var(--danger)">${esc(b.lastError)}</p><p class="muted">${esc(b.lastHint||"")}</p>`:""}
      ${!b.browserFound?'<p style="color:var(--warn)">找不到 Chrome/Edge，請在設定＞瀏覽器填執行檔路徑。</p>':""}
      <div class="row" style="margin-top:12px">
        <button class="btn primary" id="brStart">啟動（可見視窗）</button>
        <button class="btn" id="brStartHeadless">啟動（不顯示視窗）</button>
        <button class="btn" id="brStop" ${b.running?"":"disabled"}>停止</button>
        <button class="btn" onclick="openSettings('browser')">瀏覽器設定與權限</button>
      </div>
      <div class="row" style="margin-top:14px;flex-wrap:wrap">
        <input class="grow" id="brUrl" type="url" inputmode="url" autocomplete="off"
          placeholder="輸入網址（例：example.com）" aria-label="網址" style="flex:1 1 220px;min-width:0">
        <button class="btn" id="brGo">開啟網址</button>
        <button class="btn" id="brShot">截圖</button>
        <button class="btn" id="brExtract">擷取文字</button>
      </div>
      <div id="brOut" style="margin-top:12px"></div>
    </div>
    <div class="card"><strong>分頁</strong>
      ${(b.tabs&&b.tabs.length)?b.tabs.map(t=>`<div class="list-row"><span class="grow">${esc(t.title||t.url||"")}<br>
        <span class="muted small">${esc(t.url||"")}</span></span></div>`).join(""):'<p class="muted">尚無分頁</p>'}
    </div>
    <div class="card"><strong>最近動作</strong>
      ${(b.activity&&b.activity.length)?b.activity.slice(0,12).map(a=>
        `<div class="list-row"><span class="muted">${fmtTime(a.ts)}</span><span class="grow">${esc(a.action||a.text||JSON.stringify(a).slice(0,120))}</span></div>`).join("")
        :'<p class="muted">尚無紀錄</p>'}
    </div>`);
  $("#brStart").onclick=async()=>{await post("/api/browser/start",{headless:false});guard(loadBrowser())};
  $("#brStartHeadless").onclick=async()=>{await post("/api/browser/start",{headless:true});guard(loadBrowser())};
  $("#brStop").onclick=async()=>{await post("/api/browser/stop",{});guard(loadBrowser())};
  const act=async(action,params)=>{
    const r=await post("/api/browser/action",{action,params,manual:true,chatId:state.chatId||""});
    return r;
  };
  const brGo=()=>guard((async()=>{
    let url=$("#brUrl").value.trim();if(!url)return toast("先填網址","error");
    if(!/^https?:\/\//i.test(url))url="https://"+url;
    await act("navigate",{url});toast("已開啟");guard(loadBrowser())})());
  $("#brGo").onclick=brGo;
  fxOn($("#brUrl"),"keydown",e=>{if(e.key==="Enter"){e.preventDefault();brGo()}});
  $("#brShot").onclick=()=>guard((async()=>{
    const r=await act("screenshot",{});
    setHtml($("#brOut"),r.path?`<p class="muted">截圖已存 Library：${esc(r.path)}</p>`:`<pre>${esc(JSON.stringify(r).slice(0,600))}</pre>`)})());
  $("#brExtract").onclick=()=>guard((async()=>{
    const r=await act("extract",{});
    setHtml($("#brOut"),`<div class="body">${md(String(r.text||r.content||JSON.stringify(r)).slice(0,6000))}</div>`)})());
}
/* ============ status panel (avatar) ============ */
$("#avatarBtn").onclick=()=>{if(inboxUnreadCount())openInbox();
  else openStatusPanel(state.statusTab||state.spTab||"activity")};
/* v0.19.2 收件匣直達：開活動分頁，收件匣區塊置頂渲染 */
function openInbox(){
  state.spTab="activity";
  $("#statusPanel").classList.add("open");
  guard(renderStatusPanel());
}
function openStatusPanel(tab){
  state.spTab=tab||"activity";
  $("#statusPanel").classList.add("open");
  guard(renderStatusPanel());
}
function closeStatusPanel(){$("#statusPanel").classList.remove("open")}
async function renderStatusPanel(){
  const seq=++state.spSeq;
  const panel=$("#statusPanel");
  const pend=(state.status&&state.status.pendingApprovals)||0;
  const unread=(state.status&&state.status.unreadInbox)||0;
  const tabs=[["activity","活動"+(unread?`（${unread}）`:"")],["approvals","待核准"+(pend?`（${pend}）`:"")],["upcoming","即將到來"],["identity","身分"]];
  setHtml(panel,`
    <div class="sp-head">${avatarHtml("sm")}
      <strong class="grow" data-identity-name>${esc(state.identity.assistantName||"喵斯")}</strong>
      <button class="icon-btn" id="spClose" aria-label="關閉面板">${icon("x",18)}</button></div>
    <div class="sp-tabs">${tabs.map(([v,l])=>
      `<button data-sptab="${v}" class="${state.spTab===v?"active":""}">${l}</button>`).join("")}</div>
    <div class="sp-body" id="spBody">${skeleton()}</div>`);
  $("#spClose").onclick=closeStatusPanel;
  $$("#statusPanel [data-sptab]").forEach(b=>b.onclick=()=>{state.spTab=b.dataset.sptab;guard(renderStatusPanel())});
  const body=$("#spBody");
  try{
    if(state.spTab==="activity"||state.spTab==="upcoming")await renderActivity(body,state.spTab==="upcoming",seq);
    else if(state.spTab==="approvals")await renderApprovals(body,seq);
    else await renderIdentity(body,seq);
  }catch(e){
    if(seq!==state.spSeq)return;
    setHtml(body,errorCard(e.message));bindRetry(body,renderStatusPanel);
  }
}
