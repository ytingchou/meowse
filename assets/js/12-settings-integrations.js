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
/* v0.24.12 連線 UX 重做：自動偵測位址（http 同一個 port）、一鍵邀請、
   白話診斷、常駐狀態、自動處理等級、雙助理自主協作、Azure PR 委派 */
const NET_RULES={
  ask:{label:"每次都問我（預設）",
    desc:"會自動做：收到訊息進專屬對話＋收件匣通知。不會自動做：送出、分享、回覆、建立待辦——每件都先跳確認卡給你。"},
  coordination:{label:"協調類自動回覆、分享先問",
    desc:"會自動做：協調/提問/待辦自動回覆、待辦自動建立追蹤、收到 PR review 請求自動開始 review。不會自動做：分享包、請求類、approve——先問你。"},
  auto:{label:"規則內全自動",
    desc:"會自動做：已授權主題與分享種類內自動回覆/放行、雙助理自主協作談完並執行。不會自動做：敏感事項（密碼/財務/個資/承諾/刪除）、超出授權範圍、approve——一律先問你。"},
};
function netRuleOf(c){return c.rule==="work"?"auto":(NET_RULES[c.rule]?c.rule:"ask")}
function netPresencePill(c){
  if(c.blocked)return '<span class="pill bad">已封鎖</span>';
  const p=c.presence||{};
  if(p.state==="online")return '<span class="pill ok">已連線</span>';
  if(p.state==="offline")return '<span class="pill bad">對方離線（自動重試中）</span>';
  return '<span class="pill">連線中…</span>';
}
function netDiagHtml(d){
  if(!d)return "";
  return `<div class="card" style="border-color:var(--danger)">
    <strong>${esc(d.title||"連不上")}</strong>
    <p class="muted small" style="margin:4px 0 0">下一步：${esc(d.nextStep||"")}</p></div>`;
}
function netHtml(net,conns,examples,firstPeer,peerName,azure){
  const mine=net.myAddress||{};
  const sum=net.summary||{};
  return `
    <h3>助理連線</h3>
    <p class="muted">${esc(net.note||"")}</p>
    <div class="card" id="netMyCard">
      <div class="row"><strong class="grow">我的位址（給對方連我用的）</strong>
      <span class="pill ${sum.online?"ok":""}">${esc(sum.label||"尚未連線")}</span></div>
      ${mine.recommended?`<p style="margin:6px 0"><code style="font-size:15px">${esc(mine.recommended)}</code>
        <button class="btn" data-netcopy="${esc(mine.recommended)}">複製位址</button></p>
        <p class="muted small" style="margin:0">自動偵測的區網 IP＋主 port ${mine.port}，http 同一個 port：不用 https、不用另外開 port、不用開區網裝置存取。${(mine.candidates||[]).length>1?"其他候選："+mine.candidates.slice(1).map(esc).join("、")+"（對方連不到推薦位址時換一個試）":""}</p>`
      :`<p class="small" style="color:var(--danger)">${esc(mine.warning||"偵測不到區網位址")}</p>`}
      <div class="row" style="margin-top:8px">
        <button class="btn" id="netSelftest">一鍵自我檢測</button>
        <span class="muted small">檢查綁定、位址偵測與本機健康，結果可複製給對方對照</span></div>
      <div id="netSelftestOut" style="margin-top:8px"></div>
      <div class="field" style="margin-top:8px"><label>測對方位址通不通（貼對方給的位址）</label>
        <div class="row"><input class="grow" id="netDiagInput" placeholder="192.168.1.10 或 http://192.168.1.10:7788">
        <button class="btn" id="netDiagBtn">診斷</button></div></div>
      <div id="netDiag"></div>
    </div>
    <div class="card net-guide" id="netGuide">
      <h4>連上同事的助理，只要兩步</h4>
      <div class="net-steps">
        <div class="net-step"><span class="n">1</span><div class="grow">
          <strong>一方按「一鍵產生邀請」</strong>
          <p class="muted small">位址自動偵測好，不用自己填 IP。複製整段邀請文字，用你平常聯絡的方式傳給對方（24 小時內有效、只能用一次）。</p>
          <div class="row" style="margin-top:6px"><button class="btn" data-netgoto="netInviteCard">去產生邀請</button></div></div></div>
        <div class="net-step"><span class="n">2</span><div class="grow">
          <strong>對方整段貼上、按「接受並連線」</strong>
          <p class="muted small">不用摘邀請碼、不用填自己位址。兩台要在同一個區網或 VPN，Meowse 都開著。</p>
          <div class="row" style="margin-top:6px"><button class="btn" data-netgoto="netAcceptCard">去貼上邀請</button></div></div></div>
      </div>
      <p class="muted small" style="margin:0">連上後不是什麼都要你確認：每條連線可設定自動處理等級（協調類自動回覆、規則內全自動），只有敏感事項與重要決策才跳選項給你。雙助理還能自主協作（協調行程、互查進度、請同事 review PR），談完回報結果。</p>
    </div>
    <div class="card" id="netInviteCard">
      <div class="row">${avatarHtml("sm","idle")}<span class="grow"><strong data-identity-name>${esc(net.assistantName||"喵斯")}</strong>
      <span class="muted small">你的助理</span></span></div>
      <div class="field"><label>你的名字（對方看到的）</label>
        <input id="netOwner" value="${esc(net.ownerName||"")}" placeholder="例如：Yuting"></div>
      <details><summary class="muted small">進階：手動指定我的位址（通常不用）</summary>
        <div class="field"><input id="netEndpoint" value="" placeholder="留空自動偵測；或填 192.168.1.10">
        <span class="muted small">填錯舊的區網裝置 port 或 https 會自動修正回主 port http 並告知。</span></div></details>
      <div class="row"><button class="btn primary" id="netInvite">一鍵產生邀請</button></div>
      <div id="netInviteOut" style="margin-top:8px"></div>
    </div>
    <div class="card" id="netAcceptCard">
      <strong>接受邀請</strong>
      <p class="muted small" style="margin:4px 0 0">把對方給的整段邀請文字貼上就好，你的位址會自動偵測。</p>
      <div class="field"><label>貼上邀請文字</label>
        <textarea id="netAcceptText" rows="3" placeholder="把整段邀請文字貼在這裡"></textarea></div>
      <button class="btn primary" id="netAccept">接受並連線</button>
      <div id="netAcceptOut" style="margin-top:8px"></div>
    </div>
    ${netConnsHtml(net,conns,examples,firstPeer,peerName)}
    ${netAzureHtml(conns,azure)}`;
}
function netCollabHtml(c){
  const sessions=(c.collabSessions||[]).slice().reverse();
  return `<details style="margin-top:8px"><summary><strong>雙助理自主協作</strong>
    <span class="muted small">授權範圍內自己談完並執行，重要決策才跳選項給你</span></summary>
    <div class="field"><label>主題</label><input data-collab-topic="${esc(c.id)}" placeholder="例如：週報會議時間"></div>
    <div class="field"><label>目標</label><input data-collab-goal="${esc(c.id)}" placeholder="例如：約一個雙方都可以的時間"></div>
    <div class="field"><label>選項（逗號分隔，可留空做進度同步）</label>
      <input data-collab-options="${esc(c.id)}" placeholder="週五 15:00, 週五 16:00"></div>
    <button class="btn" data-collab-start="${esc(c.id)}">交給助理自己談</button>
    ${sessions.map(s=>`<div class="card" style="margin-top:8px">
      <div class="row"><strong class="grow">${esc(s.topic||"")}</strong>
      <span class="pill ${s.state==="done"?"ok":s.state==="waiting-owner"?"bad":""}">${esc({running:"協作中","waiting-owner":"等你決策","waiting-peer-owner":"等對方主人決策",done:"已完成",stopped:"已停止"}[s.state]||s.state||"")}</span></div>
      <div class="muted small">第 ${s.round||0}/${s.maxRounds||6} 輪 · 成本 ${s.costUsed||0}/${s.costLimit||50} 單位</div>
      ${s.decision?`<p style="margin:4px 0">${esc(s.decision)}</p>`:""}
      ${s.pendingChoice?`<p style="margin:4px 0"><strong>${esc(s.pendingChoice.question||"")}</strong><br>
        <span class="muted small">${esc(s.pendingChoice.recommendation||"")}</span></p>
        <div class="row">${(s.pendingChoice.options||[]).map(o=>
          `<button class="btn primary" data-collab-choose="${esc(c.id)}|${esc(s.id)}|${esc(o)}">${esc(o)}</button>`).join("")}</div>`:""}
      ${["running","waiting-owner","waiting-peer-owner"].includes(s.state)?
        `<button class="btn danger" data-collab-stop="${esc(c.id)}|${esc(s.id)}">喊停 / 我接手</button>`:""}
      <details><summary class="muted small">協作紀錄（談了什麼、為什麼）</summary>
        ${(s.log||[]).map(l=>`<div class="muted small">${fmtTime(l.ts)} ${esc(l.from)}：${esc(l.text)}</div>`).join("")}
      </details></div>`).join("")}
  </details>`;
}
function netConnsHtml(net,conns,examples,firstPeer,peerName){
  return `    <h4>已連線（${conns.length}）</h4>
    ${conns.length?conns.map(c=>{
      const rule=netRuleOf(c);const scope=c.autoScope||{};
      const shareKinds=scope.shareKinds||["space","bot-template","schedule-template"];
      return `
    <div class="card" data-conn="${esc(c.id)}">
      <div class="row"><strong class="grow">${esc(c.alias||c.assistantName||"助理")}（${esc(c.ownerName||"對方")} 的助理）</strong>
      ${netPresencePill(c)}</div>
      <div class="muted small">${esc(c.endpoint||"")}${c.peerVersion?" · 對方版本 "+esc(c.peerVersion):""}${c.lastSeenAt?" · 最後往來 "+fmtTime(c.lastSeenAt):""}</div>
      ${c.outboxCount?`<div class="muted small">📥 ${c.outboxCount} 則訊息排隊補送中（對方上線自動送達，依序不遺失）</div>`:""}
      ${c.presence&&c.presence.detail?`<div class="muted small">${esc(c.presence.detail)}${c.presence.state==="offline"&&c.presence.nextRetryAt?"（下次自動重試 "+fmtTime(c.presence.nextRetryAt)+"）":""}</div>`:""}
      <div class="set-row"><span class="grow"><label>自動處理等級</label><br>
        <span class="muted small">${esc(NET_RULES[rule].desc)}</span></span>
        <select data-netrule="${esc(c.id)}">${Object.entries(NET_RULES).map(([v,r])=>
          `<option value="${v}" ${rule===v?"selected":""}>${esc(r.label)}</option>`).join("")}</select></div>
      <details><summary class="muted small">授權範圍（規則內全自動時適用）</summary>
        <div class="field"><label>授權主題（逗號分隔，留空=協調類都可）</label>
          <input data-netscope-topics="${esc(c.id)}" value="${esc(scope.topics||"")}" placeholder="週報, 會議, 進度"></div>
        <div class="field"><label>可自動分享的種類</label>
          ${[["space","Space"],["bot-template","Bot 範本"],["schedule-template","排程範本"],["connector","Connector（含認證引用，慎選）"]].map(([v,l])=>
            `<label style="margin-right:10px"><input type="checkbox" data-netscope-share="${esc(c.id)}" value="${v}" ${shareKinds.includes(v)?"checked":""}> ${l}</label>`).join("")}</div>
        <div class="field"><label>每日協作成本上限（單位）</label>
          <input type="number" data-netscope-daily="${esc(c.id)}" value="${scope.dailyCollabLimit||200}"></div>
        <button class="btn" data-netscope-save="${esc(c.id)}">儲存授權範圍</button>
        <p class="muted small">敏感事項（密碼/財務/個資/對外承諾/刪除）與 approve 不論等級一律先問你。</p>
      </details>
      <div class="row" style="margin-top:6px">
        <input class="grow" data-netmsg="${esc(c.id)}" placeholder="直接傳訊息給對方助理…">
        <button class="btn" data-netsendbtn="${esc(c.id)}">傳送</button></div>
      <div class="row" style="margin-top:8px">
        <button class="btn" data-netprobe="${esc(c.id)}">重新檢測</button>
        <button class="btn" data-netrename="${esc(c.id)}">改名</button>
        <button class="btn" data-netblock="${esc(c.id)}">${c.blocked?"解除封鎖":"封鎖"}</button>
        <button class="btn danger" data-netdisconnect="${esc(c.id)}">解除連線</button></div>
      ${netCollabHtml(c)}
      <details style="margin-top:8px"><summary class="muted small">自動處理紀錄（可查、可撤銷待辦）</summary>
        ${(c.autoLog||[]).slice().reverse().map(l=>`<div class="muted small">${fmtTime(l.ts)} ${esc(l.detail||l.action||"")}
          ${l.trackingId&&!l.undone?`<button class="btn" data-netundo="${esc(c.id)}|${esc(l.id)}">撤銷</button>`:""}${l.undone?"（已撤銷）":""}</div>`).join("")||'<div class="muted small">還沒有自動處理紀錄</div>'}
      </details>
    </div>`}).join(""):emptyState("還沒有連線","按上面兩步：一鍵產生邀請給對方，或貼上對方給的邀請文字。連上後這裡會出現對方助理與連線狀態。")}
    <div class="card net-guide" id="netHowTo">
      <h4>連上之後，怎麼互動？</h4>
      <p style="margin:0 0 6px"><strong>在對話裡交代（最常用）</strong><br>
      <span class="muted small">直接跟你的助理說要問什麼、協調什麼，或「請${esc(peerName)}的助理 review 這個 PR」。授權範圍內助理自己談完回報結果；重要決策才跳選項給你。</span></p>
      ${examples.map((ex,i)=>`<button class="chip net-ex" data-netexample="${i}">「${esc(ex)}」</button>`).join("")}
      <p class="muted small" style="margin:2px 0 0">點一句會帶到對話輸入框，不會自動送出，你改好再按送出。</p>
    </div>
    <div class="card net-guide" id="netTrouble">
      <h4>連不上？先看診斷，再照清單檢查</h4>
      <ul class="net-check">
        <li><strong>同一個網路嗎？</strong>兩台要在同一個區網或 VPN；在家連公司電腦先連 VPN。</li>
        <li><strong>對方開機中嗎？</strong>對方 Meowse 要執行中；離線時狀態會顯示「對方離線」並自動退避重試，訊息不假裝送達。</li>
        <li><strong>位址對嗎？</strong>用自動偵測的位址（http＋主 port，預設 7788）；不要填舊的區網裝置 port，也不用 https。</li>
        <li><strong>防火牆有擋嗎？</strong>Windows 第一次啟動若跳防火牆詢問，允許 Meowse 在私人/公司網路通訊。</li>
        <li><strong>綁定位址？</strong>「設定＞一般」要是 0.0.0.0（區網可達，預設）；改過要重新啟動。</li>
        <li><strong>邀請還有效嗎？</strong>24 小時內、只能用一次；過期就重新產生。</li>
      </ul>
      <div class="row"><button class="btn" onclick="openSettings('general')">去檢查區網設定</button></div>
    </div>`;
}
function netAzureHtml(conns,azure){
  const s=(azure&&azure.settings)||{};
  const reviews=((azure&&azure.reviews)||[]).slice().reverse();
  const requests=((azure&&azure.requests)||[]).slice().reverse();
  const stateLabel={sent:"請求已送出",received:"已收到","waiting-start":"等你按開始 review",
    reviewing:"對方 review 中","waiting-decision":"等同事決策",approved:"已核准",
    "changes-requested":"已退回待修改",cancelled:"已取消",failed:"失敗"};
  return `<div class="card" id="netAzureCard">
    <h4>Azure PR：請同事助理 review</h4>
    <p class="muted small">你是 PR 發起者時：選同事連線＋填 PR 編號，你的助理會請同事的助理自動 review（用同事自己的 Azure 權限），證據卡給同事本人一鍵決策 approve 或加 feedback，結果回傳給你。approve 永遠同事本人確認，助理不自行 approve；你不持有同事憑證。</p>
    <details><summary class="muted small">我的 Azure 設定（review 別人的 PR 時用；PAT 只存引用）</summary>
      <div class="field"><label>基底位址</label><input id="azBase" value="${esc(s.baseUrl||"")}" placeholder="https://dev.azure.com/組織 或公司內網 collection 位址"></div>
      <div class="field"><label>專案 / Repo</label><div class="row">
        <input class="grow" id="azProject" value="${esc(s.project||"")}" placeholder="專案">
        <input class="grow" id="azRepo" value="${esc(s.repo||"")}" placeholder="repo"></div></div>
      <div class="field"><label>PAT 引用（環境變數名稱或憑證庫條目名稱，不要填值）</label><div class="row">
        <select id="azAuthKind"><option value="env" ${s.authKind!=="vault"?"selected":""}>環境變數</option>
        <option value="vault" ${s.authKind==="vault"?"selected":""}>憑證庫條目</option>
        <option value="none" ${s.authKind==="none"?"selected":""}>不用認證</option></select>
        <input class="grow" id="azAuthRef" value="${esc(s.authRef||"")}" placeholder="例如 AZURE_PAT（名稱）"></div></div>
      <div class="field"><label>reviewerId（可留空自動查登入身分）</label>
        <input id="azReviewer" value="${esc(s.reviewerId||"")}"></div>
      <button class="btn" id="azSaveSettings">儲存 Azure 設定</button>
    </details>
    <div class="field" style="margin-top:8px"><label>請同事 review 我的 PR</label>
      <div class="row"><select id="azConn">${conns.map(c=>
        `<option value="${esc(c.id)}">${esc(c.alias||c.ownerName||"同事")}的助理</option>`).join("")}</select>
      <input id="azPrId" type="number" placeholder="PR 編號" style="width:110px">
      <input class="grow" id="azContext" placeholder="脈絡（改了什麼、想請他看哪裡）">
      <button class="btn primary" id="azRequest">請同事 review</button></div></div>
    ${requests.map(r=>`<div class="row" style="margin-top:6px">
      <span class="grow">PR #${r.prId}（${r.role==="requester"?"我請 "+esc(r.peerOwner||"同事"):"同事請我"}）
      <span class="pill ${r.state==="approved"?"ok":r.state==="changes-requested"?"bad":""}">${esc(stateLabel[r.state]||r.state)}</span>
      ${r.feedback?`<span class="muted small">${esc(r.feedback)}</span>`:""}</span>
      ${r.role==="reviewer"&&r.state==="waiting-start"?`<button class="btn primary" data-azstart="${esc(r.id)}">開始 review</button>`:""}
      ${r.role==="requester"&&["sent","reviewing","waiting-decision"].includes(r.state)?
        `<button class="btn" data-azremind="${esc(r.id)}">禮貌提醒</button>`:""}
      ${!["approved","changes-requested","cancelled"].includes(r.state)?
        `<button class="btn" data-azcancel="${esc(r.id)}">取消</button>`:""}
    </div>`).join("")}
    ${reviews.map(r=>`<div class="card" style="margin-top:8px">
      <div class="row"><strong class="grow">PR #${r.prId} ${esc(r.title||"")}</strong>
      <span class="pill ${r.recommendation==="approve"?"ok":r.recommendation==="request-changes"?"bad":""}">建議：${esc({approve:"核准","request-changes":"要求修改",look:"我自己看"}[r.recommendation]||r.recommendation)}</span></div>
      <div class="muted small">${esc(r.author||"")} · ${esc(r.sourceBranch||"")} → ${esc(r.targetBranch||"")} · ${r.filesChanged} 個檔案 · 未解決討論 ${r.unresolvedThreads}</div>
      <div class="muted small">CI：${(r.ci||[]).map(x=>esc(x.name||"")+":"+(x.state==="succeeded"?"通過":x.state==="failed"?"失敗":esc(x.state||""))).join("、")||"查不到"}</div>
      ${(r.risks||[]).map(x=>`<div class="small">⚠️ ${esc(x)}</div>`).join("")}
      ${(r.unverified||[]).map(x=>`<div class="muted small">未驗證：${esc(x)}</div>`).join("")}
      ${r.peerOpinion?`<div class="small">${esc(r.peerOpinion)}</div>`:""}
      <p style="margin:4px 0">${esc(r.recommendationReason||"")}</p>
      ${r.decision?`<div class="muted small">已決定：${esc(r.decision)}（${esc(r.decisionResult||"")}）</div>`
      :`<div class="row">
        <button class="btn primary" data-azdecide="${esc(r.id)}|approve">核准 approve</button>
        <button class="btn" data-azdecide="${esc(r.id)}|request-changes">要求修改（加 feedback）</button>
        <button class="btn" data-azdecide="${esc(r.id)}|look">我自己看</button></div>`}
    </div>`).join("")}
  </div>`;
}
async function setNetwork(body,seq){
  const [net,azure]=await Promise.all([get("/api/network"),
    get("/api/azure-pr").catch(()=>null)]);
  if(seq!==undefined&&seq!==state.setSeq)return;
  const conns=net.connections||[];
  const firstPeer=conns.find(c=>!c.blocked)||conns[0];
  const peerName=firstPeer?(firstPeer.ownerName||"對方"):"某某";
  const examples=[
    `請${peerName}的助理協調週報會議時間，談好告訴我結果`,
    `請${peerName}的助理 review 我的 PR，證據給他本人決策`,
    `請${peerName}的助理看規格文件給意見`,
    `問${peerName}的助理：週報目前進度如何`,
    `交接給${peerName}的助理：整理會議記錄，期限週五下班前`,
    `請${peerName}的助理提醒他下午三點交報告`];
  setHtml(body,netHtml(net,conns,examples,firstPeer,peerName,azure));
  bindNetCards(net,conns,examples);
  bindNetAzure(conns);
}
function bindNetCards(net,conns,examples){
  const rerender=()=>guard(renderSetPane());
  $$("#setBody [data-netgoto]").forEach(b=>b.onclick=()=>{
    const el=byId(b.dataset.netgoto);
    if(el){el.scrollIntoView({behavior:"smooth",block:"start"});
      const f=el.querySelector("input,textarea");if(f)later(()=>f.focus(),350)}});
  $$("#setBody [data-netcopy]").forEach(b=>b.onclick=()=>guard((async()=>{
    await writeClipboard(b.dataset.netcopy);toast("已複製")})()));
  $$("#setBody [data-netexample]").forEach(b=>b.onclick=()=>guard((async()=>{
    const text=examples[+b.dataset.netexample];if(!text)return;
    closeSettings();switchView("chat");await ensureChat();
    input.value=input.value.trim()?input.value.replace(/\s+$/,"")+"\n"+text:text;
    autoGrow();scheduleDraftSave();renderChipBar();input.focus();
    toast("已帶入對話輸入框，檢查後再按送出（不會自動送）")})()));
  $("#netSelftest").onclick=()=>guard((async()=>{
    const r=await post("/api/network/selftest",{});
    setHtml($("#netSelftestOut"),(r.checks||[]).map(c=>
      `<div class="small">${c.ok?"✅":"⚠️"} <strong>${esc(c.label)}</strong>：${esc(c.detail)}</div>`).join("")
      +`<button class="btn" id="netSelftestCopy">複製檢測結果給對方</button>`);
    $("#netSelftestCopy").onclick=()=>guard((async()=>{
      await writeClipboard(r.copyText||"");toast("已複製")})());
  })());
  $("#netDiagBtn").onclick=()=>guard((async()=>{
    const ep=$("#netDiagInput").value.trim();
    if(!ep)return toast("先貼對方位址","error");
    const r=await post("/api/network/diagnose",{endpoint:ep});
    setHtml($("#netDiag"),r.ok
      ?`<div class="card"><strong>✅ 連得到</strong><span class="muted small"> ${esc(r.endpoint)}（對方版本 ${esc(r.version||"?")}）</span></div>`
      :netDiagHtml(r.diagnosis)+(r.copyText?`<button class="btn" id="netDiagCopy">複製診斷給對方</button>`:""));
    const cp=$("#netDiagCopy");
    if(cp)cp.onclick=()=>guard((async()=>{await writeClipboard(r.copyText);toast("已複製")})());
  })());
  $("#netInvite").onclick=()=>guard((async()=>{
    await post("/api/network/identity",{ownerName:$("#netOwner").value});
    const r=await post("/api/network/invite",{endpoint:$("#netEndpoint").value});
    setHtml($("#netInviteOut"),`
      ${r.note?`<p class="small">${esc(r.note)}</p>`:""}
      <div class="field"><label>邀請文字（24 小時內有效、只能用一次；整段傳給對方貼上）</label>
      <textarea rows="4" readonly onclick="this.select()">${esc(r.shareText)}</textarea></div>
      <button class="btn primary" id="netInviteCopy">複製邀請文字</button>`);
    $("#netInviteCopy").onclick=()=>guard((async()=>{
      await writeClipboard(r.shareText);toast("已複製，傳給對方貼上即可")})());
  })());
  $("#netAccept").onclick=()=>guard((async()=>{
    await post("/api/network/identity",{ownerName:$("#netOwner").value});
    try{
      const r=await post("/api/network/accept",{invite:$("#netAcceptText").value,endpoint:""});
      toast("已連線"+(r.note?"（"+r.note+"）":""));rerender();
    }catch(e){
      setHtml($("#netAcceptOut"),netDiagHtml({title:String(e.message||e),
        nextStep:"照上面診斷處理後再試；邀請碼沒有被消耗（連不上時不會失效）"}));
    }
  })());
  $$("#setBody [data-netrule]").forEach(sel=>sel.onchange=()=>guard((async()=>{
    await post("/api/network/rule",{connectionId:sel.dataset.netrule,rule:sel.value});
    toast("自動處理等級已更新");rerender()})()));
  $$("#setBody [data-netscope-save]").forEach(b=>b.onclick=()=>guard((async()=>{
    const id=b.dataset.netscopeSave;
    const shareKinds=$$("#setBody [data-netscope-share]").filter(x=>x.dataset.netscopeShare===id&&x.checked).map(x=>x.value);
    const c=conns.find(x=>x.id===id);
    await post("/api/network/rule",{connectionId:id,rule:netRuleOf(c),autoScope:{
      topics:$(`[data-netscope-topics="${id}"]`).value,
      shareKinds,
      dailyCollabLimit:+$(`[data-netscope-daily="${id}"]`).value||200}});
    toast("授權範圍已儲存")})()));
  $$("#setBody [data-netsendbtn]").forEach(b=>b.onclick=()=>guard((async()=>{
    const input=$(`[data-netmsg="${b.dataset.netsendbtn}"]`);
    const text=input.value.trim();if(!text)return toast("先輸入訊息","error");
    if(input.dataset.pendingText!==text||!input.dataset.pendingId){
      input.dataset.pendingText=text;
      input.dataset.pendingId="netmsg-"+Date.now().toString(36)+Math.random().toString(36).slice(2,10)}
    const clientMsgId=input.dataset.pendingId;
    const done=()=>{input.value="";delete input.dataset.pendingText;delete input.dataset.pendingId;
      toast("已送到對方助理")};
    try{await post("/api/network/send",{connectionId:b.dataset.netsendbtn,kind:"message",text,clientMsgId});done()}
    catch(e){
      if(/先問|確認|授權|敏感/.test(String(e.message))){
        if(await confirmDialog("需要你確認",String(e.message)+"\n\n"+text,"確認傳送")){
          await post("/api/network/send",{connectionId:b.dataset.netsendbtn,kind:"message",text,clientMsgId,approved:true});
          done()}
      }else throw e}})()));
  $$("#setBody [data-netprobe]").forEach(b=>b.onclick=()=>guard((async()=>{
    const r=await post("/api/network/probe",{connectionId:b.dataset.netprobe});
    toast(r.presence.state==="online"?"已連線":(r.presence.detail||"對方離線"));
    rerender()})()));
  $$("#setBody [data-netrename]").forEach(b=>b.onclick=()=>guard((async()=>{
    const c=conns.find(x=>x.id===b.dataset.netrename);
    const alias=await promptDialog("改名","這條連線的顯示名稱（留空還原）",c.alias||"");
    if(alias===null)return;
    await post("/api/network/rename",{connectionId:b.dataset.netrename,alias});
    rerender()})()));
  $$("#setBody [data-netblock]").forEach(b=>b.onclick=()=>guard((async()=>{
    const c=conns.find(x=>x.id===b.dataset.netblock);
    await post("/api/network/block",{connectionId:b.dataset.netblock,blocked:!c.blocked});
    rerender()})()));
  $$("#setBody [data-netdisconnect]").forEach(b=>b.onclick=()=>guard((async()=>{
    if(await confirmDialog("解除連線？","之後雙方助理不能再互傳訊息，需重新邀請。","解除")){
      await post("/api/network/disconnect",{connectionId:b.dataset.netdisconnect});
      rerender()}})()));
  $$("#setBody [data-netundo]").forEach(b=>b.onclick=()=>guard((async()=>{
    const [connId,logId]=b.dataset.netundo.split("|");
    const r=await post("/api/network/auto-undo",{connectionId:connId,logId});
    toast(r.message||"已撤銷");rerender()})()));
  $$("#setBody [data-collab-start]").forEach(b=>b.onclick=()=>guard((async()=>{
    const id=b.dataset.collabStart;
    const options=$(`[data-collab-options="${id}"]`).value.split(/[,，]/).map(s=>s.trim()).filter(Boolean);
    await post("/api/network/collab/start",{connectionId:id,
      topic:$(`[data-collab-topic="${id}"]`).value,
      goal:$(`[data-collab-goal="${id}"]`).value,options});
    toast("已交給助理自己談，結果會回報");rerender()})()));
  $$("#setBody [data-collab-choose]").forEach(b=>b.onclick=()=>guard((async()=>{
    const [connId,sessionId,choice]=b.dataset.collabChoose.split("|");
    await post("/api/network/collab/choose",{connectionId:connId,sessionId,choice});
    rerender()})()));
  $$("#setBody [data-collab-stop]").forEach(b=>b.onclick=()=>guard((async()=>{
    const [connId,sessionId]=b.dataset.collabStop.split("|");
    await post("/api/network/collab/stop",{connectionId:connId,sessionId});
    toast("已喊停");rerender()})()));
}
function bindNetAzure(conns){
  const rerender=()=>guard(renderSetPane());
  const azSave=$("#azSaveSettings");
  if(azSave)azSave.onclick=()=>guard((async()=>{
    await post("/api/azure-pr/settings",{baseUrl:$("#azBase").value,
      project:$("#azProject").value,repo:$("#azRepo").value,
      authKind:$("#azAuthKind").value,authRef:$("#azAuthRef").value,
      reviewerId:$("#azReviewer").value});
    toast("Azure 設定已儲存（PAT 只存引用）")})());
  const azReq=$("#azRequest");
  if(azReq)azReq.onclick=()=>guard((async()=>{
    if(!$("#azConn").value)return toast("先跟同事助理連線","error");
    try{
      const r=await post("/api/azure-pr/request",{connectionId:$("#azConn").value,
        prId:+$("#azPrId").value,context:$("#azContext").value});
      toast(r.message);rerender();
    }catch(e){
      if(/先問|確認|授權|敏感/.test(String(e.message))
        &&await confirmDialog("需要你確認",String(e.message),"確認送出")){
        const r=await post("/api/azure-pr/request",{connectionId:$("#azConn").value,
          prId:+$("#azPrId").value,context:$("#azContext").value,approved:true});
        toast(r.message);rerender();
      }else throw e;
    }})());
  $$("#setBody [data-azstart]").forEach(b=>b.onclick=()=>guard((async()=>{
    const r=await post("/api/azure-pr/request/start",{requestId:b.dataset.azstart});
    toast(r.message||"已開始 review");rerender()})()));
  $$("#setBody [data-azremind]").forEach(b=>b.onclick=()=>guard((async()=>{
    const r=await post("/api/azure-pr/request/remind",{requestId:b.dataset.azremind});
    toast(r.message);rerender()})()));
  $$("#setBody [data-azcancel]").forEach(b=>b.onclick=()=>guard((async()=>{
    const r=await post("/api/azure-pr/request/cancel",{requestId:b.dataset.azcancel});
    toast(r.message);rerender()})()));
  $$("#setBody [data-azdecide]").forEach(b=>b.onclick=()=>guard((async()=>{
    const [reviewId,decision]=b.dataset.azdecide.split("|");
    let comment="";
    if(decision==="request-changes"){
      comment=await promptDialog("要求修改","給 PR 發起者的 feedback（確認後送出）","");
      if(comment===null)return;
    }
    if(decision==="approve"&&!await confirmDialog("確認 approve？",
      "這是重要決策：確認證據後，助理才會送出 approve。","確認 approve"))return;
    const r=await post("/api/azure-pr/decide",{reviewId,decision,comment});
    toast(r.message);rerender()})()));
}
