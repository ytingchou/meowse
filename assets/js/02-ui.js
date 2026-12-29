/* thin-line SVG icons (no emoji nav) */
const I={
 chat:'<path d="M21 11.5a8.5 8.5 0 0 1-8.5 8.5c-1.5 0-3-.4-4.2-1.1L3 20l1.1-5.3A8.5 8.5 0 1 1 21 11.5Z"/>',
 search:'<circle cx="11" cy="11" r="7"/><path d="m20 20-3.5-3.5"/>',
 inbox:'<path d="M22 12h-6l-2 3h-4l-2-3H2"/><path d="M5.5 5.1 2 12v6a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2v-6l-3.5-6.9A2 2 0 0 0 16.7 4H7.3a2 2 0 0 0-1.8 1.1Z"/>',
 today:'<circle cx="12" cy="12" r="4"/><path d="M12 2v2M12 20v2M4.9 4.9l1.4 1.4M17.7 17.7l1.4 1.4M2 12h2M20 12h2M4.9 19.1l1.4-1.4M17.7 6.3l1.4-1.4"/>',
 feed:'<path d="M4 5h16M4 10h16M4 15h10M4 20h13"/>',
 ideas:'<path d="M9 18h6M10 21h4M12 3a6 6 0 0 0-4 10.5c.8.7 1 1.5 1 2.5h6c0-1 .2-1.8 1-2.5A6 6 0 0 0 12 3Z"/>',
 goals:'<circle cx="12" cy="12" r="9"/><circle cx="12" cy="12" r="5"/><circle cx="12" cy="12" r="1.2" fill="currentColor"/>',
 library:'<path d="M4 4a2 2 0 0 1 2-2h13v18H6a2 2 0 0 0-2 2V4Z"/><path d="M4 20a2 2 0 0 1 2-2h13"/>',
 globe:'<circle cx="12" cy="12" r="9"/><path d="M3 12h18M12 3c2.5 2.6 3.8 5.7 3.8 9S14.5 18.4 12 21c-2.5-2.6-3.8-5.7-3.8-9S9.5 5.6 12 3Z"/>',
 menu:'<path d="M4 7h16M4 12h16M4 17h16"/>',
 more:'<circle cx="5" cy="12" r="1.4" fill="currentColor"/><circle cx="12" cy="12" r="1.4" fill="currentColor"/><circle cx="19" cy="12" r="1.4" fill="currentColor"/>',
 plus:'<path d="M12 5v14M5 12h14"/>',
 mic:'<rect x="9" y="3" width="6" height="11" rx="3"/><path d="M5 11a7 7 0 0 0 14 0M12 18v3"/>',
 send:'<path d="M12 19V5M5 12l7-7 7 7"/>',
 stop:'<rect x="7" y="7" width="10" height="10" rx="2" fill="currentColor"/>',
 gear:'<circle cx="12" cy="12" r="3.2"/><path d="M12 2.8v3M12 18.2v3M2.8 12h3M18.2 12h3M5.5 5.5l2.1 2.1M16.4 16.4l2.1 2.1M18.5 5.5l-2.1 2.1M7.6 16.4l-2.1 2.1"/>',
 x:'<path d="M6 6l12 12M18 6L6 18"/>',
 heart:'<path d="M12 20.5S4 15.5 4 9.8A4.6 4.6 0 0 1 12 6a4.6 4.6 0 0 1 8 3.8c0 5.7-8 10.7-8 10.7Z"/>',
 file:'<path d="M6 2h8l4 4v16H6V2Z"/><path d="M14 2v4h4"/>',
 image:'<rect x="3" y="5" width="18" height="14" rx="2"/><circle cx="9" cy="10" r="1.6"/><path d="m5 17 5-5 3 3 3-3 3 3"/>',
 pin:'<path d="M9 4h6l-1 7 3 3H7l3-3-1-7ZM12 14v7"/>',
 download:'<path d="M12 4v11M7 11l5 5 5-5M5 20h14"/>',
 trash:'<path d="M4 7h16M9 7V4h6v3M6 7l1 13h10l1-13"/>',
 share:'<path d="M12 3v12M8 6l4-3 4 3M5 12v8h14v-8"/>',
 check:'<path d="m5 12 5 5 9-10"/>',
 clock:'<circle cx="12" cy="12" r="9"/><path d="M12 7v5l3 2"/>',
 edit:'<path d="M12 20h9M16.5 3.5a2.1 2.1 0 0 1 3 3L7 19l-4 1 1-4L16.5 3.5Z"/>',
 grid:'<rect x="3" y="3" width="7" height="7" rx="1.5"/><rect x="14" y="3" width="7" height="7" rx="1.5"/><rect x="3" y="14" width="7" height="7" rx="1.5"/><rect x="14" y="14" width="7" height="7" rx="1.5"/>',
 list:'<path d="M8 6h13M8 12h13M8 18h13M3.5 6h.01M3.5 12h.01M3.5 18h.01"/>',
 db:'<ellipse cx="12" cy="5.5" rx="8" ry="3"/><path d="M4 5.5v13c0 1.7 3.6 3 8 3s8-1.3 8-3v-13"/><path d="M4 12c0 1.7 3.6 3 8 3s8-1.3 8-3"/>',
 video:'<rect x="3" y="5" width="18" height="14" rx="2"/><path d="m10 9 5 3-5 3V9Z"/>',
 chevL:'<path d="m14 6-6 6 6 6"/>',
 chevR:'<path d="m10 6 6 6-6 6"/>',
 copy:'<rect x="9" y="9" width="11" height="11" rx="2"/><path d="M5 15V6a2 2 0 0 1 2-2h9"/>',
 external:'<path d="M14 4h6v6M20 4l-9 9"/><path d="M19 13v6a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1V6a1 1 0 0 1 1-1h6"/>',
 music:'<path d="M9 18V6l10-2v11"/><circle cx="6.5" cy="18" r="2.5"/><circle cx="16.5" cy="15" r="2.5"/>',
};
const icon=(n,sz)=>`<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round" ${sz?`width="${sz}" height="${sz}"`:""} aria-hidden="true">${I[n]||""}</svg>`;
/* v0.18 animated avatar：本地 SVG 貓（離線、不依賴雲端生圖），
   spec={color,bg,accessory:none|sunglasses|bow|hat|scarf,expression:default|happy|sleepy,image?}
   閒置呼吸+眨眼、working 上下律動、approval 輕晃、完成 pop；reduced-motion 由 CSS 停用 */
const AV_COLORS={orange:"#f5a623",gray:"#9aa3ad",black:"#3a3f47",white:"#eef0f2",pink:"#f4a7c3",blue:"#7fb2e5",mint:"#8fd0b2",purple:"#b79ce0"};
const AV_BGS={soft:"#fdeeda",sky:"#e3eefb",mint:"#e2f4ea",pink:"#fde7f0",lavender:"#eee9fb",gray:"#eef0f2"};
function avatarSpec(){return (state.identity&&state.identity.avatar)||{}}
function avatarSvg(spec){
  const fur=AV_COLORS[spec.color]||spec.color||AV_COLORS.orange;
  const bg=AV_BGS[spec.bg]||spec.bg||AV_BGS.soft;
  const dark="#33302b";
  const eyes=spec.expression==="sleepy"
    ?`<path d="M32 56q5 4 10 0M58 56q5 4 10 0" stroke="${dark}" stroke-width="3" fill="none" stroke-linecap="round"/>`
    :spec.expression==="happy"
    ?`<path d="M32 58q5-6 10 0M58 58q5-6 10 0" stroke="${dark}" stroke-width="3" fill="none" stroke-linecap="round"/>`
    :`<ellipse class="eye" cx="37" cy="56" rx="4" ry="5.5" fill="${dark}"/><ellipse class="eye" cx="63" cy="56" rx="4" ry="5.5" fill="${dark}"/>`;
  const acc=spec.accessory==="sunglasses"
    ?`<rect x="24" y="48" width="22" height="14" rx="6" fill="#222"/><rect x="54" y="48" width="22" height="14" rx="6" fill="#222"/><path d="M46 53h8M24 52l-8-4M76 52l8-4" stroke="#222" stroke-width="3.5" stroke-linecap="round"/>`
    :spec.accessory==="bow"
    ?`<path d="M68 22l14-8v18zM68 22L54 14v18z" fill="#e5537a"/><circle cx="68" cy="23" r="5" fill="#c93a63"/>`
    :spec.accessory==="hat"
    ?`<path d="M28 34a24 18 0 0 1 44 0z" fill="#3f6fb5"/><rect x="20" y="32" width="60" height="7" rx="3.5" fill="#33598f"/>`
    :spec.accessory==="scarf"
    ?`<path d="M26 82q24 10 48 0l-3 12q-21 8-42 0z" fill="#c94f4f"/><rect x="62" y="88" width="10" height="16" rx="3" fill="#b03f3f"/>`
    :"";
  return `<svg viewBox="0 0 100 100" aria-hidden="true"><rect width="100" height="100" fill="${esc(bg)}"/><g class="cat">
    <path d="M26 40L20 16l22 12zM74 40l6-24-22 12z" fill="${esc(fur)}"/>
    <path d="M28 36L24 22l13 8zM72 36l4-14-13 8z" fill="#f7c8c8"/>
    <ellipse cx="50" cy="60" rx="30" ry="27" fill="${esc(fur)}"/>
    <ellipse cx="50" cy="72" rx="15" ry="11" fill="#fff8ef"/>
    ${eyes}
    <path d="M46 66h8l-4 5z" fill="#e57a8a"/>
    <path d="M50 71q0 5-6 5M50 71q0 5 6 5" stroke="${dark}" stroke-width="2.4" fill="none" stroke-linecap="round"/>
    <path d="M14 64h16M16 74l14-3M86 64H70M84 74l-14-3" stroke="${dark}" stroke-width="2" stroke-linecap="round" opacity=".55"/>
    ${acc}</g></svg>`;
}
function avatarHtml(cls,avState,spec){
  const sp=spec||avatarSpec();
  const inner=sp.image?`<img src="${esc(sp.image)}" alt="">`:avatarSvg(sp);
  return `<span class="avatar ${cls||""}" data-avstate="${avState||currentAvatarState()}" data-avatar-live="1">${inner}</span>`;
}
function currentAvatarState(){
  const svc=state.status&&state.status.service;
  if(svc&&svc.pendingApprovals>0)return "approval";
  if(state.running)return "working";
  return "idle";
}
function syncAvatarState(){
  const st=currentAvatarState();
  $$(".avatar[data-avstate]").forEach(el=>el.dataset.avstate=st);
}
function avatarPop(){
  const el=$("#avatarCircle");if(!el)return;
  el.classList.remove("av-pop");void el.offsetWidth;el.classList.add("av-pop");
  later(()=>el.classList.remove("av-pop"),600);
}
function renderHeaderAvatar(){
  const el=$("#avatarCircle");if(!el)return;
  const sp=avatarSpec();
  setHtml(el,sp.image?`<img src="${esc(sp.image)}" alt="">`:avatarSvg(sp));
  el.dataset.avstate=currentAvatarState();
}
/*identity-live-start*/
/* 身分即時套用：改名/個性/頭像/主題後一次更新全介面（標題列名字、
   分頁標題、輸入框提示、歡迎語、狀態/設定/對話裡所有名字與頭像、
   設定欄位），不用重新整理頁面。所有改身分路徑（設定欄位、狀態面板、
   SSE identity 事件、範本/同步匯入）都走這裡，不要各自更新一小塊。 */
function applyIdentity(id){
  if(!id)return;
  state.identity={...state.identity,...id};
  const name=state.identity.assistantName||"喵斯";
  state.config={...state.config,assistantName:name,
    assistantEmoji:state.identity.assistantEmoji,
    personality:state.identity.personality,
    avatar:state.identity.avatar,
    theme:state.identity.theme||state.config.theme};
  const head=$("#assistantName");if(head)head.textContent=name;
  $$("[data-identity-name]").forEach(el=>el.textContent=name);
  $$("[data-identity-personality]").forEach(el=>
    el.textContent=state.identity.personality||"");
  /* 設定欄位同步新值，但不搶正在打字的欄位 */
  $$("[data-identity-field]").forEach(el=>{
    if(el!==activeEl())el.value=state.identity[el.dataset.identityField]||""});
  const inp=$("#input");
  if(inp&&state.config.language!=="en")inp.placeholder=`傳訊息給${name}…`;
  setTitle(`${name} · Meowse`);
  renderHeaderAvatar();
  const sp=avatarSpec();
  const inner=sp.image?`<img src="${esc(sp.image)}" alt="">`:avatarSvg(sp);
  $$("[data-avatar-live]").forEach(el=>setHtml(el,inner));
  if(typeof applyTheme==="function")applyTheme();
}
/*identity-live-end*/
const state={view:"chat",chats:[],chatId:null,chat:null,running:false,streamText:"",
  identity:{assistantName:"喵斯",assistantEmoji:"🐱",theme:"light",avatar:{}},config:{},status:null,replyTo:null,attachments:[],
  spTab:"activity",setPane:"general",setSeq:0,spSeq:0,libSection:"all",libSort:"mtime",libGrid:true,libSelect:false,libSelected:new Set(),
  libDetail:null,libDetailSeq:0,libListScroll:0,libDbs:[],libDbPending:"",
  expandedMsgs:new Set(),lastSentText:"",nearBottom:true,
  spaces:[],dbName:"",dbSql:"",goalFilter:"active",overview:null,helps:new Map(),feed:[],ideas:[],goals:[],tracking:[],msgShown:60,libShown:80,feedShown:30,
  chatUi:{},resumeDismissed:new Set(),firstUnreadId:"",tabId:"tab"+Math.random().toString(36).slice(2,9),sseUp:false};
const TABS=[["chat","Chat","chat"],["today","今天","today"],["goals","Goals","goals"],["library","Library","library"],["feed","Feed","feed"],["ideas","Ideas","ideas"]];
/* v0.22 功能收斂：進階功能預設隱藏（只藏入口，資料/API 不刪），
   設定＞一般＞進階功能可逐項開回；開關持久化於 config.advancedFeatures。 */
function adv(key){return !!((state.config||{}).advancedFeatures||{})[key]}
function applyAdvancedUI(){
  const ms=$("#modeSelect");if(!ms)return;
  if(adv("manualModelMode")){ms.style.display=""}
  else{ms.style.display="none";ms.value="auto"}
}
/* v0.10 i18n 第一批：主要介面字串 zh-TW/en 切換（設定持久化於 config.language）。
   未翻譯字串 fallback 繁中原文，不假裝全翻譯。 */
const I18N={
 "zh-TW":{chats:"對話",newChat:"＋ 新對話",searchChats:"搜尋對話",search:"搜尋",browser:"瀏覽器",menu:"選單",
  send:"送出",attach:"附件",dictate:"聽寫",modelMode:"模型模式",messageInput:"訊息輸入",
  placeholder:"傳訊息給喵斯…",settings:"設定",statusPanel:"開啟狀態面板",chatList:"開啟對話列表",
  appearance:"外觀",mode:"模式",light:"淺色",dark:"深色",system:"系統",accent:"主題色",
  language:"語言",languageNote:"介面語言。喵斯回覆用的語言，在對話裡說一聲就能改。",
  usage:"用量",proactive:"主動與通知",desktop:"桌面常駐（系統匣／快捷鍵／原生通知）",
  engine:"AI 引擎（進階）",update:"軟體更新",checkUpdate:"檢查更新",applyUpdate:"下載並更新",
  skills:"技能",skillsNote:"已安裝技能（Meowse + Pi 技能目錄）。停用後，下一則訊息起喵斯就不會用它，下一則訊息起生效。",
  preview:"預覽",exportSkill:"匯出",importSkill:"匯入技能",enabled:"啟用",disabled:"停用",
  saved:"已儲存",download:"下載",openInLibrary:"在 Library 查看",docCheck:"自檢通過",
  skipToInput:"跳到訊息輸入",mainNav:"主導覽",tabs:"分頁",
  feedSub:"喵斯依你的需求 在背景寫的短帖。新帖靜默出現，不打擾聊天。",
  feedBriefEmpty:"尚未設定需求。寫下你想看什麼（主題、來源、語氣），喵斯就會照著寫。",
  edit:"編輯",generate:"產生",searchPosts:"搜尋過去帖子",saveGenerate:"儲存並產生",cancel:"取消",
  discuss:"討論",delete:"刪除",loadMore:"載入更多",noPosts:"還沒有帖子。寫好 brief 後按產生。",
  ideasSub:"喵斯依你的記憶與目標策展的建議。右滑執行、左滑略過（手機）。",
  goalsSub:"拖曳卡片或用上移／下移排序；子目標巢狀一層。",active:"進行中",done:"已完成",all:"全部",
  noGoals:"還沒有目標。在聊天裡說「幫我建立目標…」，或在下方新增。",
  tracking:"追蹤事項",trackingSub:"有期限、要盯著的事（獨立於目標）；逾期會在首頁與活動面板標示。",
  noTracking:"尚無追蹤事項。在聊天裡說「追蹤這件事，期限…」，或在下方新增。",
  newTracking:"新追蹤",dueOptional:"期限（選填）",addTracking:"新增追蹤",
  newGoal:"新目標",goalTitle:"目標標題",goalDetail:"詳情（選填）",createGoal:"建立目標",
  trash:"回收桶",trashSub:"刪除的檔案先進回收桶，可還原或永久刪除（本地版不自動過期，請定期清理）。",
  restore:"還原",purge:"永久刪除",trashEmpty:"回收桶是空的",searchFiles:"搜尋檔案",
  sortRecent:"最近修改",sortName:"名稱",sortSize:"大小",finish:"完成",
  libEmpty:"這裡還沒有檔案。喵斯的交付物會出現在 Library。",
  setGeneral:"一般",setBrowser:"瀏覽器",setConnectors:"連接器",setShare:"分享與範本",
  setPermissions:"權限",setData:"資料",setHelp:"說明與支援",setLegal:"法務資訊",
  close:"關閉",save:"儲存",timezone:"時區",ntfy:"手機推送（ntfy）",lan:"區網存取（手機連入）",
  voiceTranscribe:"語音轉錄",backup:"備份加密與自動備份",installApp:"加到主畫面（PWA）",
  vault:"加密憑證庫",telegram:"Telegram 通道",workflow:"工作流",setNetwork:"連線",budget:"用量預算",
  mediaGen:"媒體生成",security:"安全（閒置鎖定）",rename:"改名",unzip:"解包",
  usageStats:"用量統計",runIdea:"一鍵執行",editLog:"編輯日誌",deleteLog:"刪除日誌",
  citationNote:"引用校驗",subagentProgress:"子代理進度",lockTitle:"Meowse 已鎖定",
  unlock:"解鎖",masterPass:"主密碼",ttsVoice:"朗讀聲音",ttsRate:"朗讀速度"},
 "en":{chats:"Chats",newChat:"+ New chat",searchChats:"Search chats",search:"搜尋",browser:"Browser",menu:"Menu",
  send:"Send",attach:"Attach",dictate:"Dictate",modelMode:"Model mode",messageInput:"Message input",
  placeholder:"Message Meowse…",settings:"Settings",statusPanel:"Open status panel",chatList:"Open chat list",
  appearance:"Appearance",mode:"Mode",light:"Light",dark:"Dark",system:"System",accent:"Accent color",
  language:"Language",languageNote:"Interface language (main UI strings switch instantly; reply language follows SOUL.md)",
  usage:"Usage",proactive:"Proactive & notifications",desktop:"Desktop residency (tray / hotkey / native notifications)",
  engine:"Meowse engine (Pi)",update:"Software update",checkUpdate:"Check for updates",applyUpdate:"Download & update",
  skills:"技能",skillsNote:"Installed skills (Meowse + Pi skills folders). Disabled skills are not injected into the system prompt (applies from the next message).",
  preview:"Preview",exportSkill:"Export",importSkill:"Import skill",enabled:"Enabled",disabled:"Disabled",
  saved:"Saved",download:"Download",openInLibrary:"View in Library",docCheck:"Self-check passed",
  skipToInput:"Skip to message input",mainNav:"Main navigation",tabs:"Tabs",
  feedSub:"Short posts Meowse writes in the background from your brief. New posts appear silently.",
  feedBriefEmpty:"No brief yet. Describe what you want (topics, sources, tone) and Meowse will write to it.",
  edit:"Edit",generate:"Generate",searchPosts:"Search past posts",saveGenerate:"Save & generate",cancel:"Cancel",
  discuss:"Discuss",delete:"Delete",loadMore:"Load more",noPosts:"No posts yet. Write a brief, then Generate.",
  ideasSub:"Suggestions curated from your memory and goals. Swipe right to run, left to skip (mobile).",
  goalsSub:"Drag cards or use move up/down to reorder; subgoals nest one level.",active:"Active",done:"Done",all:"All",
  noGoals:"No goals yet. Say \u201ccreate a goal\u2026\u201d in chat, or add one below.",
  tracking:"Tracking",trackingSub:"Dated items to keep an eye on (separate from goals); overdue shows on Home and Activity.",
  noTracking:"No tracked items yet. Say \u201ctrack this, due\u2026\u201d in chat, or add one below.",
  newTracking:"New tracked item",dueOptional:"Due (optional)",addTracking:"Add tracking",
  newGoal:"New goal",goalTitle:"Goal title",goalDetail:"Detail (optional)",createGoal:"Create goal",
  trash:"Trash",trashSub:"Deleted files land here first; restore or purge (no auto-expiry locally, clean up regularly).",
  restore:"Restore",purge:"Delete forever",trashEmpty:"Trash is empty",searchFiles:"Search files",
  sortRecent:"Recently modified",sortName:"Name",sortSize:"Size",finish:"Done",
  libEmpty:"No files here yet. Meowse deliverables appear in Library.",
  setGeneral:"General",setBrowser:"Browser",setConnectors:"Connectors",setShare:"Sharing & templates",
  setPermissions:"Permissions",setNetwork:"Connections",setData:"Data Controls",setHelp:"Help & Support",setLegal:"Legal info",
  close:"Close",save:"Save",timezone:"Timezone",ntfy:"Phone push (ntfy)",lan:"LAN access (phone)",
  voiceTranscribe:"Voice transcription",backup:"Encrypted & auto backup",installApp:"Add to Home Screen (PWA)",
  vault:"Encrypted vault",telegram:"Telegram channel",workflow:"Workflows",budget:"Usage budget",
  mediaGen:"Media generation",security:"Security (idle lock/token)",rename:"Rename",unzip:"Unzip",
  usageStats:"Storage usage",runIdea:"Run it",editLog:"Edit log",deleteLog:"Delete log",
  citationNote:"Citation check",subagentProgress:"Subagent progress",lockTitle:"Meowse is locked",
  unlock:"Unlock",masterPass:"Master passphrase",ttsVoice:"Reading voice",ttsRate:"Reading rate"}
};
function lang(){return (state.config&&state.config.language)==="en"?"en":"zh-TW"}
function t(key){const d=I18N[lang()]||{};return d[key]||I18N["zh-TW"][key]||key}
function applyI18n(){
  docRoot().lang=lang()==="en"?"en":"zh-Hant";
  const set=(sel,fn)=>{const el=$(sel);if(el)fn(el)};
  set("#skipLink",el=>el.textContent=t("skipToInput"));
  set("#rail",el=>el.setAttribute("aria-label",t("mainNav")));
  set("#bottomBar",el=>el.setAttribute("aria-label",t("tabs")));
  set("#chatTitleSearch",el=>{el.placeholder=t("searchChats");el.setAttribute("aria-label",t("searchChats"))});
  set("#newChatBtn",el=>{el.textContent=t("newChat");el.setAttribute("aria-label",t("newChat"))});
  set("#input",el=>{el.placeholder=t("placeholder");el.setAttribute("aria-label",t("messageInput"))});
  set("#sendBtn",el=>el.setAttribute("aria-label",t("send")));
  set("#attachBtn",el=>el.setAttribute("aria-label",t("attach")));
  set("#micBtn",el=>el.setAttribute("aria-label",t("dictate")));
  set("#modeSelect",el=>{el.setAttribute("aria-label",t("modelMode"));el.title=t("modelMode")});
  set("#avatarBtn",el=>el.setAttribute("aria-label",t("statusPanel")));
  set("#drawerBtn",el=>el.setAttribute("aria-label",t("chatList")));
  set("#mobileSettingsBtn",el=>el.setAttribute("aria-label",t("settings")));
  set("#mobileSearchBtn",el=>el.setAttribute("aria-label",t("search")));
  const head=$("#chatPanel .panel-head span");
  if(head)head.textContent=t("chats");
}
/* markdown (escape-first) */
function md(src){
  let s=esc(src||"");
  /* v0.14 對話精修：程式碼區塊語言標籤＋複製鈕（bindMsgActions 綁定） */
  s=s.replace(/```(\w*)\n([\s\S]*?)```/g,(m,l,c)=>
    `<div class="code-head"><span>${l||"code"}</span><button data-copy-code type="button">複製</button></div><pre><code>${c}</code></pre>`);
  s=s.replace(/`([^`\n]+)`/g,"<code>$1</code>");
  /* 外部圖片不自動載入：訊息一渲染就連外網（追蹤像素/探內網）是意外副作用，
     改點擊才載入；本機 Library 圖片走 fileUrl 不受影響 */
  s=s.replace(/!\[([^\]]*)\]\((https?:[^)\s]+)\)/g,
    '<button type="button" class="btn" data-extimg="$2" onclick="loadExternalImage(this)">載入外部圖片：$1</button>');
  s=s.replace(/\[([^\]]+)\]\((https?:[^)\s]+)\)/g,'<a href="$2" target="_blank" rel="noopener">$1</a>');
  s=s.replace(/\*\*([^*]+)\*\*/g,"<strong>$1</strong>").replace(/(^|[^*])\*([^*\n]+)\*/g,"$1<em>$2</em>");
  s=s.replace(/~~([^~]+)~~/g,"<del>$1</del>");
  const lines=s.split("\n");let out="",inList=false,inTable=false,tableHead=true,inQuote=false;
  const closeList=()=>{if(inList){out+=inList==="ol"?"</ol>":"</ul>";inList=false}};
  const closeQuote=()=>{if(inQuote){out+="</blockquote>";inQuote=false}};
  for(const line of lines){
    if(/^\|.*\|$/.test(line.trim())){
      closeList();closeQuote();
      if(/^\|[\s:|-]+\|$/.test(line.trim())){tableHead=false;continue}
      const cells=line.trim().slice(1,-1).split("|").map(c=>c.trim());
      if(!inTable){out+='<div class="table-wrap"><table>';inTable=true;tableHead=true}
      const tag=tableHead?"th":"td";
      out+="<tr>"+cells.map(c=>`<${tag}>${c}</${tag}>`).join("")+"</tr>";
      if(tableHead)tableHead=false;
      continue;
    } else if(inTable){out+="</table></div>";inTable=false}
    const h=line.match(/^(#{1,4})\s+(.*)/);
    if(h){closeList();closeQuote();out+=`<h${h[1].length+2}>${h[2]}</h${h[1].length+2}>`;continue}
    if(/^\s*(-{3,}|\*{3,}|_{3,})\s*$/.test(line)){closeList();closeQuote();out+="<hr>";continue}
    const q=line.match(/^&gt;\s?(.*)/);
    if(q){closeList();if(!inQuote){out+="<blockquote>";inQuote=true}
      if(q[1].trim())out+=`<p>${q[1]}</p>`;continue}
    closeQuote();
    const li=line.match(/^(\s*)[-*]\s+(.*)/);
    const oli=line.match(/^(\s*)\d+[.)]\s+(.*)/);
    if(li||oli){
      const kind=oli?"ol":"ul";
      if(inList!==kind){closeList();out+=kind==="ol"?"<ol>":"<ul>";inList=kind}
      const indent=(li||oli)[1].length>=2?' class="nested"':"";
      let t=(li||oli)[2].replace(/^\[x\]\s*/i,"☑ ").replace(/^\[ \]\s*/,"☐ ");
      out+=`<li${indent}>${t}</li>`;continue}
    closeList();
    if(line.trim())out+=`<p>${line}</p>`;
  }
  closeList();closeQuote();if(inTable)out+="</table></div>";
  return out||"<p></p>";
}
function loadExternalImage(btn){
  const img=mkEl("img");
  img.alt=btn.textContent.replace(/^載入外部圖片：/,"");
  img.src=btn.dataset.extimg;img.loading="lazy";img.decoding="async";img.dataset.zoom="";
  img.style.maxWidth="100%";btn.replaceWith(img);
}
function parseOptions(text){
  const m=(text||"").match(/選項[:：]\s*(.+)$/m);
  if(!m)return[];
  return m[1].split(/\s*[/／、]\s*/).map(x=>x.trim()).filter(Boolean).slice(0,6);
}
/* generic menu / modal */
let openMenuEl=null,menuJustOpened=false;
function closeMenu(){if(openMenuEl){openMenuEl.remove();openMenuEl=null}}
/* v0.17.2：開啟選單的那次 click 會繼續冒泡到 document，
   若不在此擋下，選單建立後立刻被自己關掉（漢堡選單/附件鈕點了沒反應）。
   menuJustOpened 只擋同一次事件派發，下一幀即解除，之後點外面照常關閉。 */
fxOn(document,"click",e=>{
  if(menuJustOpened)return;
  if(openMenuEl&&!openMenuEl.contains(e.target))closeMenu()});
function showMenu(x,y,items){
  closeMenu();const el=mkEl("div");el.className="menu";
  menuJustOpened=true;requestAnimationFrame(()=>{menuJustOpened=false});
  setHtml(el,items.map((it,i)=>it==="---"?'<div style="border-top:1px solid var(--border);margin:5px 4px"></div>':
    `<button data-i="${i}" class="${it.danger?"danger":""}">${it.icon?icon(it.icon,16):""}${esc(it.label)}</button>`).join(""));
  appendTo(docBody(),el);
  el.style.left=Math.min(x,innerWidth-el.offsetWidth-10)+"px";
  el.style.top=Math.min(y,innerHeight-el.offsetHeight-10)+"px";
  el.querySelectorAll("button").forEach(b=>b.onclick=()=>{closeMenu();items[+b.dataset.i].fn()});
  openMenuEl=el;return el;
}
function modal(html){setHtml($("#modalBox"),html);$("#modalOverlay").classList.add("open")}
/* v0.19.1：對話框 Promise 必 resolve——Esc / 點遮罩 = 取消（fallback），
   流程永不懸掛。modalPending 存 {res,fallback,trigger}。 */
let modalPending=null;
function beginModal(res,fallback){
  if(modalPending)settleModal(modalPending.fallback);
  modalPending={res,fallback,trigger:lastTrigger};
}
function settleModal(value){
  const p=modalPending;modalPending=null;
  $("#modalOverlay").classList.remove("open");
  /* 取消（false/null）不還原 trigger：之後的背景 api 不可停用原按鈕 */
  if(p){if(p.trigger&&value!==false&&value!==null&&value!==undefined)lastTrigger=p.trigger;p.res(value)}
}
function closeModal(){settleModal(modalPending?modalPending.fallback:undefined)}
fxOn($("#modalOverlay"),"click",e=>{if(e.target.id==="modalOverlay")closeModal()});
fxOn(document,"keydown",e=>{
  if(e.key==="Escape"&&$("#modalOverlay").classList.contains("open")){e.preventDefault();closeModal()}
  /* v0.20.1 modal focus trap：Tab 在對話框內循環，不跳到背景 */
  if(e.key==="Tab"&&$("#modalOverlay").classList.contains("open")){
    const els=$$("#modalBox button,#modalBox input,#modalBox select,#modalBox textarea,#modalBox [tabindex]")
      .filter(el=>!el.disabled&&el.offsetParent!==null);
    if(!els.length)return;
    const first=els[0],last=els[els.length-1];
    if(e.shiftKey&&activeEl()===first){e.preventDefault();last.focus()}
    else if(!e.shiftKey&&activeEl()===last){e.preventDefault();first.focus()}
    else if(!$("#modalBox").contains(activeEl())){e.preventDefault();first.focus()}
  }
});
/* v0.20.1 三選一對話框（取消與「不套用」可區分）；回傳 value 或 null */
function choiceDialog(title,body,choices){
  return new Promise(res=>{
    beginModal(res,null);
    modal(`<h2>${esc(title)}</h2><p class="muted" style="white-space:pre-wrap">${esc(body)}</p>
      <div class="row" style="justify-content:flex-end;margin-top:18px;flex-wrap:wrap">
      <button class="btn" id="chNo">取消</button>
      ${choices.map((c,i)=>`<button class="btn ${c.primary?"primary":""}" data-choice="${i}">${esc(c.label)}</button>`).join("")}
      </div>`);
    $("#chNo").onclick=()=>settleModal(null);
    $$("#modalBox [data-choice]").forEach(b=>b.onclick=()=>settleModal(choices[+b.dataset.choice].value));
    const first=$("#modalBox [data-choice]");if(first)first.focus();
  });
}
function confirmDialog(title,body,okLabel){
  return new Promise(res=>{
    beginModal(res,false);
    modal(`<h2>${esc(title)}</h2><p class="muted" style="white-space:pre-wrap">${esc(body)}</p>
      <div class="row" style="justify-content:flex-end;margin-top:18px">
      <button class="btn" id="cfNo">取消</button><button class="btn primary" id="cfYes">${esc(okLabel||"確認")}</button></div>`);
    $("#cfNo").onclick=()=>settleModal(false);
    $("#cfYes").onclick=()=>settleModal(true);
    $("#cfNo").focus();
  });
}
/* Muse 風格表單對話框（取代原生 prompt）：fields=[{name,label,type,value,placeholder,hint,rows}]
   回傳 {name:value} 或 null（取消/Esc/遮罩）。 */
function formDialog(title,fields,okLabel,note){
  return new Promise(res=>{
    beginModal(res,null);
    modal(`<h2>${esc(title)}</h2>${note?`<p class="muted small">${esc(note)}</p>`:""}`+
      fields.map(f=>`<div class="field"><label for="fd-${esc(f.name)}">${esc(f.label)}</label>`+
        (f.type==="textarea"
          ?`<textarea id="fd-${esc(f.name)}" rows="${f.rows||3}" placeholder="${esc(f.placeholder||"")}" ${f.mono?'style="font-family:ui-monospace,Menlo,Consolas,monospace;font-size:13px"':""}>${esc(f.value||"")}</textarea>`
          :`<input id="fd-${esc(f.name)}" type="${esc(f.type||"text")}" value="${esc(f.value||"")}" placeholder="${esc(f.placeholder||"")}">`)+
        (f.hint?`<p class="muted small" style="margin:4px 0 0">${esc(f.hint)}</p>`:"")+"</div>").join("")+
      `<div class="row" style="justify-content:flex-end;margin-top:18px">
      <button class="btn" id="fdNo">取消</button><button class="btn primary" id="fdYes">${esc(okLabel||"確認")}</button></div>`);
    const submit=()=>{
      const out={};
      for(const f of fields)out[f.name]=$("#fd-"+f.name).value;
      settleModal(out);
    };
    $("#fdNo").onclick=()=>settleModal(null);
    $("#fdYes").onclick=submit;
    fxOn($("#modalBox"),"keydown",e=>{
      if(e.key==="Enter"&&e.target.tagName!=="TEXTAREA"){e.preventDefault();submit()}
    });
    const first=$("#modalBox input,#modalBox textarea");if(first){first.focus();first.select&&first.select()}
  });
}
async function promptDialog(title,label,value,opts){
  const o=opts||{};
  const r=await formDialog(title,[{name:"v",label:label||title,value:value||"",
    type:o.textarea?"textarea":(o.type||"text"),rows:o.rows,placeholder:o.placeholder,hint:o.hint,mono:o.mono}],
    o.okLabel||"確認",o.note);
  return r===null?null:r.v;
}
/* 統一空狀態與 inline 錯誤卡（v0.19.1） */
function emptyState(title,sub,actionHtml){
  return `<div class="empty"><strong>${esc(title)}</strong>${sub?esc(sub):""}`+
    (actionHtml?`<div class="row">${actionHtml}</div>`:"")+"</div>";
}
function errorCard(msg){
  return `<div class="error-card" role="alert"><strong>載入失敗</strong>${esc(msg||"可能是連線中斷。按「重試」，或檢查 Meowse 是否還在執行。")}
    <div class="row"><button class="btn primary" data-retry>重試</button>
    <button class="btn" data-fixme>幫我檢查</button></div>
    <p class="muted small" style="margin:6px 0 0">「幫我檢查」會看 AI 引擎與工具包哪裡卡住，需要你動手的會給明確步驟。</p></div>`;
}
function bindRetry(container,fn){
  const b=container&&container.querySelector("[data-retry]");
  if(b)b.onclick=()=>guard(fn());
  const f=container&&container.querySelector("[data-fixme]");
  if(f)f.onclick=()=>openFixDialog();
}
/* Doctor 結構化呈現：結果優先白話狀態，原始資料摺疊在技術細節 */
function doctorHtml(d){
  if(!d)return errorCard("檢查無回應，請稍後再試");
  const yn=(v,yes,no)=>v?(yes||"正常"):(no||"未就緒");
  const rows=[];
  const add=(k,v,pill)=>rows.push(`<div class="doctor-row"><span class="k">${esc(k)}</span>
    <span class="v">${esc(v)}${pill?` <span class="pill ${pill[1]}">${esc(pill[0])}</span>`:""}</span></div>`);
  add("版本","v"+(d.version||"?")+(d.demo?"（示範模式）":""),d.demo?["示範","warn"]:["正常","ok"]);
  const pi=d.pi||{};
  add("AI 引擎",pi.found?"已接上，可以真的幫你做事":"還沒接上，目前是示範模式（回覆只是示範）",
    pi.found?["正常","ok"]:["未就緒","bad"]);
  add("可用模型",(d.modelsCount??0)+" 個"+(d.modelsError?"（"+d.modelsError+"）":""),
    d.modelsCount?["正常","ok"]:["無模型","warn"]);
  const rt=d.routing||{};
  add("模型分工","深入思考用："+((rt.deep&&(rt.deep.name||rt.deep.id))||"未配對")+
    " · 快速回覆用："+((rt.fast&&(rt.fast.name||rt.fast.id))||"未配對"),
    rt.deep&&rt.fast?["正常","ok"]:["未配對","warn"]);
  const extLines=(Array.isArray(d.extensions)?d.extensions:[]).filter(x=>String(x).includes("："));
  if(extLines.length){
    const okN=extLines.filter(x=>String(x).includes("已安裝")&&!String(x).includes("⚠️")).length;
    add("助理工具包",okN+" / "+extLines.length+" 個就緒（排程、記憶、瀏覽器等工具）",okN===extLines.length?["正常","ok"]:["需處理","warn"]);
  }else add("核准工具包",yn(d.approvalExtensionInstalled,"已安裝","未安裝"),
    d.approvalExtensionInstalled?["正常","ok"]:["未安裝","warn"]);
  const mcp=d.mcp||{};
  const mcpN=Array.isArray(mcp.servers)?mcp.servers.length:(mcp.count??null);
  if(mcpN!==null)add("連接器",mcpN+" 個已連接的外部服務");
  const br=d.browser||{};
  add("瀏覽器",br.browserFound===false?"找不到 Chrome/Edge":(br.state==="running"?"運行中":"可用（未啟動）"),
    br.browserFound===false?["未就緒","warn"]:["正常","ok"]);
  const sq=d.sqlite||{};
  if(sq.available!==undefined||sq.version)add("本機資料",
    sq.available===false?("不可用"+(sq.hint?"（"+sq.hint+"）":"")):("可用"+(sq.version?" · SQLite "+sq.version:"")),
    sq.available===false?["不可用","bad"]:["正常","ok"]);
  add("資料存放位置",(d.home||"")+(d.homeExists===false?"（不存在）":""),
    d.homeExists===false?["異常","bad"]:null);
  const bd=d.bind||{};
  if(bd.addr)add("主 server 綁定",bd.addr+":"+(bd.port||"")+(bd.lanReachable?"（區網可達，靠隨機 token 保護）":"（只限本機）"),
    bd.valid===false?["不合法","bad"]:bd.lanReachable?["區網可達","warn"]:["只限本機","ok"]);
  add("待處理","待核准 "+(d.pendingApprovals||0)+" 件 · 未讀通知 "+(d.unreadInbox||0)+" 則");
  const bad=rows.some(r=>r.includes('pill bad')),warn=rows.some(r=>r.includes('pill warn'));
  return `<div class="card" style="margin:6px 0">
    <div class="row"><strong class="grow">${bad?"有項目需要處理":warn?"大致正常，有提醒事項":"一切正常"}</strong>
    <span class="pill ${bad?"bad":warn?"warn":"ok"}">${bad?"需處理":warn?"注意":"正常"}</span></div>
    <div style="margin-top:8px">${rows.join("")}</div>
    <details style="margin-top:10px"><summary class="muted small" style="cursor:pointer">技術細節（原始資料）</summary>
    <pre style="white-space:pre-wrap;font-size:12px;background:var(--muted-bg);padding:12px;border-radius:12px;max-height:320px;overflow:auto">${esc(JSON.stringify(d,null,2).slice(0,6000))}</pre></details></div>`;
}
/* v0.21 卡點一鍵修復：白話下一步 + 可複製指令。
   後端尚無重裝工具包的 HTTP API（只有 CLI install-extension），
   所以這裡給一鍵複製指令，不假裝能直接修好。 */
function fixStepsHtml(d){
  if(!d)return "";
  const steps=[];
  const pi=d.pi||{};
  if(d.demo||!pi.found)steps.push(["AI 引擎還沒接上",
    "先確認引擎程式已安裝，再重啟 Meowse；還是不行就跑下面這行檢查，把結果貼給管理員或回報問題。",
    "meowse doctor"]);
  const extLines=(Array.isArray(d.extensions)?d.extensions:[]).filter(x=>String(x).includes("："));
  const extBad=extLines.length?extLines.some(x=>!String(x).includes("已安裝")||String(x).includes("⚠️"))
    :d.approvalExtensionInstalled===false;
  if(extBad)steps.push(["助理工具包未就緒",
    "跑下面這行重裝工具包（排程、記憶、瀏覽器、核准），裝完重開對話生效。",
    "meowse install-extension"]);
  if(!d.modelsCount)steps.push(["還沒有可用模型",
    "引擎裡還沒設定模型；設定好後按「重新檢查」。檢查指令：","meowse doctor"]);
  const br=d.browser||{};
  if(br.browserFound===false)steps.push(["找不到瀏覽器",
    "需要 Chrome 或 Edge 才能幫你開網頁；裝好後到設定＞瀏覽器確認路徑。",null]);
  if(!steps.length)return `<p class="muted small" style="margin-top:10px">沒有卡點，可以直接開始聊天。</p>`;
  return `<h4 style="margin:16px 0 4px">下一步這樣修</h4>`+steps.map(([t,desc,cmd])=>
    `<p style="margin:10px 0 2px"><strong>${esc(t)}</strong></p>
     <p class="muted small" style="margin:0">${esc(desc)}</p>
     ${cmd?`<div class="fix-cmd"><code>${esc(cmd)}</code>
       <button class="btn" data-copy-cmd="${esc(cmd)}" aria-label="複製指令 ${esc(cmd)}">複製指令</button></div>`:""}`).join("");
}
function bindFixButtons(root){
  [...root.querySelectorAll("[data-copy-cmd]")].forEach(b=>b.onclick=async()=>{
    try{await writeClipboard(b.dataset.copyCmd);toast("已複製："+b.dataset.copyCmd)}
    catch(e){toast("複製失敗，請手動選取指令","error")}});
}
function openFixDialog(){
  modal(`<h2>一鍵檢查</h2><p class="muted small">檢查 AI 引擎、模型與工具包是否就緒；有卡點會直接告訴你下一步。</p>
    <div id="fixOut">${skeleton()}</div>
    <div class="row" style="justify-content:flex-end;margin-top:16px">
      <button class="btn" id="fixAgain">重新檢查</button>
      <button class="btn primary" onclick="closeModal()">關閉</button></div>`);
  const run=async()=>{
    const out=$("#fixOut");if(!out)return;setHtml(out,skeleton());
    try{const d=await get("/api/doctor");setHtml(out,doctorHtml(d)+fixStepsHtml(d));bindFixButtons(out)}
    catch(e){setHtml(out,errorCard(e.message));bindRetry(out,run)}};
  $("#fixAgain").onclick=run;guard(run());
}
const skeleton=()=>'<div class="skel" style="width:55%"></div><div class="skel"></div><div class="skel" style="width:80%"></div>';
