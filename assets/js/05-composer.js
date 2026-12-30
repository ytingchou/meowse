async function stopStreaming(){await post(`/api/chats/${state.chatId}/abort`,{});clearStreamBubble();scrollFollowSettled();setRunning(false);renderQueue(null);markListRunning(state.chatId,false);guard(loadChats());toast("已停止")}
let draftTimer=null;
function draftKey(){return "meowse-draft-"+state.chatId}
function scheduleDraftSave(){clearTimeout(draftTimer);draftTimer=later(saveDraftNow,600)}
function saveDraftNow(){
  if(!state.chatId)return;
  try{store.set(draftKey(),input.value)}catch(e){}
  put(`/api/chats/${state.chatId}/draft`,{draft:input.value,tabId:state.tabId}).catch(()=>{});
}
function restoreDraft(){
  const local=(()=>{try{return store.get(draftKey())}catch(e){return null}})();
  input.value=local!==null?local:(state.chat&&state.chat.draft)||"";autoGrow();
}
function renderAttachments(){
  const bar=$("#attachBar");
  bar.style.display=state.attachments.length?"flex":"none";
  setHtml(bar,state.attachments.map((a,i)=>`<span class="attach-chip">
    ${a.kind==="image"?`<img src="data:${a.mimeType};base64,${a.data}" alt="">`:icon("file",16)}
    ${esc(a.name)}<button data-rmatt="${i}">✕</button></span>`).join(""));
  $$("#attachBar [data-rmatt]").forEach(b=>b.onclick=()=>{state.attachments.splice(+b.dataset.rmatt,1);renderAttachments();saveChatUi()});
  setRunning(state.running);
}
function addFiles(files){
  for(const f of files){
    if(f.size>12*1024*1024){toast(`「${f.name}」超過 12MB 上限`,"error");continue}
    // v0.9 一律二進位 base64 上傳（readAsText 會損壞 PDF/zip/xlsx）
    const reader=new FileReader();
    reader.onload=()=>{state.attachments.push({
      kind:f.type.startsWith("image/")?"image":"file",
      name:f.name,mimeType:f.type||"application/octet-stream",
      data:String(reader.result).split(",")[1]||""});renderAttachments();saveChatUi()};
    reader.onerror=()=>toast(`讀取「${f.name}」失敗`,"error");
    reader.readAsDataURL(f);
  }
}
setHtml($("#attachBtn"),icon("plus"));
$("#attachBtn").onclick=e=>{e.stopPropagation();
  if(openMenuEl){closeMenu();return}
  const r=e.currentTarget.getBoundingClientRect();
  showMenu(r.left,r.top-150,[
    {label:"附加檔案／圖片",icon:"file",fn:()=>$("#fileInput").click()},
    {label:"語音訊息（最長 2 分鐘）",icon:"mic",fn:recordVoice},
    {label:"產生圖片…",icon:"image",fn:async()=>{
      const promptText=await promptDialog("產生圖片","圖片描述","",{textarea:true,rows:3,placeholder:"例如：一隻戴墨鏡的橘貓，扁平插畫",okLabel:"產生"});
      if(!promptText)return;
      try{const r=await post("/api/v12/media/image",{prompt:promptText,chatId:state.chatId||""});
        toast(r.message);guard(loadLibrary())}
      catch(e){toast(e.message,"error");
        input.value="產生圖片："+promptText;input.focus();autoGrow()}
      if(false){input.value="產生圖片：";input.focus();autoGrow();
      toast("圖片生成取決於你的模型服務是否提供圖片模型")}}},
    {label:"派子代理做這件事",icon:"chat",fn:async()=>{
      const t=input.value.trim();if(!t)return toast("先輸入任務","error");
      await post("/api/subagents",{task:t,chatId:state.chatId});input.value="";autoGrow();
      toast("已在背景處理，結果會出現在「活動」");openStatusPanel("activity");}},
  ]);
};
fxOn($("#fileInput"),"change",e=>{addFiles([...e.target.files]);e.target.value=""});
fxOn(document,"paste",e=>{
  const files=[...(e.clipboardData||{}).files||[]];
  if(files.length&&state.view==="chat")addFiles(files);
});
fxOn(document,"dragover",e=>e.preventDefault());
fxOn(document,"drop",e=>{e.preventDefault();
  if(state.view==="chat")addFiles([...e.dataTransfer.files])});
/* dictation + voice message */
setHtml($("#micBtn"),icon("mic"));
$("#micBtn").onclick=()=>{
  const SR=window.SpeechRecognition||window.webkitSpeechRecognition;
  if(!SR)return toast("此瀏覽器不支援聽寫，請用系統聽寫","error");
  const rec=new SR();rec.lang="zh-TW";rec.interimResults=true;rec.continuous=true;
  $("#micBtn").style.color="var(--danger)";
  toast("聽寫中…插入游標處（不覆寫既有文字），再按麥克風停止");
  // v0.9 聽寫不覆寫：記住起始文字與游標，interim 只替換插入段
  const base=input.value;
  const selStart=input.selectionStart??base.length;
  const selEnd=input.selectionEnd??selStart;
  let finalText="";
  const insertDictation=(existing,start,end,transcript)=>{
    const t=transcript.trim();if(!t)return[existing,start];
    const before=existing.slice(0,start),after=existing.slice(end);
    let ins=t;
    if(before&&!/\s$/.test(before))ins=" "+ins;
    if(after&&!/^\s/.test(after))ins=ins+" ";
    return[before+ins+after,before.length+ins.length];
  };
  rec.onresult=e=>{
    let interim="";
    for(let i=e.resultIndex;i<e.results.length;i++){
      if(e.results[i].isFinal)finalText+=e.results[i][0].transcript;
      else interim+=e.results[i][0].transcript;
    }
    const [value,cursor]=insertDictation(base,selStart,selEnd,finalText+interim);
    input.value=value;input.setSelectionRange(cursor,cursor);autoGrow();
    scheduleDraftSave();
  };
  if(state.dictationRec){state.dictationRec.stop();state.dictationRec=null;
    $("#micBtn").style.color="";return}
  state.dictationRec=rec;
  rec.onend=()=>{if(state.dictationRec===rec)state.dictationRec=null;
    $("#micBtn").style.color="";input.focus()};
  rec.onerror=()=>{state.dictationRec=null;$("#micBtn").style.color="";
    toast("聽寫失敗（離線或未授權麥克風）；已輸入文字保留不覆寫","error")};
  rec.start();
};
const VOICE_MAX_SEC=120;
async function recordVoice(){
  // v0.9 手動開始/停止（上限 120 秒）；v0.11 錄音同步瀏覽器聽寫，
  // 伺服器端有 whisper 時離線轉錄覆蓋（優先序見後端）
  if(state.voiceRec&&state.voiceRec.state!=="inactive"){
    state.voiceRec.stop();return;
  }
  if(!mediaDevices()||!window.MediaRecorder)return toast("這個瀏覽器不支援錄音，換 Chrome／Edge 再試","error");
  try{
    const stream=await mediaDevices().getUserMedia({audio:true});
    const recChatId=state.chatId||"";
    const rec=new MediaRecorder(stream);const chunks=[];
    const startedAt=Date.now();
    state.voiceRec=rec;
    // 同步聽寫（瀏覽器支援才跑；失敗不影響錄音本身）
    let browserTranscript="";
    const SR=window.SpeechRecognition||window.webkitSpeechRecognition;
    let dictRec=null;
    if(SR){
      try{
        dictRec=new SR();dictRec.lang="zh-TW";dictRec.interimResults=false;dictRec.continuous=true;
        dictRec.onresult=e=>{
          for(let i=e.resultIndex;i<e.results.length;i++){
            if(e.results[i].isFinal)browserTranscript+=e.results[i][0].transcript;
          }
        };
        dictRec.onerror=()=>{};
        dictRec.start();
      }catch(e){dictRec=null}
    }
    const timer=every(()=>{
      const sec=Math.floor((Date.now()-startedAt)/1000);
      toast(`錄音中 ${sec} 秒（上限 ${VOICE_MAX_SEC} 秒）…再按「語音訊息」停止`);
      if(sec>=VOICE_MAX_SEC&&rec.state!=="inactive")rec.stop();
    },1000);
    rec.ondataavailable=e=>chunks.push(e.data);
    rec.onstop=()=>{clearInterval(timer);state.voiceRec=null;
      if(dictRec){try{dictRec.stop()}catch(e){}}
      stream.getTracks().forEach(t=>t.stop());
      const durationMs=Date.now()-startedAt;
      const blob=new Blob(chunks,{type:rec.mimeType});
      const reader=new FileReader();
      reader.onload=async()=>{
        try{
          const r=await post("/api/voice",{chatId:recChatId,name:"語音訊息",
            mimeType:rec.mimeType||"audio/webm",durationMs,browserTranscript,
            data:String(reader.result).split(",")[1]||""});
          toast("語音已存入 Library（"+(r.transcriptStatus||"未轉錄")+"）");
          if(recChatId&&recChatId===state.chatId)guard(openChat(state.chatId));
        }catch(e){toast("語音上傳失敗："+e.message,"error")}};
      reader.readAsDataURL(blob)};
    rec.start();
    toast(`開始錄音（上限 ${VOICE_MAX_SEC} 秒${dictRec?"，同步聽寫中":""}）…再按「語音訊息」停止`);
  }catch(e){toast("麥克風被擋住了，到瀏覽器網址列旁的權限設定開啟後再試","error")}
}
async function sendFromInput(behaviorOverride){
  const text=input.value.trim();
  if(!text&&!state.attachments.length)return;
  input.value="";autoGrow();
  try{store.remove(draftKey())}catch(e){}
  await sendText(text,behaviorOverride);
}
async function sendText(text,behaviorOverride){
  try{if(!state.chatId)await ensureChat()}
  catch(e){restoreFailedSend(text,[],null);showInlineError(e.message||String(e));return}
  if(text)state.lastSentText=text;
  /* 執行中 Enter=steer 插話、Alt+Enter=followUp 排隊（做完目前這輪再處理） */
  const wasRunning=state.running;
  const behavior=wasRunning?(behaviorOverride==="followUp"?"followUp":"steer"):"prompt";
  const images=state.attachments.filter(a=>a.kind==="image")
    .map(a=>({name:a.name,data:a.data,mimeType:a.mimeType}));
  const files=state.attachments.filter(a=>a.kind==="file")
    .map(a=>({name:a.name,mimeType:a.mimeType,data:a.data}));
  const sentAttachments=state.attachments.slice();
  const sentReply=state.replyTo;
  state.attachments=[];renderAttachments();
  const body={text,mode:$("#modeSelect").value,behavior,images,files};
  if(state.replyTo){body.replyTo=state.replyTo.id;body.replyQuote=state.replyTo.quote;
    state.replyTo=null;$("#replyBar").style.display="none"}
  const tmpId="tmp"+Date.now()+"-"+Math.random().toString(36).slice(2,7);
  /* v0.22 冪等送出：clientMsgId 隨請求送出，斷線重送同鍵後端去重；
     pendingSend 落 localStorage，重整後可確認是否已送達、不重複送 */
  body.clientMsgId=tmpId;body.tabId=state.tabId;
  try{store.set("meowse-pending-send",
    JSON.stringify({chatId:state.chatId,text,clientMsgId:tmpId,ts:Date.now()}))}catch(e){}
  state.firstUnreadId="";
  /* v0.24.7 送出即恢復跟隨捲到最新（關閉時不捲、按鈕提示） */
  scrollFollowSend();
  /* v0.24.9 樂觀訊息帶 clientId：renderMessages 當下 pending 判定
     才認得這則已在對話，不誤跳「上次送出未確認」殘留在頂部 */
  if(state.chat){state.chat.messages.push({id:tmpId,clientId:tmpId,role:"user",
    text:(behavior==="steer"?"↪ 插話：":behavior==="followUp"?"⏭ 排隊：":"")+text,steps:[],ts:Date.now(),reactions:[],
    replyQuote:body.replyQuote||""});renderMessages()}
  setRunning(true);paintStream();
  try{await post(`/api/chats/${state.chatId}/messages`,body);
    clearPendingSend(tmpId);
    saveChatUi();}
  catch(e){
    /* v0.19.2 樂觀訊息失敗自動回滾：移除暫時泡泡、還原輸入/附件/引用，可直接重試。
       插話/排隊送出失敗時原本那輪還在跑，不可清掉處理中狀態與串流文字；
       伺服器有回應（HTTP 錯誤）代表確定沒接受，清掉 pending-send 避免
       之後跳「上次送出未確認」跟已回滾的輸入框互相矛盾（斷線才保留）。 */
    if(e.status)clearPendingSend(tmpId);
    if(!wasRunning){clearStreamBubble();setRunning(false)}
    if(state.chat)state.chat.messages=state.chat.messages.filter(m=>m.id!==tmpId);
    renderMessages();if(wasRunning)paintStream();
    restoreFailedSend(text,sentAttachments,sentReply);
    showInlineError(e.message||String(e));
  }
  guard(loadChats());
}
function restoreFailedSend(text,attachments,replyTo){
  if(text&&!input.value.trim())input.value=text;
  else if(text)input.value=text+"\n"+input.value;
  if(attachments&&attachments.length&&!state.attachments.length){
    state.attachments=attachments;renderAttachments();
  }
  if(replyTo&&!state.replyTo){
    state.replyTo=replyTo;
    const bar=$("#replyBar");bar.style.display="flex";
    setHtml(bar,`<span class="grow">引用：${esc(String(replyTo.quote||"").slice(0,80))}</span>
      <button class="btn" id="replyCancel">取消引用</button>`);
    const rc=$("#replyCancel");if(rc)rc.onclick=()=>{state.replyTo=null;bar.style.display="none"};
  }
  autoGrow();setRunning(state.running);scheduleDraftSave();
}
/* v0.14 錯誤誠實呈現：inline 錯誤卡＋重試上一則（不只 toast 消失） */
function showInlineError(message){
  const id="err"+Date.now();
  insertHtml($("#msgWrap"),"beforeend",
    `<div class="err-card" id="${id}" role="alert">
       <strong>這一輪沒有完成</strong>
       <div class="muted small">訊息已還原到輸入框，沒有送出。</div>
       <div class="muted small" style="margin:4px 0 8px">${esc(message)}</div>
       <div class="row">
         ${state.lastSentText?`<button class="btn primary" data-retry>重試上一則</button>`:""}
         <button class="btn" data-fixme>幫我檢查</button>
         <button class="btn" data-dismiss>知道了</button>
       </div></div>`);
  const el=byId(id);
  const retry=el.querySelector("[data-retry]");
  if(retry)retry.onclick=()=>{el.remove();
    if(input.value.trim()||state.attachments.length)guard(sendFromInput());
    else guard(sendText(state.lastSentText))};
  const fx=el.querySelector("[data-fixme]");if(fx)fx.onclick=()=>openFixDialog();
  el.querySelector("[data-dismiss]").onclick=()=>el.remove();
  scrollFollowContent("message");
}
/* 回到分頁且正在看對話：清未讀 badge */
fxOn(document,"visibilitychange",()=>{
  if(docHidden()){saveDraftNow();saveChatUi()}
  else if(state.view==="chat"&&state.chatId){markChatRead(state.chatId);guard(reconcileRunning())}
});
fxOn(window,"beforeunload",()=>{saveDraftNow();saveChatUi()});
fxOn(window,"offline",()=>{state.sseUp=false;renderConnState()});
fxOn(window,"online",()=>{connectSSE();guard(reconcileRunning())});
function renderConnState(){
  const el=$("#statusLineText");if(!el)return;
  if(!state.sseUp&&!isOnline())el.textContent="離線中，恢復連線後自動校正";
  else if(!state.sseUp)el.textContent="連線中斷，自動重連中…";
  else renderStatusLine();
}
/* SSE */
let sse=null;
function connectSSE(){
  if(sse)sse.close();
  /* v0.22 全域訂閱：多對話並行時其他對話的完成/藍點/通知都收得到，
     不串話（delta 只畫目前對話）；切換對話不需重連、串流不中斷 */
  const url=`/api/events?token=${encodeURIComponent(token)}&chat=*`;
  sse=openEventSource(url);
  sse.onmessage=ev=>{let d;try{d=JSON.parse(ev.data)}catch(e){return}handleEvent(d)};
  sse.onerror=()=>{state.sseUp=false;renderConnState()};
  /* SSE（重）連線校正：斷線期間錯過的事件以伺服器狀態補齊 */
  sse.onopen=()=>{const wasDown=!state.sseUp;state.sseUp=true;renderStatusLine();
    if(wasDown)guard(reconcileRunning())};
}
async function reconcileRunning(){
  await loadChats();
  if(!state.chatId)return;
  const seq=chatSeq,chatId=state.chatId;
  /* 以後端為準補齊目前對話：訊息/串流文字/佇列/running（保留草稿與捲動） */
  try{
    const fresh=await get("/api/chats/"+chatId+"?msgLimit=60");
    if(seq!==chatSeq||chatId!==state.chatId)return;
    const box=$("#messages");const keepScroll=state.nearBottom?null:box.scrollTop;
    state.chat=fresh;state.running=!!fresh.running;
    state.streamText=fresh.streamText||"";
    renderMessages(true);renderQueue(fresh.queue);setRunning(state.running);
    if(state.running)paintStream();else clearStreamBubble();
    if(keepScroll!=null)progScrollTop(box,keepScroll);
    scrollFollowPaint();
  }catch(e){/* 離線時保留現況，連上後 onopen 再校正 */}
}
function handleEvent(d){
  const mine=!d.chatId||d.chatId===state.chatId;
  switch(d.type){
    case "delta":if(mine&&state.running){state.streamText+=d.text||"";paintStream()}break;
    case "thinking": case "tool": break; /* v0.18 結果優先：過程事件不呈現 */
    case "help":if(d.help)showHelp(d.chatId||state.chatId,d.help);guard(refreshBadges());break;
    case "help-resolved":state.helps.delete(d.helpId);
      $$(`[data-help="${d.helpId}"]`).forEach(el=>el.remove());
      guard(refreshBadges());break;
    case "network":guard(refreshBadges());
      if(state.setPane==="network")guard(renderSetPane());
      break;
    case "status":if(d.service){state.status=state.status||{};state.status.service=d.service;
      state.status.pendingApprovals=d.service.pendingApprovals;
      state.status.unreadInbox=d.service.unreadInbox;renderStatusLine();renderNav()}break;
    case "user-message":
      /* 多分頁：別的分頁送出的訊息即時出現（自己送的已樂觀顯示，跳過） */
      if(d.tabId!==state.tabId&&mine&&d.message&&state.chat
         &&!state.chat.messages.some(x=>x.id===d.message.id||(d.message.clientId&&x.clientId===d.message.clientId))){
        state.chat.messages.push(d.message);state.msgShown+=1;
        insertHtml($("#msgWrap"),"beforeend",msgEl(d.message));
        bindMsgActions();scrollFollowContent("message");
      }
      guard(loadChats());break;
    case "draft":
      /* 多分頁草稿同步：不在打字時才覆寫，避免搶游標 */
      if(d.tabId!==state.tabId&&mine&&activeEl()!==input){
        input.value=d.draft||"";autoGrow();
        try{store.set(draftKey(),input.value)}catch(e){}
      }break;
    case "done":if(!mine){markListRunning(d.chatId,false);guard(loadChats());
        const c=state.chats.find(x=>x.id===d.chatId);
        toast(`「${c?c.title:"對話"}」已完成`,"",()=>{switchView("chat");guard(openChat(d.chatId))});
      }else{clearStreamBubble();setRunning(false);renderQueue(null);avatarPop();markListRunning(state.chatId,false);
      /* v0.8 串流增量 append：直接把完成訊息接到 DOM，不全量 refetch 對話 */
      if(d.message&&state.chat&&!state.chat.messages.some(x=>x.id===d.message.id)){
        state.chat.messages.push(d.message);state.msgShown+=1;
        insertHtml($("#msgWrap"),"beforeend",msgEl(d.message));
        bindMsgActions();scrollFollowContent("message");
        /* 正在看這個對話：回覆即已讀，不留 badge；分頁隱藏則保留未讀 */
        if(!docHidden()&&state.view==="chat")markChatRead(state.chatId);
      }else if(!d.message){guard(openChat(state.chatId))}
      guard(loadChats())}break;
    case "error":if(mine){clearStreamBubble();setRunning(false);renderQueue(null);markListRunning(state.chatId,false);
      guard(loadChats());showInlineError(d.message||"這一輪沒完成，你的訊息還在。按「重試上一則」再試一次。")}
      else{markListRunning(d.chatId,false);guard(loadChats())}break;
    case "queue":if(mine)renderQueue(d);break;
    case "notify":{
      /* 正在看該對話且分頁可見：已讀即消，不跳 toast（卡片/訊息本身可見） */
      const viewing=d.chatId&&d.chatId===state.chatId&&!docHidden()&&state.view==="chat";
      if(viewing&&d.category==="approval")break;
      const action=d.category==="approval"?()=>openStatusPanel("approvals")
        :d.chatId?()=>{switchView("chat");guard(openChat(d.chatId))}
        :d.category==="feed"?()=>switchView("feed")
        :d.category==="ideas"?()=>switchView("ideas")
        :()=>openStatusPanel("activity");
      toast(d.message||"",d.level==="error"?"error":"",action);
      break}
    case "browser":if(state.view==="browser")guard(loadBrowser());break;
    case "inbox":guard(refreshBadges());
      if(state.view==="feed")guard(loadFeed());if(state.view==="ideas")guard(loadIdeas());break;
    case "subagent":if($("#statusPanel").classList.contains("open"))guard(renderStatusPanel());break;
    case "subagent-progress":{
      const el=$(`[data-subprogress="${d.subagentId}"]`);
      if(el)el.textContent="執行中…";
      else if($("#statusPanel").classList.contains("open"))guard(renderStatusPanel());
      break}
    case "workflow":if($("#statusPanel").classList.contains("open"))guard(renderStatusPanel());break;
    case "token-rotated":if(d.token){token=d.token;
      replaceUrl(null,"","/?"+["to","ken"].join("")+"="+encodeURIComponent(token));connectSSE();
      toast("連線已自動更新，不用做任何事")}break;
    case "identity":applyIdentity(d.identity);avatarPop();break;
    case "config":guard((async()=>{
      /* 設定同步匯入等整包變更：靜默重抓身分與設定即時套用，免重整 */
      const [id,cfg]=await Promise.all([get("/api/identity").catch(()=>null),
        get("/api/config").catch(()=>null)]);
      if(cfg)state.config={...state.config,...cfg};
      if(id)applyIdentity(id);
      applyI18n();renderNav();
    })());break;
    case "avatar":applyIdentity({...state.identity,avatar:d.avatar||{}});avatarPop();break;
    case "reload":if(mine)guard(openChat(state.chatId));break;
    case "running":markListRunning(d.chatId,!!d.running);if(mine){setRunning(!!d.running);if(!d.running){clearStreamBubble();renderQueue(null)}}break;
  }
}
async function refreshBadges(){
  try{state.status=await get("/api/status")}catch(e){}
  renderStatusLine();
  renderNav();
}
