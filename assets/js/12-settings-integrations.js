const permSelect=(id,val,opts)=>`<select id="${id}">${(opts||["allow","ask","deny"]).map(o=>
  `<option value="${o}" ${val===o?"selected":""}>${{allow:"允許",ask:"先問我",deny:"拒絕",off:"關閉"}[o]||o}</option>`).join("")}</select>`;
async function setBrowser(body,seq){
  const b=await get("/api/browser");
  if(seq!==undefined&&seq!==state.setSeq)return;
  setHtml(body,`
    <h3>瀏覽器</h3>
    <p class="muted">喵斯用這台電腦的 Chrome／Edge 開網頁，不需另外連接。權限決定喵斯操作網站前要不要先問你。</p>
    <div class="card"><div class="row"><strong class="grow">狀態：${esc({running:"運行中",stopped:"未啟動",idle:"未啟動",error:"錯誤"}[b.state]||b.state)}</strong>
      <button class="btn" id="setBrStart">${b.running?"重新啟動":"啟動"}</button>
      <button class="btn" id="setBrStop" ${b.running?"":"disabled"}>停止</button>
      <button class="btn" id="setBrOpen">開啟瀏覽器頁</button></div>
      <p class="muted small">設定檔目錄（Profile）：${esc(b.profileDir||"")}（獨立，不碰日常瀏覽設定檔）</p></div>
    <h4>權限</h4>
    <div class="set-row"><span class="grow"><label>造訪網站</label><br>
      <span class="muted small">新網站預設先問我（跳核准卡）；下方逐站覆寫</span></span>
      ${permSelect("permVisit",(b.permissions||{}).visit||"ask")}</div>
    <div class="set-row"><span class="grow"><label>下載檔案</label><br>
      <span class="muted small">下載進 Library 並告知；「先問我」可預判時事前跳卡、不可預判時事後跳卡放行（拒絕移除檔案），背景不可預判下載會移除並通知</span></span>${permSelect("permDownload",(b.permissions||{}).download||"ask")}</div>
    <div class="set-row"><span class="grow"><label>上傳檔案</label><br>
      <span class="muted small">預設先問我、逐次跳卡；允許才不跳卡、拒絕直接擋</span></span>${permSelect("permUpload",(b.permissions||{}).upload||"ask")}</div>
    <div class="set-row"><span class="grow"><label>填入憑證</label><br>
      <span class="muted small">密碼/驗證碼/信用卡一律停下由你接管，喵斯不存密碼、不自動填（無「允許」選項）</span></span>
      ${permSelect("permCred",(b.permissions||{}).credentialFill||"deny",["ask","deny"])}</div>
    <div class="set-row"><span class="grow"><label>執行頁面程式（進階）</label><br>
      <span class="muted small">擋 Cookie／網站儲存空間存取</span></span>
      ${permSelect("permEval",b.evaluate||"ask",["ask","allow","off"])}</div>
    <h4>已授權網站</h4>
    <div id="siteList">${Object.keys(b.sites||{}).length?Object.entries(b.sites).map(([host,p])=>`
      <div class="list-row"><span class="grow">${esc(host)}</span>
      <select data-siteperm="${esc(host)}">${["allow","ask","deny"].map(o=>
        `<option value="${o}" ${p===o?"selected":""}>${{allow:"允許",ask:"先問我",deny:"拒絕"}[o]}</option>`).join("")}</select>
      <button class="btn" data-siterevoke="${esc(host)}">撤銷</button></div>`).join("")
      :'<p class="muted">尚無逐站授權</p>'}</div>
    <h4>進階</h4>
    <div class="field"><label>Chrome/Edge 執行檔路徑（留空自動偵測）</label>
      <input id="brPath" value="${esc(b.browserPath||"")}"></div>
    <div class="field"><label>連接既有瀏覽器（CDP，host:port，僅本機 localhost）</label>
      <input id="brAttach" value="${esc(b.attach||"")}"></div>
    <div class="set-row"><span class="grow"><label>預設不顯示視窗</label></span>
      <label class="switch"><input type="checkbox" id="brHeadless" ${b.configHeadless?"checked":""}><i></i></label></div>
    <p class="muted small">欄位變更即時儲存。</p>
    <div class="row"><button class="btn" id="brResetPerm">重設權限為預設</button></div>`);
  $("#setBrStart").onclick=async()=>{await post("/api/browser/start",{headless:false});guard(renderSetPane())};
  $("#setBrStop").onclick=async()=>{await post("/api/browser/stop",{});guard(renderSetPane())};
  $("#setBrOpen").onclick=()=>{closeSettings();switchView("browser")};
  const savePerm=async()=>{
    const r=await put("/api/browser/config",{
      visit:$("#permVisit").value,download:$("#permDownload").value,
      upload:$("#permUpload").value,credentialFill:$("#permCred").value});
    const PL={allow:"允許",ask:"先問我",deny:"拒絕",off:"關閉"};
    toast("瀏覽器權限已儲存（造訪："+(PL[r.permissions.visit]||r.permissions.visit)+"／下載："+(PL[r.permissions.download]||r.permissions.download)+
      "／上傳："+(PL[r.permissions.upload]||r.permissions.upload)+"／憑證："+(PL[r.permissions.credentialFill]||r.permissions.credentialFill)+"）")};
  ["permVisit","permDownload","permUpload","permCred"].forEach(id=>
    $("#"+id).onchange=()=>guard(savePerm()));
  $("#permEval").onchange=async e=>{
    await put("/api/browser/config",{evaluate:e.target.value});toast("已儲存")};
  $$("#setBody [data-siteperm]").forEach(sel=>sel.onchange=async()=>{
    await put("/api/browser/permissions",{host:sel.dataset.siteperm,permission:sel.value});toast("已更新")});
  $$("#setBody [data-siterevoke]").forEach(btn=>btn.onclick=async()=>{
    await put("/api/browser/permissions",{host:btn.dataset.siterevoke,permission:null});guard(renderSetPane())});
  const saveBrCfg=()=>guard((async()=>{
    await put("/api/browser/config",{browserPath:$("#brPath").value,attach:$("#brAttach").value,
      headless:$("#brHeadless").checked});toast("已儲存")})());
  ["brPath","brAttach","brHeadless"].forEach(id=>$("#"+id).onchange=saveBrCfg);
  $("#brResetPerm").onclick=async()=>{
    for(const host of Object.keys(b.sites||{}))
      await put("/api/browser/permissions",{host,permission:null});
    await put("/api/browser/config",{evaluate:"ask"});toast("已重設");guard(renderSetPane())};
}
let mcpState={servers:[],tab:"connected",query:""};
async function setConnectors(body,seq){
  const [mcp,skills]=await Promise.all([get("/api/mcp"),get("/api/skills")]);
  if(seq!==undefined&&seq!==state.setSeq)return;
  mcpState.servers=mcp.servers||[];
  setHtml(body,`
    <h3>連接器</h3>
    <p class="muted">本地版只連公司內／本機 MCP 伺服器（stdio 本機程序＋streamable HTTP 串流式 HTTP）。外部雲端 OAuth 目錄不做——那是雲端專屬。</p>
    <div class="row"><input class="grow" id="mcpSearch" type="search" placeholder="搜尋連接器…">
      <div class="seg"><button data-mcptab="available" class="${mcpState.tab==="available"?"active":""}">可用</button>
      <button data-mcptab="connected" class="${mcpState.tab==="connected"?"active":""}">已連接</button></div></div>
    <div id="mcpList" style="margin-top:12px"></div>
    <div id="mcpEditor"></div>
    <h4>${t("skills")}</h4>
    <p class="muted small">${t("skillsNote")} 改完 SKILL.md 可熱重載：進行中對話下一回合即生效，不用重啟、不用開新對話。</p>
    <div class="row" style="margin-bottom:8px"><button class="btn primary" id="skillReloadBtn">重新載入技能</button><span class="muted small" id="skillReloadResult"></span></div>
    <div id="skillList">${skills.length?skills.map(sk=>`<div class="list-row" data-skill="${esc(sk.name)}">
      <span class="grow"><strong>${esc(sk.name)}</strong>
      <span class="pill">${esc(sk.source)}</span>
      ${sk.version?`<span class="pill">v${esc(sk.version)}</span>`:""}
      <span class="pill ${sk.enabled?"ok":""}">${sk.enabled?t("enabled"):t("disabled")}</span>
      ${sk.error?`<span class="pill bad">錯誤</span>`:""}<br>
      <span class="muted small">${esc(sk.error||sk.description||"")}</span></span>
      <label class="switch"><input type="checkbox" data-skilltoggle="${esc(sk.name)}" ${sk.enabled?"checked":""}
        aria-label="${esc(sk.name)} ${t("enabled")}"><i></i></label>
      <button class="btn" data-skillpreview="${esc(sk.name)}">${t("preview")}</button>
      <button class="btn" data-skillexport="${esc(sk.name)}">${t("exportSkill")}</button>
      </div>`).join("")
      :'<p class="muted">尚無技能</p>'}</div>
    <div class="card">
      <strong>${t("importSkill")}</strong>
      <div class="field"><label for="skillImportName">名稱（留空用 SKILL.md frontmatter name）</label>
        <input id="skillImportName" placeholder="my-skill"></div>
      <div class="field"><label for="skillImportContent">SKILL.md 內容</label>
        <textarea id="skillImportContent" rows="6" placeholder="---\nname: my-skill\ndescription: …\n---\n# My Skill"></textarea></div>
      <div class="row">
        <label class="small"><input type="checkbox" id="skillImportOverwrite"> 覆寫同名技能</label>
        <button class="btn primary" id="skillImportBtn">${t("importSkill")}</button>
      </div>
      <p class="muted small">匯入只寫 Meowse 技能目錄；含疑似密鑰字面量的內容會被拒絕（請改 $VAR 引用）。Pi 目錄的技能只預覽／啟停，不修改。</p>
    </div>`);
  drawMcpList();
  fxOn($("#mcpSearch"),"input",e=>{mcpState.query=e.target.value;drawMcpList()});
  bindSkillList();
  $$("#setBody [data-mcptab]").forEach(b=>b.onclick=()=>{mcpState.tab=b.dataset.mcptab;guard(renderSetPane())});
}
/*P5*/
function drawMcpList(){
  const q=mcpState.query.toLowerCase();
  const templates=[
    {name:"內網 GitLab",desc:"stdio 包裝或內網 HTTP 端點（endpoint，改成公司實際位址）"},
    {name:"Jira Data Center",desc:"內網 Jira MCP 伺服器"},
    {name:"檔案系統",desc:"本機檔案 MCP 伺服器（唯讀建議）"},
    {name:"資料庫唯讀",desc:"唯讀查詢 MCP 伺服器"}];
  if(mcpState.tab==="available"){
    setHtml($("#mcpList"),templates.filter(t=>!q||t.name.toLowerCase().includes(q)).map(t=>`
      <div class="list-row"><span class="grow"><strong>${esc(t.name)}</strong><br>
      <span class="muted small">${esc(t.desc)}</span></span>
      <button class="btn" data-mcpTpl="${esc(t.name)}">連接</button></div>`).join("")+
      `<div class="row" style="margin-top:10px"><button class="btn" id="mcpAddCustom">＋ 自訂 MCP 伺服器</button></div>`);
    $$("#mcpList [data-mcpTpl]").forEach(b=>b.onclick=()=>mcpEdit(null,b.dataset.mcpTpl));
    $("#mcpAddCustom").onclick=()=>mcpEdit(null,"");
  }else{
    const list=mcpState.servers.filter(s=>!q||s.name.toLowerCase().includes(q));
    setHtml($("#mcpList"),list.length?list.map(s=>`
      <div class="card" data-mcp="${esc(s.name)}">
        <div class="row"><strong class="grow">${esc(s.name)}</strong>
          <span class="pill ${s.status==="ok"?"ok":s.enabled?"warn":""}">${esc({ok:"正常",unknown:"未知",error:"錯誤",disabled:"已停用"}[s.status]||s.status||"未知")}</span>
          <span class="muted small">${esc({stdio:"本機程序（stdio）",http:"HTTP"}[s.transport]||s.transport)} · ${s.toolCount||0} 個工具</span></div>
        <p class="muted small">${esc(s.statusDetail||"")}${s.url?" · "+esc(s.url):""}${s.command?" · "+esc(s.command):""}</p>
        <div class="row">
          <label class="small"><input type="checkbox" data-mcpenabled ${s.enabled?"checked":""}> 啟用</label>
          <label class="small"><input type="checkbox" data-mcpbg ${s.allowBackground?"checked":""}> 背景排程可用</label>
          <button class="btn" data-mcpact="test">測試連線</button>
          ${s.transport==="http"?`<button class="btn" data-mcpact="oauth">OAuth 登入</button>`:""}
          ${s.oauth?'<span class="pill ok">OAuth</span>':""}${s.clientCert?'<span class="pill ok">mTLS</span>':""}
          <button class="btn" data-mcpact="tools">工具</button>
          <button class="btn" data-mcpact="edit">查看／編輯</button>
          <span class="grow"></span>
          <button class="btn danger" data-mcpact="delete">斷開連接</button>
        </div>
        <div data-mcptools></div>
      </div>`).join(""):emptyState("尚無已連接的連接器","到「可用」分頁新增公司內 MCP 伺服器。"));
    $$("#mcpList [data-mcp]").forEach(card=>{
      const s=mcpState.servers.find(x=>x.name===card.dataset.mcp);
      card.querySelector("[data-mcpenabled]").onchange=async e=>{
        s.enabled=e.target.checked;await saveMcp();guard(renderSetPane())};
      card.querySelector("[data-mcpbg]").onchange=async e=>{
        s.allowBackground=e.target.checked;await saveMcp();toast("已儲存")};
      card.querySelectorAll("[data-mcpact]").forEach(b=>b.onclick=()=>guard(mcpAction(s,b.dataset.mcpact,card)));
    });
  }
}
/*P5*/
function bindSkillList(){
  $$("#setBody [data-skilltoggle]").forEach(el=>el.onchange=async()=>{
    try{
      const r=await post("/api/skills/toggle",{name:el.dataset.skilltoggle,enabled:el.checked});
      toast(r.message||t("saved"));guard(renderSetPane());
    }catch(e){toast(e.message||String(e),"error");guard(renderSetPane())}});
  $$("#setBody [data-skillpreview]").forEach(b=>b.onclick=async()=>{
    const r=await get("/api/skills/preview?name="+encodeURIComponent(b.dataset.skillpreview));
    modal(`<h2>${esc(r.skill.name)} ${r.skill.version?"v"+esc(r.skill.version):""}</h2>
      <p class="muted small">${esc(r.skill.source)} · ${esc(r.skill.path)}${r.truncated?" · 預覽截斷":""}</p>
      <pre style="white-space:pre-wrap;font-size:13px;max-height:50dvh;overflow:auto;background:var(--muted-bg);padding:12px;border-radius:12px">${esc(r.content)}</pre>
      <button class="btn" onclick="closeModal()">關閉</button>`)});
  $$("#setBody [data-skillexport]").forEach(b=>b.onclick=async()=>{
    const r=await get("/api/skills/export?name="+encodeURIComponent(b.dataset.skillexport));
    const blob=new Blob([r.content],{type:"text/markdown"});
    const a=mkEl("a");a.href=URL.createObjectURL(blob);
    a.download=r.fileName;a.click();URL.revokeObjectURL(a.href);
    toast("已匯出 "+r.fileName)});
  const skillReloadBtn=$("#skillReloadBtn");
  if(skillReloadBtn)skillReloadBtn.onclick=async()=>{
    try{
      const r=await post("/api/skills/reload",{});
      toast(r.message,r.ok?"info":"error");
      const el=$("#skillReloadResult");
      if(el)el.textContent=r.ok?`已載入 ${r.count} 個技能（啟用 ${r.enabled}），下一回合生效`
        :r.errors.map(e=>`「${e.name}」${e.error}`).join("；");
      if(r.ok)guard(renderSetPane());
    }catch(e){toast(e.message||String(e),"error")}};
  const skillImportBtn=$("#skillImportBtn");
  if(skillImportBtn)skillImportBtn.onclick=async()=>{
    try{
      const r=await post("/api/skills/import",{
        name:$("#skillImportName").value.trim(),
        content:$("#skillImportContent").value,
        overwrite:$("#skillImportOverwrite").checked});
      toast(r.message||t("saved"));guard(renderSetPane());
    }catch(e){toast(e.message||String(e),"error")}};
}
async function saveMcp(){
  const r=await put("/api/mcp",{servers:mcpState.servers});
  mcpState.servers=r.servers||mcpState.servers;
}
async function mcpAction(s,act,card){
  if(act==="test"){toast("測試連線中…");const r=await post("/api/mcp/test",{name:s.name});
    toast(r.ok?"連線成功":"連線失敗："+(r.detail||r.error||""),r.ok?"":"error");guard(renderSetPane())}
  else if(act==="delete"){
    if(await confirmDialog("斷開連接？",`移除 MCP 伺服器「${s.name}」設定。`,"斷開")){
      await del("/api/mcp/servers/"+encodeURIComponent(s.name));guard(renderSetPane())}}
  else if(act==="edit")mcpEdit(s,"");
  else if(act==="oauth"){
    /* 先在點擊當下開空白分頁：await 後才 openExternal 會被彈出封鎖擋下，
       使用者只看到 toast、授權頁沒開（後端 pending 還留著） */
    const win=openExternal("about:blank","_blank");
    try{
      const r=await post(`/api/v12/mcp/${encodeURIComponent(s.name)}/oauth/start`,{});
      toast(r.message);
      if(r.authorizationUrl){if(win)setWinHref(win,r.authorizationUrl);
        else toast("授權頁被瀏覽器封鎖，請允許彈出視窗後再按一次 OAuth","error")}
      else if(win)win.close();
    }catch(e){if(win)win.close();throw e}
  }
  else if(act==="tools"){
    const box=card.querySelector("[data-mcptools]");setHtml(box,skeleton());
    const r=await post("/api/mcp/tools",{server:s.name});
    const tools=(r.servers&&r.servers[0]&&r.servers[0].tools)||s.tools||[];
    setHtml(box,tools.length?tools.map(t=>`
      <div class="list-row"><span class="grow"><strong>${esc(t.name)}</strong>
        <span class="pill">${t.readOnly?"唯讀":"可寫"}</span><br>
        <span class="muted small">${esc(t.description||"")}</span></span>
        <select data-toolperm="${esc(t.name)}">${["allow","ask","deny"].map(o=>
          `<option value="${o}" ${t.permission===o?"selected":""}>${{allow:"允許",ask:"先問我",deny:"拒絕"}[o]}</option>`).join("")}</select>
        <button class="btn" data-toolcall="${esc(t.name)}">試呼叫</button></div>`).join("")
      :'<p class="muted">尚無工具（先測試連線）</p>');
    box.querySelectorAll("[data-toolperm]").forEach(sel=>sel.onchange=async()=>{
      s.toolPermissions=s.toolPermissions||{};s.toolPermissions[sel.dataset.toolperm]=sel.value;
      await saveMcp();toast("權限已儲存")});
    box.querySelectorAll("[data-toolcall]").forEach(b=>b.onclick=async()=>{
      const args=await promptDialog("試呼叫工具","參數（JSON）","{}",{textarea:true,rows:5,mono:true,okLabel:"呼叫"});if(args===null)return;
      let parsed;try{parsed=JSON.parse(args)}catch(e){return toast("格式有誤，檢查逗號與括號是否配對","error")}
      const r2=await post("/api/mcp/call",{server:s.name,tool:b.dataset.toolcall,arguments:parsed,chatId:state.chatId||""});
      modal(`<h2>呼叫結果</h2><pre style="white-space:pre-wrap;font-size:13px">${esc(JSON.stringify(r2,null,2).slice(0,5000))}</pre>
        <button class="btn" onclick="closeModal()">關閉</button>`)});
  }
}
function mcpEdit(existing,tplName){
  const s=existing||{name:tplName||"",enabled:false,allowBackground:false,command:"",args:[],env:{},url:"",headers:{},timeoutSecs:30};
  const kv=o=>Object.entries(o||{}).map(([k,v])=>`${k}=${v}`).join("\n");
  setHtml($("#mcpEditor"),`<div class="card">
    <strong>${existing?"編輯":"新增"} MCP 伺服器</strong>
    <div class="field"><label>名稱</label><input id="meName" value="${esc(s.name)}"></div>
    <div class="field"><label>連接方式（Transport）</label><select id="meTransport">
      <option value="stdio" ${!s.url?"selected":""}>stdio（本機程序）</option>
      <option value="http" ${s.url?"selected":""}>streamable HTTP（內網）</option></select></div>
    <div class="field"><label>啟動指令（Command，stdio）</label><input id="meCommand" value="${esc(s.command||"")}" placeholder="npx / uvx / 執行檔路徑"></div>
    <div class="field"><label>參數（Args，空白分隔）</label><input id="meArgs" value="${esc((s.args||[]).join(" "))}"></div>
    <div class="field"><label>環境變數（Env，每行 KEY=$VAR，密鑰用 $VAR 引用不寫明文）</label>
      <textarea id="meEnv" rows="2">${esc(kv(s.env))}</textarea></div>
    <div class="field"><label>URL（streamable HTTP，http:// 或 https:// 內網）</label>
      <input id="meUrl" value="${esc(s.url||"")}" placeholder="https://intranet.example/mcp"></div>
    <div class="field"><label>自訂 CA 憑證檔（caFile，https 自簽／公司 CA，PEM 路徑；留空用系統 CA）</label>
      <input id="meCaFile" value="${esc(s.caFile||"")}" placeholder="company-ca.pem"></div>
    <div class="row"><label class="small"><input type="checkbox" id="meTlsInsecure" ${s.tlsInsecureSkipVerify?"checked":""}> 警告：跳過 TLS 憑證驗證（不安全，僅除錯；自簽請改填 caFile）</label></div>
    <p class="muted small">未支援 mTLS（雙向 TLS，用戶端憑證）與 CRL/OCSP 吊銷檢查${(s.tlsUnsupported&&s.tlsUnsupported.length)?`；此伺服器設定含未支援欄位（${esc(s.tlsUnsupported.join("、"))}），連線會明確報錯`:""}。伺服器若要求用戶端憑證，請改用 stdio 包裝。</p>
    <div class="field"><label>標頭（Headers，每行 KEY=$VAR）</label>
      <textarea id="meHeaders" rows="2">${esc(kv(s.headers))}</textarea></div>
    <div class="row"><label class="small"><input type="checkbox" id="meEnabled" ${s.enabled?"checked":""}> 啟用</label>
    <label class="small"><input type="checkbox" id="meBg" ${s.allowBackground?"checked":""}> 背景排程可用</label></div>
    <div class="row" style="margin-top:12px"><button class="btn primary" id="meSave">儲存</button>
    <button class="btn" id="meCancel">取消</button></div></div>`);
  $("#mcpEditor").scrollIntoView({behavior:"smooth"});
  $("#meCancel").onclick=()=>setHtml($("#mcpEditor"),"");
  $("#meSave").onclick=async()=>{
    const parseKv=t=>{const o={};for(const line of t.split("\n")){const i=line.indexOf("=");
      if(i>0)o[line.slice(0,i).trim()]=line.slice(i+1).trim()}return o};
    const name=$("#meName").value.trim();if(!name)return toast("先填名稱","error");
    const item={name,enabled:$("#meEnabled").checked,allowBackground:$("#meBg").checked,
      command:$("#meTransport").value==="stdio"?$("#meCommand").value.trim():"",
      args:$("#meArgs").value.trim()?$("#meArgs").value.trim().split(/\s+/):[],
      env:parseKv($("#meEnv").value),
      url:$("#meTransport").value==="http"?$("#meUrl").value.trim():"",
      headers:parseKv($("#meHeaders").value),caFile:$("#meCaFile").value.trim(),tlsInsecureSkipVerify:$("#meTlsInsecure").checked,timeoutSecs:s.timeoutSecs||30,
      toolPermissions:s.toolPermissions||{}};
    const idx=mcpState.servers.findIndex(x=>x.name===(existing?existing.name:name));
    if(idx>=0)mcpState.servers[idx]=item;else mcpState.servers.push(item);
    await saveMcp();toast("已儲存 MCP 伺服器");mcpState.tab="connected";guard(renderSetPane());
  };
}
async function setPermissions(body,seq){
  const [perm,cfg]=await Promise.all([
    get("/api/permissions").catch(()=>({})),get("/api/config").catch(()=>({}))]);
  if(seq!==undefined&&seq!==state.setSeq)return;
  setHtml(body,`
    <h3>權限</h3>
    <p class="muted">這台電腦上的操作預設直接執行：這台電腦上的工具、檔案與指令預設直接執行，不跳核准卡
    （公司開發機連不到外網，本地操作不需要層層核准）。
    權限控管只針對「助理連線」：要分享給別人的助理的資訊，預設先問你。</p>
    <div class="card">
      <div class="set-row"><span class="grow"><label for="localApproval">本地危險指令核准</label><br>
        <span class="muted small">預設關。開啟後，刪除類指令、寫入敏感檔案等才會跳核准卡（需重裝工具包並重開對話生效，指令見設定＞說明與支援的一鍵檢查）</span></span>
        <label class="switch"><input type="checkbox" id="localApproval" ${cfg.localApproval?"checked":""} aria-label="本地危險指令核准"><i></i></label></div>
      <div class="set-row"><span class="grow"><label>瀏覽器密碼頁接管</label><br>
        <span class="muted small">永遠保留：遇到密碼/驗證碼/結帳頁，助理停下交給你自己填——這是操作安全，不是權限控管</span></span></div>
      <div class="row" style="margin-top:10px"><span class="grow"><strong>助理連線分享規則</strong><br>
        <span class="muted small">預設「先問我」：對方助理的請求不自動授權，可封鎖/解除連線</span></span>
        <button class="btn" onclick="openSettings('network')">管理連線</button></div>
    </div>
    <p class="muted small">核准歷史共 ${perm.approvalHistoryCount||0} 筆（狀態面板「待核准」分頁可查）。</p>`);
  $("#localApproval").onchange=async e=>{
    await put("/api/config",{localApproval:e.target.checked});
    toast(e.target.checked?"本地核准已開啟（重開對話生效）":"本地核准已關閉，本地操作直接執行")};
}
function netHtml(net,conns,ruleLabel,examples,firstPeer,peerName){
  return `
    <h3>助理連線</h3>
    <p class="muted">${esc(net.note||"")}</p>
    <div class="card net-guide" id="netGuide">
      <h4>連線是什麼？</h4>
      <p style="margin:0">把你的助理和同事的助理連起來，之後協調事情不用你自己傳話：在對話裡交代一句，你的助理就會去問對方的助理。分享任何東西出去之前，預設會先跳確認卡問你，你按了才會送。</p>
      <div class="net-steps">
        <div class="net-step"><span class="n">1</span><div class="grow">
          <strong>先確認兩台電腦連得到彼此</strong>
          <p class="muted small">同一個公司區網或 VPN 就可以，不用經過雲端。兩邊的 Meowse 都要開著。</p></div></div>
        <div class="net-step"><span class="n">2</span><div class="grow">
          <strong>一方產生邀請碼</strong>
          <p class="muted small">在下面填好你的名字和這台電腦的區網位址，按「建立邀請碼」，把邀請碼用你平常聯絡的方式傳給對方（24 小時內有效，只能用一次）。</p>
          <div class="row" style="margin-top:6px"><button class="btn" data-netgoto="netInviteCard">去產生邀請碼</button></div></div></div>
        <div class="net-step"><span class="n">3</span><div class="grow">
          <strong>對方貼上邀請碼接受</strong>
          <p class="muted small">對方在自己的「設定＞連線」貼上邀請碼、按「接受並連線」，兩邊就連好了。收到對方給的邀請碼時，你也是貼在下面接受。</p>
          <div class="row" style="margin-top:6px"><button class="btn" data-netgoto="netAcceptCard">去貼上邀請碼</button></div></div></div>
      </div>
    </div>
    <div class="card" id="netInviteCard">
      <div class="row">${avatarHtml("sm","idle")}<span class="grow"><strong data-identity-name>${esc(net.assistantName||"喵斯")}</strong>
      <span class="muted small">你的助理</span></span></div>
      <div class="field"><label>你的名字（對方看到的）</label>
        <input id="netOwner" value="${esc(net.ownerName||"")}" placeholder="例如：Yuting"></div>
      <div class="field"><label>這台電腦的區網位址（對方連你用的）</label>
        <input id="netEndpoint" value="${esc(net.endpoint||"")}" placeholder="http://192.168.1.10:7789">
        <span class="muted small">填這台電腦在區網的位址和埠，不要填 127.0.0.1（那只有你自己連得到）。Meowse 預設已開放區網連入；若你曾在「設定＞一般」改成只限本機，要改回區網可達並重新啟動。</span></div>
      <div class="row"><button class="btn" id="netSaveId">儲存身分</button>
      <button class="btn primary" id="netInvite">建立邀請碼</button></div>
      <div id="netInviteOut" style="margin-top:8px"></div>
    </div>
    <div class="card" id="netAcceptCard">
      <strong>接受邀請</strong>
      <p class="muted small" style="margin:4px 0 0">對方給你邀請碼時貼在這裡；接受前先確認上面你的名字和區網位址填對了，對方之後就是用那個位址找你。</p>
      <div class="field"><label>貼上對方給的邀請碼</label>
        <textarea id="netAcceptText" rows="3" placeholder="meowse-invite:…"></textarea></div>
      <button class="btn primary" id="netAccept">接受並連線</button>
    </div>
    ${netConnsHtml(net,conns,ruleLabel,examples,firstPeer,peerName)}`;
}
/*P5*/
function netConnsHtml(net,conns,ruleLabel,examples,firstPeer,peerName){
  return `    <h4>已連線（${conns.length}）</h4>
    ${conns.length?conns.map(c=>`
    <div class="card" data-conn="${esc(c.id)}">
      <div class="row"><strong class="grow">${esc(c.assistantName||"助理")}（${esc(c.ownerName||"對方")} 的助理）</strong>
      ${c.blocked?'<span class="pill bad">已封鎖</span>':'<span class="pill ok">已連線</span>'}</div>
      <div class="muted small">${esc(c.endpoint||"")}${c.lastSeenAt?" · 最後往來 "+fmtTime(c.lastSeenAt):""}</div>
      <div class="set-row"><span class="grow"><label>分享規則</label></span>
        <select data-netrule="${esc(c.id)}">${Object.entries(ruleLabel).map(([v,l])=>
          `<option value="${v}" ${c.rule===v?"selected":""}>${l}</option>`).join("")}</select></div>
      <div class="row" style="margin-top:6px">
        <input class="grow" data-netmsg="${esc(c.id)}" placeholder="直接傳訊息給對方助理…">
        <button class="btn" data-netsendbtn="${esc(c.id)}">傳送</button></div>
      <div class="row" style="margin-top:8px">
        <button class="btn" data-netblock="${esc(c.id)}">${c.blocked?"解除封鎖":"封鎖"}</button>
        <button class="btn danger" data-netdisconnect="${esc(c.id)}">解除連線</button></div>
    </div>`).join(""):emptyState("還沒有連線","照上面三步驟：產生邀請碼給對方，或貼上對方給的邀請碼。連上後這裡會出現對方助理。")}
    <div class="card net-guide" id="netHowTo">
      <h4>連上之後，怎麼互動？</h4>
      <p style="margin:0 0 6px"><strong>方法一：在對話裡交代（最常用）</strong><br>
      <span class="muted small">直接跟你的助理說要問什麼。送出前會先跳確認卡，給你看要分享的內容，你按「確認傳送」才會送；按取消就不送。</span></p>
      ${examples.map((ex,i)=>`<button class="chip net-ex" data-netexample="${i}">「${esc(ex)}」</button>`).join("")}
      <p class="muted small" style="margin:2px 0 10px">點一句會帶到對話輸入框，不會自動送出，你改好再按送出。${firstPeer?"":"（還沒連線時先用「某某」示意，連上後會換成對方的名字。）"}</p>
      <p style="margin:0 0 6px"><strong>方法二：在這裡直接傳訊</strong><br>
      <span class="muted small">上面每位已連線助理都有輸入框，寫好按「傳送」。分享規則是「先問我」時，會再跳一次確認。</span></p>
      <p style="margin:0"><strong>分享檔案與範本</strong><br>
      <span class="muted small">Space、連接器等分享包在「設定＞分享與範本」傳給對方助理；對方不會直接安裝，會先預覽、確認後才匯入。</span></p>
      <div class="row" style="margin-top:8px"><button class="btn" onclick="openSettings('share')">去分享與範本</button></div>
    </div>
    <div class="card net-guide" id="netIncoming">
      <h4>對方傳來時，會長什麼樣？</h4>
      <p class="muted small" style="margin:0">訊息會進到一個專屬對話（標題像「喵斯（${esc(peerName)} 的助理）」），收件匣也會有一則通知，不會混進你平常的對話。示意：</p>
      <div class="net-mock" aria-label="對方訊息示意">
        <div class="muted small" style="margin-bottom:6px">收件匣通知：${esc(peerName)} 的助理傳來提問</div>
        <div class="bubble">【${esc(peerName)} 的助理・提問】明天下午三點開會可以嗎？我們這邊可以配合。</div>
      </div>
      <p class="muted small" style="margin:0">要回覆就在對話裡交代你的助理，或在上面直接傳訊給對方助理。對方傳來的待辦在「先問我」規則下不會自動建立，要你決定；分享包也只會進待匯入區等你預覽。</p>
    </div>
    <div class="card net-guide" id="netTrouble">
      <h4>連不上？照這張清單檢查</h4>
      <ul class="net-check">
        <li><strong>同一個網路嗎？</strong>兩台電腦要在同一個區網或 VPN；在家連公司電腦要先連 VPN。</li>
        <li><strong>對方開機中嗎？</strong>對方電腦要開著、Meowse 要執行中；對方關機或休眠時訊息送不到，也不會排隊補送，開機後再傳一次就好。</li>
        <li><strong>區網連入開著嗎？</strong>「設定＞一般」的綁定位址要是 0.0.0.0（區網可達，預設值）；若改過，改回後要重新啟動 Meowse。</li>
        <li><strong>防火牆有擋嗎？</strong>Windows 第一次啟動若跳防火牆詢問，要允許 Meowse 在私人/公司網路通訊；被擋的話到防火牆設定把 Meowse 放行。</li>
        <li><strong>位址填對嗎？</strong>邀請碼裡的位址要是對方連得到的區網位址（例如 http://192.168.1.10:7789），不能是 127.0.0.1。電腦換了網路、位址變了，重新產生邀請碼再連一次最穩。</li>
        <li><strong>邀請碼還有效嗎？</strong>邀請碼 24 小時內有效、只能用一次；過期或用過就重新產生一組。</li>
        <li><strong>重新連線卡住？</strong>同一位對方重新互加前，先在這裡「解除連線」刪掉舊的，雙方都刪乾淨再重新邀請。</li>
      </ul>
      <div class="row"><button class="btn" onclick="openSettings('general')">去檢查區網設定</button></div>
    </div>`;
}
async function setNetwork(body,seq){
  const net=await get("/api/network");
  if(seq!==undefined&&seq!==state.setSeq)return;
  const ruleLabel={ask:"先問我（預設）",coordination:"只協調事項可直接傳",work:"工作進度可分享"};
  const conns=net.connections||[];
  const firstPeer=conns.find(c=>!c.blocked)||conns[0];
  const peerName=firstPeer?(firstPeer.ownerName||"對方"):"某某";
  const examples=[
    `問一下${peerName}的助理：明天下午三點開會可以嗎？`,
    `請${peerName}的助理確認上次會議的結論，整理給我`,
    `跟${peerName}的助理協調：週報改到週五交，可以嗎？`];
  setHtml(body,netHtml(net,conns,ruleLabel,examples,firstPeer,peerName));
  $$("#setBody [data-netgoto]").forEach(b=>b.onclick=()=>{
    const el=byId(b.dataset.netgoto);
    if(el){el.scrollIntoView({behavior:"smooth",block:"start"});
      const f=el.querySelector("input,textarea");if(f)later(()=>f.focus(),350)}});
  $$("#setBody [data-netexample]").forEach(b=>b.onclick=()=>guard((async()=>{
    const text=examples[+b.dataset.netexample];if(!text)return;
    closeSettings();switchView("chat");await ensureChat();
    input.value=input.value.trim()?input.value.replace(/\s+$/,"")+"\n"+text:text;
    autoGrow();scheduleDraftSave();renderChipBar();input.focus();
    toast("已帶入對話輸入框，檢查後再按送出（不會自動送）")})()));
  $("#netSaveId").onclick=()=>guard((async()=>{
    await post("/api/network/identity",{ownerName:$("#netOwner").value,endpoint:$("#netEndpoint").value});
    toast("已儲存")})());
  $("#netInvite").onclick=()=>guard((async()=>{
    await post("/api/network/identity",{ownerName:$("#netOwner").value,endpoint:$("#netEndpoint").value});
    const r=await post("/api/network/invite",{endpoint:$("#netEndpoint").value});
    setHtml($("#netInviteOut"),`<div class="field"><label>邀請碼（24 小時內有效，只能用一次；傳給對方貼上接受）</label>
      <textarea rows="3" readonly onclick="this.select()">${esc(r.invite)}</textarea></div>`)})());
  $("#netAccept").onclick=()=>guard((async()=>{
    await post("/api/network/identity",{ownerName:$("#netOwner").value,endpoint:$("#netEndpoint").value});
    const r=await post("/api/network/accept",{invite:$("#netAcceptText").value,endpoint:$("#netEndpoint").value});
    toast("已連線");guard(renderSetPane())})());
  $$("#setBody [data-netrule]").forEach(sel=>sel.onchange=()=>guard((async()=>{
    await post("/api/network/rule",{connectionId:sel.dataset.netrule,rule:sel.value});
    toast("分享規則已更新")})()));
  $$("#setBody [data-netsendbtn]").forEach(b=>b.onclick=()=>guard((async()=>{
    const input=$(`[data-netmsg="${b.dataset.netsendbtn}"]`);
    const text=input.value.trim();if(!text)return toast("先輸入訊息","error");
    /* v0.22.4 冪等鍵：同一則重按/重試沿用同一個 id，對方不會收到兩次 */
    if(input.dataset.pendingText!==text||!input.dataset.pendingId){
      input.dataset.pendingText=text;
      input.dataset.pendingId="netmsg-"+Date.now().toString(36)+Math.random().toString(36).slice(2,10)}
    const clientMsgId=input.dataset.pendingId;
    const done=()=>{input.value="";delete input.dataset.pendingText;delete input.dataset.pendingId;
      toast("已送到對方助理")};
    try{await post("/api/network/send",{connectionId:b.dataset.netsendbtn,kind:"message",text,clientMsgId});done()}
    catch(e){
      if(String(e.message).includes("先問我")){
        if(await confirmDialog("確認分享？","分享規則為先問我。確認把這段文字傳給對方助理？\n\n"+text,"確認傳送")){
          await post("/api/network/send",{connectionId:b.dataset.netsendbtn,kind:"message",text,clientMsgId,approved:true});
          done()}
      }else throw e}})()));
  $$("#setBody [data-netblock]").forEach(b=>b.onclick=()=>guard((async()=>{
    const c=net.connections.find(x=>x.id===b.dataset.netblock);
    await post("/api/network/block",{connectionId:b.dataset.netblock,blocked:!c.blocked});
    guard(renderSetPane())})()));
  $$("#setBody [data-netdisconnect]").forEach(b=>b.onclick=()=>guard((async()=>{
    if(await confirmDialog("解除連線？","之後雙方助理不能再互傳訊息，需重新邀請。","解除")){
      await post("/api/network/disconnect",{connectionId:b.dataset.netdisconnect});
      guard(renderSetPane())}})()));
}
