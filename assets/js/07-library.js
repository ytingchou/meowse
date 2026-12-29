/* ============ Library ============ */
const spaceUrl=(path,dl)=>`/api/spaces/file?path=${encodeURIComponent(path)}&token=${encodeURIComponent(token)}${dl?"&download=1":""}`;
async function loadLibrary(){
  try{const g=store.get("meowse-lib-grid");if(g!=null)state.libGrid=g==="1";
    const so=store.get("meowse-lib-sort");if(so)state.libSort=so;}catch(_){}
  const main=$("#libMain");
  if(main&&!state.libDetail)setHtml(main,`<div class="lib-head"><h1>Library</h1></div>`+skeleton());
  try{
    state.spaces=await get("/api/spaces");
  }catch(e){
    renderLibSide();
    if(main){setHtml(main,`<div class="lib-head"><h1>Library</h1></div>`+errorCard(e.message));
      bindRetry(main,loadLibrary)}
    return;
  }
  if(state.libSection==="databases"&&!adv("databases"))state.libSection="all";
  renderLibrary();renderNav();
  if(adv("databases"))get("/api/databases").then(d=>{state.libDbCount=(d.databases||[]).length;renderLibSide()}).catch(()=>{});
  get("/api/trash").then(x=>{state.libTrashCount=x.length;renderLibSide()}).catch(()=>{});
}
const LIB_DOC_KINDS=["md","markdown","txt","pdf","doc","docx","xls","xlsx","csv","ppt","pptx","json"];
const LIB_IMG_KINDS=["png","jpg","jpeg","gif","svg","webp"];
const LIB_VID_KINDS=["mp4","mov","webm"];
function libSections(){
  const en=lang()==="en";
  return [
    {group:en?"Browse":"瀏覽",items:[
      ["all",en?"All":"全部","library"],
      ["pinned",en?"Pinned":"已釘選","pin"],
      ["spaces","Spaces","globe"],
      ["documents",en?"Documents":"文件","file"],
      ...(adv("databases")?[["databases",en?"Databases":"資料庫","db"]]:[])]},
    {group:en?"Media":"媒體",items:[
      ["images",en?"Images":"圖片","image"],
      ["videos",en?"Videos":"影片","video"]]},
    {group:en?"System":"系統",items:[
      ["system",en?"System files":"系統檔案","gear"],
      ["trash",t("trash"),"trash"]]}];
}
function libSectionLabel(sec){
  for(const g of libSections())for(const [v,l]of g.items)if(v===sec)return l;
  return "Library";
}
function libInSection(f,sec){
  if(sec==="system")return !!f.system;
  if(f.system)return false;
  if(sec==="all")return true;
  if(sec==="pinned")return !!f.pinned;
  if(sec==="spaces")return f.path.startsWith("workspace/spaces/");
  if(sec==="documents")return LIB_DOC_KINDS.includes(f.kind);
  if(sec==="images")return LIB_IMG_KINDS.includes(f.kind);
  if(sec==="videos")return LIB_VID_KINDS.includes(f.kind);
  return false;
}
function libCounts(){
  const c={};
  for(const g of libSections())for(const [v]of g.items)
    if(v!=="databases"&&v!=="trash")c[v]=state.spaces.filter(f=>libInSection(f,v)).length;
  if(state.libDbCount!=null)c.databases=state.libDbCount;
  if(state.libTrashCount!=null)c.trash=state.libTrashCount;
  return c;
}
function fmtBytes(n){
  n=Number(n||0);
  if(n<1024)return n+" B";
  if(n<1048576)return (n/1024).toFixed(n<10240?1:0)+" KB";
  if(n<1073741824)return (n/1048576).toFixed(1)+" MB";
  return (n/1073741824).toFixed(2)+" GB";
}
function libTypeLabel(f){
  const en=lang()==="en";
  if(f.path.startsWith("workspace/spaces/"))return "Space";
  if(LIB_IMG_KINDS.includes(f.kind))return en?"Image":"圖片";
  if(LIB_VID_KINDS.includes(f.kind))return en?"Video":"影片";
  if(LIB_DOC_KINDS.includes(f.kind))return (f.kind||"").toUpperCase();
  return (f.kind||(en?"File":"檔案")).toUpperCase();
}
function libFiltered(){
  const sec=state.libSection;
  let list=state.spaces.filter(f=>libInSection(f,sec));
  const q=($("#libSearch")&&$("#libSearch").value||"").trim().toLowerCase();
  if(q)list=list.filter(f=>f.name.toLowerCase().includes(q)||f.path.toLowerCase().includes(q));
  list.sort((a,b)=>{
    if(a.pinned!==b.pinned)return a.pinned?-1:1;
    if(state.libSort==="name")return a.name.localeCompare(b.name);
    if(state.libSort==="size")return b.size-a.size;
    return b.mtime-a.mtime;
  });
  return list;
}
function renderLibSide(){
  const counts=libCounts();
  setHtml($("#libSide"),`<h1>Library</h1>
    <p class="lib-side-sub">${lang()==="en"?"Spaces, documents and files Meowse made for you.":"喵斯為你做的 Spaces、文件與檔案都在這裡。"}</p>`+
    libSections().map(g=>`<h4>${esc(g.group)}</h4>`+g.items.map(([v,l,ic])=>
      `<button data-libsec="${v}" class="${state.libSection===v?"active":""}" aria-current="${state.libSection===v}">${icon(ic,16)}<span>${esc(l)}</span>${counts[v]!=null?`<span class="cnt">${counts[v]}</span>`:""}</button>`).join("")).join(""));
  $$("#libSide [data-libsec]").forEach(b=>b.onclick=()=>{
    state.libSection=b.dataset.libsec;state.libShown=80;state.libSelect=false;state.libSelected.clear();
    state.libDetail=null;state.libListScroll=0;
    renderLibrary()});
}
async function renderLibTrash(){
    let trash;
    try{trash=await get("/api/trash")}catch(e){
      setHtml($("#libMain"),`<div class="lib-head"><h1>${t("trash")}</h1></div>`+errorCard(e.message));
      bindRetry($("#libMain"),renderLibrary);return}
    state.libTrashCount=trash.length;renderLibSide();
    setHtml($("#libMain"),`<div class="lib-head"><h1>${t("trash")}</h1>
      <span class="lib-count">${trash.length} ${lang()==="en"?"items":"項"}</span></div>
      <p class="muted">${t("trashSub")}</p>`+
      (trash.length?`<div class="lib-list">`+trash.map(x=>`<div class="lib-card" style="cursor:default">
        <div class="thumb">${icon("trash",22)}</div>
        <div class="lib-body"><div class="name">${esc(x.name)}</div>
        <div class="meta">${esc(x.path)} · ${fmtTime(x.deletedAt)}</div></div>
        <button class="btn" data-restore="${esc(x.trashPath)}">${t("restore")}</button>
        <button class="btn danger" data-purge="${esc(x.trashPath)}">${t("purge")}</button></div>`).join("")+"</div>"
        :`<div class="empty"><strong>${t("trashEmpty")}</strong>${lang()==="en"?"Deleted files land here first and can be restored.":"刪除的檔案會先進回收桶，可還原。"}</div>`));
    $$("#libMain [data-restore]").forEach(b=>b.onclick=()=>guard((async()=>{
      try{await post("/api/trash/restore",{trashPath:b.dataset.restore})}
      catch(e){
        if(!String(e.message).includes("覆寫"))throw e;
        if(!await confirmDialog("還原會覆寫同名檔案",e.message,"覆寫還原"))return;
        await post("/api/trash/restore",{trashPath:b.dataset.restore,overwrite:true});
      }
      toast("已還原");guard(loadLibrary())})()));
    $$("#libMain [data-purge]").forEach(b=>b.onclick=async()=>{
      if(await confirmDialog("永久刪除？","無法復原。","永久刪除")){
        await post("/api/trash/purge",{trashPath:b.dataset.purge});guard(loadLibrary())}});
    return;
}
function bindLibraryList(en){
  const libMore=$("#libMore");if(libMore)libMore.onclick=()=>{state.libShown+=80;renderLibrary()};
  const clearBtn=$("#libClearSearch");if(clearBtn)clearBtn.onclick=()=>{const el=$("#libSearch");if(el)el.value="";state.libShown=80;renderLibrary()};
  fxOn($("#libSearch"),"input",()=>{state.libShown=80;renderLibraryKeepSearch()});
  $("#libSort").onchange=e=>{state.libSort=e.target.value;try{store.set("meowse-lib-sort",state.libSort)}catch(_){}renderLibrary()};
  $("#libGridBtn").onclick=()=>{state.libGrid=true;try{store.set("meowse-lib-grid","1")}catch(_){}renderLibrary()};
  $("#libListBtn").onclick=()=>{state.libGrid=false;try{store.set("meowse-lib-grid","0")}catch(_){}renderLibrary()};
  const libTplBtn=$("#libTplBtn");
  if(libTplBtn)libTplBtn.onclick=()=>openSettings("share");
  const libSpaceImportBtn=$("#libSpaceImportBtn");
  if(libSpaceImportBtn)libSpaceImportBtn.onclick=()=>guard((async()=>{
    const pkg=await pickPackageFile();if(!pkg)return;
    const pv=await post("/api/v20/spaces/preview",{package:pkg});
    if(!await confirmDialog("匯入這個 Space？",
      `名稱：${pv.name||"未命名"}；${pv.includesRecords?`含 ${pv.recordCount} 筆資料`:"不含資料"}。`,"匯入"))return;
    const r=await post("/api/v20/spaces/import",{package:pkg});
    toast(r.message);await loadLibrary();guard(previewSpace(r.path));
  })().catch(e=>toast(e.message,"error")));
  $("#libSelectBtn").onclick=()=>{state.libSelect=!state.libSelect;state.libSelected.clear();renderLibrary()};
  const delSel=$("#libDelSel");
  if(delSel)delSel.onclick=async()=>{
    if(!state.libSelected.size)return;
    if(await confirmDialog("刪除所選檔案？",`${state.libSelected.size} 個檔案將移入回收桶。`,"刪除")){
      for(const p of state.libSelected)await del("/api/spaces/file?path="+encodeURIComponent(p));
      state.libSelected.clear();state.libSelect=false;guard(loadLibrary());}};
  $$("#libMain [data-libcheck]").forEach(c=>c.onclick=e=>{e.stopPropagation();
    c.checked?state.libSelected.add(c.dataset.libcheck):state.libSelected.delete(c.dataset.libcheck);
    const card=c.closest(".lib-card");if(card)card.classList.toggle("selected",c.checked);
    const btn=$("#libDelSel");if(btn){btn.textContent=`刪除所選（${state.libSelected.size}）`;btn.disabled=!state.libSelected.size}});
  $$("#libMain [data-lib]").forEach(card=>{
    const openCard=()=>{
      if(state.libSelect){const c=card.querySelector("[data-libcheck]");if(c)c.click();return}
      state.libListScroll=$("#libMain").scrollTop;
      guard(previewSpace(card.dataset.lib))};
    card.onclick=e=>{
      if(e.target.closest("[data-libmenu]")||e.target.closest("[data-libcheck]"))return;
      openCard()};
    /* v0.19.2 卡片鍵盤可達：Tab 聚焦、Enter/空白開啟（選取模式切換勾選） */
    card.onkeydown=e=>{
      if(e.target!==card)return;
      if(e.key==="Enter"||e.key===" "){e.preventDefault();openCard()}};
  });
  $$("#libMain [data-libmenu]").forEach(b=>b.onclick=e=>{
    e.stopPropagation();const f=state.spaces.find(x=>x.path===b.dataset.libmenu);
    const r=b.getBoundingClientRect();
    showMenu(Math.min(r.left-150,innerWidth-210),r.bottom+4,[
      {label:en?"Open":"開啟",icon:"library",fn:()=>guard(previewSpace(f.path))},
      {label:f.pinned?(en?"Unpin":"取消釘選"):(en?"Pin":"釘選"),icon:"pin",fn:async()=>{
        await post("/api/spaces/pin",{path:f.path,pinned:!f.pinned});guard(loadLibrary())}},
      {label:en?"Share (export file)":"分享（匯出檔案）",icon:"share",fn:()=>{navigate(spaceUrl(f.path,true));
        toast("本地版無公開連結，已匯出檔案供你傳送")}},
      {label:en?"Download":"下載",icon:"download",fn:()=>navigate(spaceUrl(f.path,true))},
      {label:en?"Version history":"版本歷史",icon:"clock",fn:()=>guard(showVersions(f.path))},
      {label:t("rename"),icon:"edit",fn:async()=>{
        const name=await promptDialog(t("rename"),"新名稱",f.name);if(!name)return;
        const r=await post("/api/v12/library/rename",{path:f.path,newName:name});
        toast(r.message);guard(loadLibrary())}},
      ...(f.path.toLowerCase().endsWith(".zip")?[{label:t("unzip"),icon:"file",fn:async()=>{
        const r=await post("/api/v12/library/unzip",{path:f.path});
        toast(r.message);guard(loadLibrary())}}]:[]),
      ...(LIB_VID_KINDS.includes(f.kind)
        ?[{label:"影片抽幀",icon:"image",fn:async()=>{
          const r=await post("/api/v12/media/video-frames",{path:f.path,count:6});
          toast(r.message);guard(loadLibrary())}}]:[]),
      {label:en?"Discuss in chat":"在對話中討論",icon:"chat",fn:()=>newChat("討論檔案",`我們來討論這個檔案：${f.path}`)},
      "---",
      {label:en?"Delete":"刪除",icon:"trash",danger:true,fn:async()=>{
        if(f.system)return toast("系統檔案不可刪除","error");
        if(await confirmDialog("刪除檔案？","將移入回收桶，可還原。","刪除")){
          await del("/api/spaces/file?path="+encodeURIComponent(f.path));guard(loadLibrary())}}},
    ])});
}
async function renderLibrary(){
  renderLibSide();
  // v0.17.1：詳情開啟時整頁顯示詳情（列表隱藏），loadLibrary 重繪不踢回列表
  if(state.libDetail){ await renderLibDetail(); return; }
  if(state.libSection==="databases"){ await renderDatabases(); return; }
  if(state.libSection==="trash"){await renderLibTrash();return}
  const en=lang()==="en";
  const list=libFiltered();
  const q=($("#libSearch")&&$("#libSearch").value||"").trim();
  const emptyHtml=q
    ?`<div class="empty"><strong>${en?"No matches":"找不到符合的檔案"}</strong>${en?"Try another keyword, or browse a different category.":"換個關鍵字，或到其他分類看看。"}<div style="margin-top:12px"><button class="btn" id="libClearSearch">${en?"Clear search":"清除搜尋"}</button></div></div>`
    :`<div class="empty"><strong>${en?"Nothing here yet":"這裡還沒有東西"}</strong>${
      state.libSection==="pinned"?(en?"Pin a file from its ⋯ menu and it will stay here.":"在檔案的 ⋯ 選單按「釘選」，就會固定在這裡。")
      :state.libSection==="spaces"?(en?"Ask Meowse to build a small tool or page; it becomes a Space here.":"在對話裡請喵斯做個小工具或頁面，就會成為這裡的 Space。")
      :(en?"Deliverables Meowse makes for you appear here.":"喵斯為你產出的交付物會出現在這裡。")}</div>`;
  setHtml($("#libMain"),`
    <div class="lib-head"><h1>${esc(libSectionLabel(state.libSection))}</h1>
      <span class="lib-count">${list.length} ${en?"items":"項"}${q?` · ${en?"matching":"符合"}「${esc(q)}」`:""}</span></div>
    <div class="lib-toolbar">
      <div class="lib-search">${icon("search",16)}<input id="libSearch" type="search" placeholder="${en?"Search name or path…":"搜尋名稱或路徑…"}" value="${esc(q)}" aria-label="${t("searchFiles")}"></div>
      <select id="libSort" aria-label="排序">
        <option value="mtime" ${state.libSort==="mtime"?"selected":""}>${t("sortRecent")}</option>
        <option value="name" ${state.libSort==="name"?"selected":""}>${t("sortName")}</option>
        <option value="size" ${state.libSort==="size"?"selected":""}>${t("sortSize")}</option></select>
      <div class="seg" role="group" aria-label="${en?"View":"檢視"}">
        <button id="libGridBtn" class="${state.libGrid?"active":""}" aria-pressed="${state.libGrid}">${icon("grid",14)} ${en?"Grid":"格狀"}</button>
        <button id="libListBtn" class="${!state.libGrid?"active":""}" aria-pressed="${!state.libGrid}">${icon("list",14)} ${en?"List":"列表"}</button></div>
      ${state.libSection==="spaces"?`<button class="btn primary" id="libTplBtn">範本藝廊</button>
      <button class="btn" id="libSpaceImportBtn">匯入分享包</button>`:""}
      <button class="btn" id="libSelectBtn">${state.libSelect?t("finish"):(en?"Select":"選取")}</button>
      ${state.libSelect?`<button class="btn danger" id="libDelSel" ${state.libSelected.size?"":"disabled"}>刪除所選（${state.libSelected.size}）</button>`:""}
    </div>
    <div id="libGrid" class="${state.libGrid?"lib-grid":"lib-list"}">
    ${list.length?list.slice(0,state.libShown).map(f=>`
      <div class="lib-card ${state.libSelected.has(f.path)?"selected":""}" data-lib="${esc(f.path)}" title="${esc(f.path)}" tabindex="0" role="button" aria-label="開啟 ${esc(f.name)}">
        ${state.libSelect?`<input type="checkbox" data-libcheck="${esc(f.path)}" ${state.libSelected.has(f.path)?"checked":""} aria-label="${esc(f.name)}">`:""}
        ${f.pinned&&!state.libSelect?`<span class="pin-mark" title="${en?"Pinned":"已釘選"}">${icon("pin",14)}</span>`:""}
        <div class="thumb">${LIB_IMG_KINDS.includes(f.kind)
          ?`<img src="${spaceUrl(f.path)}" alt="" loading="lazy">`
          :icon(f.path.startsWith("workspace/spaces/")?"globe":LIB_VID_KINDS.includes(f.kind)?"video":"file",30)}
          <span class="type-badge">${esc(libTypeLabel(f))}</span></div>
        <div class="lib-body"><div class="name">${esc(f.name)}</div>
        <div class="meta">${esc(libTypeLabel(f))} · ${fmtBytes(f.size)} · ${fmtTime(f.mtime)}</div>
        <div class="path">${esc(f.path.replace(/^workspace\//,""))}</div></div>
        <button class="icon-btn" data-libmenu="${esc(f.path)}" aria-label="${en?"File menu":"檔案選單"}">${icon("more",18)}</button>
      </div>`).join("")
      +(list.length>state.libShown?`<div class="virt-bar" style="grid-column:1/-1"><button class="btn" id="libMore">載入更多（還有 ${list.length-state.libShown} 個）</button></div>`:"")
      :emptyHtml}
    </div>
    <div id="libUsage" class="muted small"></div>`);
  if(state.libListScroll)$("#libMain").scrollTop=state.libListScroll;
  get("/api/v12/library/usage").then(u=>{
    const el=$("#libUsage");if(el)el.textContent=t("usageStats")+"："+
      u.sections.map(x=>`${x.name} ${fmtBytes(x.bytes)}/${x.files}${en?" files":"檔"}`).join(" · ");
  }).catch(()=>{const el=$("#libUsage");if(el)el.textContent="用量統計載入失敗（不影響檔案瀏覽）"});
  bindLibraryList(en);
}
fxOn(document,"click",e=>{
  const c=e.target.closest("[data-libclose]");if(!c)return;
  if(state.libDetail)closeLibDetail();
  else{const card=c.closest(".card");if(card)card.remove()}});
function renderLibraryKeepSearch(){
  const v=$("#libSearch").value;renderLibrary();
  const el=$("#libSearch");el.value=v;el.focus();el.setSelectionRange(v.length,v.length);
}
async function showVersions(path){
  const versions=await get("/api/spaces/versions?path="+encodeURIComponent(path));
  modal(`<h2>版本歷史</h2><p class="muted">${esc(path)}</p>`+
    (versions.length?versions.map(v=>`<div class="list-row"><span class="grow">${fmtTime(+v.version)} · ${fmtBytes(v.size)}</span>
      <button class="btn" data-vrestore="${esc(v.version)}">還原</button></div>`).join("")
      :emptyState("尚無版本快照","編輯儲存時會自動留版。")));
  $$("#modalBox [data-vrestore]").forEach(b=>b.onclick=async()=>{
    await post("/api/spaces/restore",{path,version:b.dataset.vrestore});
    closeModal();toast("已還原版本");guard(previewSpace(path))});
}
/* ============ v0.17.1 Library 詳情/預覽版面 ============
   選取 item 後整頁切換：標題列（返回/名稱/類型徽章/上一個下一個/關閉）、
   主要操作一排可見、主預覽最大化、右側資訊欄（大小/時間/路徑複製/版本）。
   預覽依類型分流；二進位格式誠實顯示無法內嵌預覽，不再當文字硬讀。 */
const LIB_AUDIO_KINDS=["mp3","m4a","wav","ogg"];
const LIB_TEXT_KINDS=["md","markdown","txt","json","log","csv","js","ts","css","xml","yml","yaml","toml","ini","sh","py","rs","html","htm"];
function libNaturalSection(f){
  if(f.system)return "system";
  if(f.path.startsWith("workspace/spaces/"))return "spaces";
  if(LIB_IMG_KINDS.includes(f.kind))return "images";
  if(LIB_VID_KINDS.includes(f.kind))return "videos";
  if(LIB_DOC_KINDS.includes(f.kind))return "documents";
  return "all";
}
function libSiblings(path){
  let list=libFiltered();
  if(!list.some(f=>f.path===path)){
    const f=state.spaces.find(x=>x.path===path);
    if(f){state.libSection=libNaturalSection(f);list=libFiltered();}
  }
  return list;
}
async function previewSpace(path){
  // 既有入口（卡片/rail 釘選/對話卡/版本還原）統一進詳情頁
  if(!state.spaces.some(f=>f.path===path)){
    try{state.spaces=await get("/api/spaces")}catch(_){}
  }
  const f=state.spaces.find(x=>x.path===path);
  if(!f){toast("找不到這個檔案（可能已被刪除或移動）","error");return}
  state.libDetail={type:"file",path};
  await renderLibrary();
}
function closeLibDetail(){
  state.libDetail=null;
  guard(renderLibrary());
}
function libDetailStep(dir){
  const d=state.libDetail;if(!d)return;
  if(d.type==="db"){
    const names=state.libDbs.map(x=>x.name);
    const i=names.indexOf(d.name),j=i+dir;
    if(j<0||j>=names.length)return;
    state.libDetail={type:"db",name:names[j]};state.dbName=names[j];
    guard(renderLibrary());return;
  }
  const list=libSiblings(d.path);
  const i=list.findIndex(f=>f.path===d.path),j=i+dir;
  if(j<0||j>=list.length)return;
  state.libDetail={type:"file",path:list[j].path};
  guard(renderLibrary());
}
function libDetailHeadHtml(title,badge,idx,total){
  const en=lang()==="en";
  return `<div class="lib-detail-head">
    <button class="lib-detail-back" id="libDetailBack">${icon("chevL",16)}${esc(libSectionLabel(state.libSection))}</button>
    <div class="lib-detail-title"><h1 title="${esc(title)}">${esc(title)}</h1>
      <span class="lib-detail-badge">${esc(badge)}</span></div>
    ${total>1?`<span class="lib-detail-pos">${idx+1} / ${total}</span>`:""}
    ${total>1?`<span class="lib-detail-nav">
      <button id="libDetailPrev" aria-label="${en?"Previous item":"上一個"}" title="${en?"Previous (←)":"上一個（←）"}" ${idx<=0?"disabled":""}>${icon("chevL",17)}</button>
      <button id="libDetailNext" aria-label="${en?"Next item":"下一個"}" title="${en?"Next (→)":"下一個（→）"}" ${idx>=total-1?"disabled":""}>${icon("chevR",17)}</button>
    </span>`:""}
    <button class="icon-btn" data-libclose aria-label="${en?"Close detail":"關閉詳情"}">${icon("x",17)}</button>
  </div>`;
}
function wireLibDetailHead(){
  const back=$("#libDetailBack");if(back)back.onclick=closeLibDetail;
  const prev=$("#libDetailPrev");if(prev)prev.onclick=()=>libDetailStep(-1);
  const next=$("#libDetailNext");if(next)next.onclick=()=>libDetailStep(1);
  $("#libMain").scrollTop=0;
}
function libInfoCardHtml(rows){
  return `<div class="lib-info-card"><h3>資訊</h3>`+rows.map(([k,v,extra])=>
    `<div class="lib-info-row"><span class="k">${esc(k)}</span><span class="v${k==="路徑"?" mono":""}">${v}</span>${extra||""}</div>`).join("")+"</div>";
}
function libPathHtml(p){return esc(p).replaceAll("/","/<wbr>")}
function libCopyBtn(text){
  return `<button class="lib-copy-btn" data-libcopy="${esc(text)}">${icon("copy",13)}複製</button>`;
}
function wireLibCopy(){
  $$("#libMain [data-libcopy]").forEach(b=>b.onclick=async()=>{
    try{await writeClipboard(b.dataset.libcopy);toast("路徑已複製")}
    catch(_){toast("複製失敗，請手動選取路徑","error")}});
}
function bindLibDetailActions(path,f,reload){
  const on=(id,fn)=>{const el=$(id);if(el)el.onclick=()=>guard(fn())};
  on("#libActOpen",async()=>{
    const win=openExternal("about:blank","_blank");
    try{
      const r=await post("/api/spaces/open-link",{path});
      if(win)setWinHref(win,r.url);else openExternal(r.url,"_blank");
    }catch(e){if(win)win.close();toast(e.message,"error")}
  });
  on("#libActDiscuss",async()=>{newChat("討論檔案",`我們來討論這個檔案：${path}`)});
  on("#libActPin",async()=>{
    await post("/api/spaces/pin",{path,pinned:!f.pinned});
    toast(f.pinned?"已取消釘選":"已釘選");await reload()});
  on("#libActRename",async()=>{
    const name=await promptDialog(t("rename"),"新名稱",f.name);if(!name||name===f.name)return;
    const r=await post("/api/v12/library/rename",{path,newName:name});
    toast(r.message);
    state.libDetail={type:"file",path:r.path||path};await reload()});
  on("#libActUnzip",async()=>{
    const r=await post("/api/v12/library/unzip",{path});
    toast(r.message);state.libDetail=null;await reload()});
  on("#libActFrames",async()=>{
    const r=await post("/api/v12/media/video-frames",{path,count:6});
    toast(r.message);await reload()});
  on("#libActDownload",async()=>{navigate(spaceUrl(path,true))});
  on("#libActCustomizeSpace",async()=>{
    const form=await formDialog("自訂 Space",[
      {name:"title",label:"標題（留空不改）"},
      {name:"subtitle",label:"副標題（留空不改）"},
      {name:"accent",label:"主色 #rrggbb（留空不改）",placeholder:"#6d5cff"},
    ],"套用","也可以直接在對話裡請喵斯修改。");
    if(!form)return;
    const payload={path};
    if(form.title.trim())payload.title=form.title.trim();
    if(form.subtitle.trim())payload.subtitle=form.subtitle.trim();
    if(form.accent.trim())payload.accent=form.accent.trim();
    const r=await post("/api/v20/spaces/customize",payload);
    toast(r.message);guard(renderLibrary());
  });
  on("#libActShareSpace",async()=>{
    const include=await choiceDialog("分享這個 Space？",
      "只分享版面與設定，不含你的資料；或連目前資料一起打包。兩者匯出前都會掃描密鑰。按取消不會匯出任何檔案。",
      [{label:"只分享版面（不含資料）",value:false,primary:true},{label:"含資料分享",value:true}]);
    if(include===null)return;
    const r=await post("/api/v20/spaces/export",{path,includeRecords:include});
    downloadJson("meowse-space-"+(r.package.name||"space")+".json",r.package);
    toast(r.message+"。也可到設定＞分享與範本傳給對方助理。");
  });
  on("#libActDelete",async()=>{
    if(await confirmDialog("刪除檔案？",`「${f.name}」將移入回收桶，可還原。`,"刪除")){
      await del("/api/spaces/file?path="+encodeURIComponent(path));
      toast("已移入回收桶");state.libDetail=null;await reload()}});
}
/*P5*/
async function libPreviewText(ctx,box,sourceOnly){
  const {path,f,seq,reload}=ctx;
    const r=await fetchRaw(spaceUrl(path));
    if(!r.ok)throw new Error("讀取失敗（HTTP "+r.status+"）");
    const text=await r.text();
    if(seq!==state.libDetailSeq)return true;
    const truncated=text.length>60000;
    const shown=truncated?text.slice(0,60000):text;
    setHtml(box,`<pre class="code-view">${esc(shown)}</pre>`+
      `<div class="lib-preview-cap"><span class="grow">${truncated?"內容較長，僅顯示前 60,000 字 · ":""}${fmtBytes(f.size)}</span>
       ${sourceOnly?'<button class="lib-copy-btn" id="libBackPreview">回到預覽</button>':""}</div>
       <div id="libEditBox"></div>`);
    const bp=$("#libBackPreview");
    if(bp)bp.onclick=()=>guard(libDetailPreview(ctx));
    const eb=$("#libActEdit");
    if(eb)eb.onclick=()=>{
      const editBox=$("#libEditBox");if(!editBox)return;
      setHtml(editBox,`<div class="lib-preview-pad" style="border-top:1px solid var(--border)">
        <textarea class="code" id="libEditText" aria-label="編輯內容">${esc(text)}</textarea>
        <div class="row" style="margin-top:8px">
          <button class="btn primary" id="libSaveBtn">儲存（留版本快照）</button>
          <button class="btn" id="libEditCancel">取消</button></div></div>`);
      editBox.scrollIntoView({behavior:"smooth",block:"nearest"});
      $("#libEditCancel").onclick=()=>{setHtml(editBox,"")};
      $("#libSaveBtn").onclick=()=>guard((async()=>{
        await post("/api/spaces/file",{path,content:$("#libEditText").value});
        toast("已儲存");await reload()})());
    };
  return false;
}
function wireLibEditToSource(ctx,box){
  /* 編輯先切原始碼再開既有編輯器 */
  const eb=$("#libActEdit");if(!eb)return;
  eb.onclick=()=>guard((async()=>{
    await libPreviewText(ctx,box,true);
    const b2=$("#libActEdit");if(b2)b2.click();
  })());
}
async function libDetailPreview(ctx){
  const {path,f,seq,isImg,isVid,isAudio,isSpace,isHtml,isMd,isPdf,isCsv,isText,reload}=ctx;
  // 主預覽（依類型分流；失敗誠實顯示原因＋下載）
  const box=$("#libPreviewBox");
  const failHtml=(title,reason)=>`<div class="lib-preview-fail">
      <div class="big">${icon(isImg?"image":isVid?"video":isAudio?"music":isSpace?"globe":"file",30)}</div>
      <strong>${esc(title)}</strong><div>${esc(reason)}</div>
      <div class="row"><a class="btn" href="${spaceUrl(path,true)}">${icon("download",15)}下載檔案</a>
      <button class="btn" id="libPreviewRetry">重試預覽</button></div></div>`;
  const setFail=(title,reason)=>{
    if(seq!==state.libDetailSeq||!box.isConnected)return;
    setHtml(box,failHtml(title,reason));
    const r=$("#libPreviewRetry");if(r)r.onclick=()=>guard(renderLibrary());
  };
  try{
    if(isImg){
      setHtml(box,`<div class="lib-preview-media"><img id="libPreviewImg" src="${spaceUrl(path)}" alt="${esc(f.name)}"></div>
        <div class="lib-preview-cap"><span class="grow" id="libImgMeta">載入中…</span>
        <button class="lib-copy-btn" id="libImgZoom">實際大小</button></div>`);
      const img=$("#libPreviewImg");
      img.onload=()=>{const m=$("#libImgMeta");
        if(m)m.textContent=`${img.naturalWidth} × ${img.naturalHeight} px · ${fmtBytes(f.size)}`;
        if(img.naturalHeight>img.clientHeight+4)img.classList.add("zoomable")};
      img.onerror=()=>setFail("圖片載入失敗","檔案可能已損壞或被移動，下載後用其他程式開啟看看。");
      const toggle=()=>{img.classList.toggle("actual");
        $("#libImgZoom").textContent=img.classList.contains("actual")?"符合視窗":"實際大小"};
      img.onclick=toggle;$("#libImgZoom").onclick=toggle;
    }else if(isVid){
      setHtml(box,`<div class="lib-preview-media"><video id="libPreviewVideo" src="${spaceUrl(path)}" controls preload="metadata" playsinline></video></div>
        <div class="lib-preview-cap"><span class="grow" id="libVidMeta">載入中…</span></div>`);
      const v=$("#libPreviewVideo");
      v.onloadedmetadata=()=>{const m=$("#libVidMeta");if(!m)return;
        const s=Math.round(v.duration||0);
        m.textContent=`${v.videoWidth} × ${v.videoHeight} · ${Math.floor(s/60)}:${String(s%60).padStart(2,"0")} · ${fmtBytes(f.size)}`};
      v.onerror=()=>setFail("影片無法播放","瀏覽器不支援這個編碼或檔案已損壞，下載後用播放器開啟。");
    }else if(isAudio){
      setHtml(box,`<div class="lib-preview-media"><audio src="${spaceUrl(path)}" controls preload="metadata"></audio></div>
        <div class="lib-preview-cap"><span class="grow">${esc(f.name)} · ${fmtBytes(f.size)}</span></div>`);
      const a=box.querySelector("audio");
      a.onerror=()=>setFail("音檔無法播放","瀏覽器不支援這個格式或檔案已損壞，下載後用播放器開啟。");
    }else if(isSpace){
      setHtml(box,`<iframe id="spaceFrame" class="lib-preview-frame" data-space-path="${esc(path)}"
        sandbox="allow-scripts" title="${esc(f.name)}"></iframe>
        <div class="lib-preview-cap"><span class="grow">Space · 變更會自動保存</span>
        <button class="lib-copy-btn" id="libSpaceReload">重新載入</button></div>`);
      /* v0.20.1 預覽走受限連結，主 token 不進 Space 的 location */
      const loadFrame=async()=>{
        const fr=$("#spaceFrame");if(!fr)return;
        try{const r=await post("/api/spaces/open-link",{path});fr.src=r.url}
        catch(e){setFail("Space 載入失敗",e.message)}
      };
      $("#libSpaceReload").onclick=()=>guard(loadFrame());
      guard(loadFrame());
      guard(loadSpaceInfo(path,seq));
    }else if(isHtml){
      /* v0.24.8 HTML 沙箱預覽：不執行 script、相對資源走目錄範圍連結 */
      setHtml(box,`<iframe id="libHtmlFrame" class="lib-preview-frame" sandbox=""
        referrerpolicy="no-referrer" title="${esc(f.name)}"></iframe>
        <div class="lib-preview-cap"><span class="grow">沙箱預覽（不執行 script）· 外部圖片不自動載入 · 需要互動請用「開啟」新分頁（仍沙箱隔離，頁面自己的儲存不會保存）</span>
        <button class="lib-copy-btn" id="libShowSource">原始碼</button>
        <button class="lib-copy-btn" id="libHtmlReload">重新載入</button></div>
        <div id="libEditBox"></div>`);
      const loadFrame=async()=>{
        const fr=$("#libHtmlFrame");if(!fr)return;
        try{const r=await post("/api/spaces/open-link",{path});fr.src=r.url}
        catch(e){setFail("HTML 載入失敗",e.message)}
      };
      $("#libHtmlReload").onclick=()=>guard(loadFrame());
      $("#libShowSource").onclick=()=>guard(libPreviewText(ctx,box,true));
      wireLibEditToSource(ctx,box);
      guard(loadFrame());
    }else if(isMd){
      /* v0.24.8 Markdown+Mermaid 預覽：renderer 懶載入、相對圖片同目錄解析 */
      const r=await fetchRaw(spaceUrl(path));
      if(!r.ok)throw new Error("讀取失敗（HTTP "+r.status+"）");
      const text=await r.text();
      if(seq!==state.libDetailSeq)return true;
      let base="";
      try{const link=await post("/api/spaces/open-link",{path});
        base=link.url.slice(0,link.url.lastIndexOf("/")+1)}catch(_){}
      await loadScript("/assets/library-preview.js");
      if(seq!==state.libDetailSeq)return true;
      const truncated=text.length>200000;
      setHtml(box,`<div class="md-view body">${libMdHtml(truncated?text.slice(0,200000):text,base)}</div>
        <div class="lib-preview-cap"><span class="grow">${truncated?"內容較長，僅顯示前 200,000 字 · ":""}${fmtBytes(f.size)}</span>
        <button class="lib-copy-btn" id="libShowSource">原始碼</button></div>
        <div id="libEditBox"></div>`);
      $("#libShowSource").onclick=()=>guard(libPreviewText(ctx,box,true));
      wireLibEditToSource(ctx,box);
    }else if(isPdf){
      setHtml(box,`<iframe class="lib-preview-frame" src="${spaceUrl(path)}" title="${esc(f.name)}"></iframe>
        <div class="lib-preview-cap"><span class="grow">PDF · ${fmtBytes(f.size)}</span></div>`);
    }else if(isCsv){
      const r=await post("/api/v12/library/preview",{path});
      if(seq!==state.libDetailSeq)return true;
      if(r.kind==="csv"&&r.rows){
        setHtml(box,`<div class="table-scroll"><table class="md-table">${r.rows.map((row,i)=>
          `<tr>${row.map(c=>i===0?`<th>${esc(c)}</th>`:`<td>${esc(c)}</td>`).join("")}</tr>`).join("")}</table></div>
          <div class="lib-preview-cap"><span class="grow">${esc(r.message||"CSV 預覽")}</span></div>`);
      }else setFail("CSV 預覽失敗",r.message||"無法解析這個 CSV。");
    }else if(isText){
      if(await libPreviewText(ctx,box))return true;
    }else{
      setHtml(box,`<div class="lib-preview-fail">
        <div class="big">${icon("file",30)}</div>
        <strong>${esc(libTypeLabel(f))} 檔案無法內嵌預覽</strong>
        <div>這個格式（${esc((f.kind||"未知").toUpperCase())}）瀏覽器無法直接顯示。下載後用對應程式開啟，或在對話中請喵斯讀取內容。</div>
        <div class="row"><a class="btn primary" href="${spaceUrl(path,true)}">${icon("download",15)}下載檔案</a>
        <button class="btn" id="libFailDiscuss">${icon("chat",15)}在對話中討論</button></div></div>`);
      const fd=$("#libFailDiscuss");
      if(fd)fd.onclick=()=>guard(newChat("討論檔案",`我們來討論這個檔案：${path}`));
    }
  }catch(e){
    setFail("預覽失敗",e.message||String(e));
  }
  return false;
}
async function renderLibDetail(){
  renderLibSide();
  if(state.libDetail.type==="db"){await renderDbDetailPage(state.libDetail.name);return}
  const path=state.libDetail.path;
  const f=state.spaces.find(x=>x.path===path);
  if(!f){state.libDetail=null;await renderLibrary();return}
  const seq=++state.libDetailSeq;
  const en=lang()==="en";
  const siblings=libSiblings(path);
  const idx=siblings.findIndex(x=>x.path===path);
  const isSpace=path.startsWith("workspace/spaces/")&&["html","htm"].includes(f.kind);
  const isImg=LIB_IMG_KINDS.includes(f.kind);
  const isAudio=LIB_AUDIO_KINDS.includes(f.kind)||(f.kind==="webm"&&path.includes("/voice/"));
  const isVid=LIB_VID_KINDS.includes(f.kind)&&!isAudio;
  const isPdf=f.kind==="pdf";
  const isCsv=f.kind==="csv";
  const isHtml=!isSpace&&["html","htm"].includes(f.kind);
  const isMd=["md","markdown"].includes(f.kind);
  const isText=LIB_TEXT_KINDS.includes(f.kind)&&!isSpace&&!isCsv&&!isHtml&&!isMd;
  const previewable=isSpace||isHtml||isMd||isImg||isVid||isAudio||isPdf||isCsv||isText;
  const editable=(isText||isHtml||isMd)&&!f.system&&(path.startsWith("workspace/spaces/")||path.startsWith("workspace/library/"));
  const canRename=!f.system&&(path.startsWith("workspace/library/")||path.startsWith("workspace/spaces/"));
  const canDelete=!f.system;
  const act=(id,ic,label,cls)=>`<button class="btn ${cls||""}" id="${id}">${icon(ic,15)}${label}</button>`;
  setHtml($("#libMain"),
    libDetailHeadHtml(f.name,libTypeLabel(f),Math.max(idx,0),siblings.length)+
    `<div class="lib-detail-actions">
      ${previewable?act("libActOpen","external",en?"Open":"開啟"):""}
      ${act("libActDiscuss","chat",en?"Discuss in chat":"在對話中討論")}
      ${editable?act("libActEdit","edit",en?"Edit":"編輯"):""}
      ${act("libActPin","pin",f.pinned?(en?"Unpin":"取消釘選"):(en?"Pin":"釘選"))}
      ${canRename?act("libActRename","edit",en?"Rename":"重新命名"):""}
      ${path.toLowerCase().endsWith(".zip")?act("libActUnzip","file",t("unzip")):""}
      ${isVid?act("libActFrames","image","影片抽幀"):""}
      ${isSpace?act("libActShareSpace","external","分享 Space"):""}
      ${isSpace?act("libActCustomizeSpace","edit","自訂標題/顏色"):""}
      ${act("libActDownload","download",en?"Download":"下載")}
      <span class="spacer"></span>
      ${canDelete?act("libActDelete","trash",en?"Delete":"刪除","danger"):""}
    </div>
    <div class="lib-detail-body">
      <div class="lib-preview" id="libPreviewBox"><div class="lib-preview-pad">${skeleton()}</div></div>
      <aside class="lib-info">
        ${libInfoCardHtml([
          ["類型",esc(libTypeLabel(f))+(f.system?" · 系統檔案（唯讀）":"")],
          ["大小",esc(fmtBytes(f.size))],
          ["修改時間",esc(f.mtime?fmtTime(f.mtime):"—")],
          ["釘選",f.pinned?"已釘選":"未釘選"],
          ["路徑",libPathHtml(path),libCopyBtn(path)],
        ])}
        <div id="libSpaceInfo"></div>
        <div class="lib-info-card"><h3>版本歷史</h3><div id="libVersions"><span class="muted">載入中…</span></div></div>
      </aside>
    </div>`);
  wireLibDetailHead();wireLibCopy();
  const reload=async()=>{state.spaces=await get("/api/spaces");await renderLibrary()};
  bindLibDetailActions(path,f,reload);
  if(await libDetailPreview({path,f,seq,isImg,isVid,isAudio,isSpace,isHtml,isMd,isPdf,isCsv,isText,reload}))return;
  // 版本歷史（可還原；還原前確認）
  guard((async()=>{
    const versions=await get("/api/spaces/versions?path="+encodeURIComponent(path));
    if(seq!==state.libDetailSeq)return;
    const el=$("#libVersions");if(!el)return;
    setHtml(el,versions.length?versions.map(v=>`<div class="lib-version-row">
        <span class="grow">${fmtTime(+v.version)}<br><span class="muted small">${fmtBytes(v.size)}${v.hasDb?" · 含資料庫":""}</span></span>
        <button class="btn" data-libvrestore="${esc(v.version)}">還原</button></div>`).join("")
      :'<span class="muted">尚無版本快照（編輯儲存時自動留版）</span>');
    $$("#libVersions [data-libvrestore]").forEach(b=>b.onclick=()=>guard((async()=>{
      if(!await confirmDialog("還原這個版本？","目前內容會被該版本取代（還原前也會留一份快照）。","還原"))return;
      await post("/api/spaces/restore",{path,version:b.dataset.libvrestore});
      toast("已還原版本");await reload()})()));
  })());
}
async function loadSpaceInfo(path,seq){
  // Space 專屬概覽：資料層 tables/records 筆數、actions、bridge 狀態
  const el=$("#libSpaceInfo");if(!el)return;
  let info=null,stateKeys=null;
  try{info=await get("/api/spaces/data?path="+encodeURIComponent(path))}catch(_){}
  try{const s=await get("/api/spaces/state?path="+encodeURIComponent(path));
    stateKeys=Object.keys(s.state||{}).length}catch(_){}
  if(seq!==state.libDetailSeq||!el.isConnected)return;
  if(!info||!info.hasData){
    setHtml(el,`<div class="lib-info-card"><h3>Space 資料</h3>
      <div class="muted">尚無結構化資料層${stateKeys!=null?` · bridge 狀態 ${stateKeys} 個鍵`:""}。
      在對話中請喵斯用 meowse_space_data_define 加上資料表與 actions。</div></div>`);
    return;
  }
  const tables=info.tables||[],actions=info.actions||[];
  setHtml(el,`<div class="lib-info-card"><h3>Space 資料</h3>
    ${tables.length?tables.map(t=>`<div class="lib-space-table">
      <span class="grow"><strong>${esc(t.name)}</strong><br>
      <span class="muted small">${(t.columns||[]).map(c=>esc(c.name)).join(" · ")}</span></span>
      <span class="pill">${fmtNum(t.rowCount)} 筆</span></div>`).join("")
      :'<div class="muted">尚無資料表</div>'}
    ${actions.length?`<div style="margin-top:12px"><div class="muted small" style="margin-bottom:6px">Actions</div>
      ${actions.map(a=>`<span class="lib-action-chip">${esc(a.name)}<span class="kind">${esc(a.kind)}</span></span>`).join("")}</div>`:""}
    <div class="lib-info-row" style="margin-top:6px"><span class="k">狀態</span>
      <span class="v">${stateKeys!=null?`bridge 狀態 ${stateKeys} 個鍵`:"—"}</span></div>
    <div class="lib-info-row"><span class="k">資料庫</span>
      <span class="v mono">${libPathHtml(info.dbPath||"")}</span>${info.dbPath?libCopyBtn(info.dbPath):""}</div>
  </div>`);
  wireLibCopy();
}
/* Space state bridge：sandbox iframe（origin null）只能 postMessage；
   parent 驗證 event.source 是目前開啟的 space iframe，路徑以 parent
   記錄為準（不信任訊息內任何 path），再轉發 state API 並回覆結果。 */
fxOn(window,"message",async e=>{
  const frame=$("#spaceFrame");
  if(!frame||e.source!==frame.contentWindow)return;
  const d=e.data||{};
  const path=frame.dataset.spacePath;
  if(d.meowse==="space-action"&&d.id&&d.action){
    const replyA=(ok,extra)=>frame.contentWindow.postMessage(
      {meowse:"space-action-result",id:d.id,ok,...extra},"*");
    try{
      const r=await post("/api/spaces/action",{path,action:d.action,params:d.params||{}});
      replyA(true,{result:r.result});
    }catch(err){replyA(false,{error:err.message||String(err)})}
    return;
  }
  if(d.meowse!=="space-state"||!d.id||!["get","set"].includes(d.op))return;
  const reply=(ok,extra)=>frame.contentWindow.postMessage(
    {meowse:"space-state-result",id:d.id,ok,...extra},"*");
  try{
    if(d.op==="get"){
      const r=await get("/api/spaces/state?path="+encodeURIComponent(path));
      reply(true,{state:r.state||{}});
    }else{
      await put("/api/spaces/state",{path,state:d.state||{}});
      reply(true,{});
    }
  }catch(err){reply(false,{error:err.message||String(err)})}
});
