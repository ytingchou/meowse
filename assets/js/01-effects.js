"use strict";
/* ============ Meowse v0.7 — Muse 1:1 UI（信任修復＋工具二波＋常駐） ============ */
const $=s=>document.querySelector(s), $$=s=>[...document.querySelectorAll(s)];
/*fx-gate-start Phase5 副作用閘門：DOM 寫入/事件/計時器/瀏覽器 API
   只在這裡直接碰；呼叫點走 setHtml/fxOn/later 等，行為不變
   （setHtml/navigate 回傳寫入值，與原賦值表達式一致）。*/
const setHtml=(el,html)=>{el.innerHTML=html;return html};
const addHtml=(el,html)=>{el.innerHTML+=html;return el.innerHTML};
const getHtml=el=>el.innerHTML;
const insertHtml=(el,pos,html)=>el.insertAdjacentHTML(pos,html);
const appendTo=(el,child)=>el.appendChild(child);
const replaceKids=(el,...kids)=>el.replaceChildren(...kids);
const fxOn=(el,ev,fn,opt)=>el.addEventListener(ev,fn,opt);
const fxOff=(el,ev,fn,opt)=>el.removeEventListener(ev,fn,opt);
const mkEl=(tag,opt)=>document.createElement(tag,opt);
const byId=id=>document.getElementById(id);
const mkRange=()=>document.createRange();
const activeEl=()=>document.activeElement;
const docHidden=()=>document.hidden;
const docRoot=()=>document.documentElement;
const docBody=()=>document.body;
const setTitle=t=>{document.title=t;return t};
const later=(fn,ms,...a)=>setTimeout(fn,ms,...a);
const every=(fn,ms,...a)=>setInterval(fn,ms,...a);
const raf=fn=>requestAnimationFrame(fn);
const writeClipboard=t=>navigator.clipboard.writeText(t);
const canVibrate=()=>!!navigator.vibrate;
const vibrate=p=>navigator.vibrate(p);
const canShare=()=>!!navigator.share;
const shareVia=d=>navigator.share(d);
const mediaDevices=()=>navigator.mediaDevices;
const isOnline=()=>navigator.onLine;
const registerSW=p=>navigator.serviceWorker.register(p);
const navigate=url=>{location.href=url;return url};
const setWinHref=(win,url)=>{win.location.href=url;return url};
const reloadPage=()=>location.reload();
const replaceUrl=(...a)=>history.replaceState(...a);
const pushUrl=(...a)=>history.pushState(...a);
/* v0.24.7 捲動副作用走閘門：捲到底（平滑/直接）與設定捲動位置 */
const fxScrollToBottom=(el,smooth)=>{
  if(smooth&&el.scrollTo)el.scrollTo({top:el.scrollHeight,behavior:"smooth"});
  else el.scrollTop=el.scrollHeight;};
const fxScrollTop=(el,top)=>{el.scrollTop=top;return top};
const reducedMotion=()=>!!(window.matchMedia&&
  window.matchMedia("(prefers-reduced-motion: reduce)").matches);
const finePointer=()=>!!(window.matchMedia&&
  window.matchMedia("(pointer: fine)").matches);
const fxObserveResize=(el,fn)=>{
  if(!window.ResizeObserver)return null;
  const ro=new ResizeObserver(fn);ro.observe(el);return ro};
/* v0.24.8 懶載入本機 asset（如 Library MD/Mermaid 渲染器）：同 src 只載一次 */
const fxLoadedScripts={};
const loadScript=src=>fxLoadedScripts[src]||(fxLoadedScripts[src]=new Promise((res,rej)=>{
  const el=document.createElement("script");el.src=src;
  el.onload=()=>res();el.onerror=()=>rej(new Error("載入失敗："+src));
  document.head.appendChild(el)}));
/*fx-gate-end*/
let token=new URLSearchParams(location.search).get("token")||"";
const esc=s=>String(s??"").replace(/[&<>"']/g,c=>({"&":"&amp;","<":"&lt;",">":"&gt;",'"':"&quot;","'":"&#39;"}[c]));
/* v0.19.1 統一防重複送出：記住觸發按鈕/開關，api 進行中停用它，
   同一按鈕的第二次點擊在 capture 階段就擋下（async handler 不會重跑）。
   導覽/分頁/送出（停止）鈕不擋，切換與停止永遠可用。 */
let lastTrigger=null;
const triggerExempt=el=>!el||el.id==="sendBtn"||el.id==="stopBtn"||el.hasAttribute("data-nav")||
  el.hasAttribute("data-setpane")||el.hasAttribute("data-sptab")||
  el.closest("#modalOverlay")||el.closest("#palette");
fxOn(document,"click",e=>{
  const b=e.target.closest("button");
  if(b&&b.dataset.busy==="1"){e.preventDefault();e.stopPropagation();return}
  if(b&&!triggerExempt(b))lastTrigger=b;
},true);
fxOn(document,"change",e=>{
  const el=e.target;
  if(el&&(el.tagName==="SELECT"||(el.tagName==="INPUT"&&el.type==="checkbox"))&&!triggerExempt(el))lastTrigger=el;
},true);
function busyStart(el){
  if(!el||triggerExempt(el)||!el.isConnected)return null;
  if(!el.dataset.busyCount)el.dataset.busyWasDisabled=("disabled" in el&&el.disabled)?"1":"";
  el.dataset.busyCount=String((+el.dataset.busyCount||0)+1);
  el.dataset.busy="1";el.setAttribute("aria-busy","true");
  if("disabled" in el)el.disabled=true;
  return el;
}
function busyEnd(el){
  if(!el)return;
  const n=(+el.dataset.busyCount||1)-1;
  if(n>0){el.dataset.busyCount=String(n);return}
  delete el.dataset.busyCount;delete el.dataset.busy;el.removeAttribute("aria-busy");
  /* 還原進 busy 前的 disabled（原本停用的按鈕不可被 api 完成誤啟用） */
  if("disabled" in el&&el.isConnected)el.disabled=el.dataset.busyWasDisabled==="1";
  delete el.dataset.busyWasDisabled;
}
/* Phase4 副作用集中：fetch/window.open/localStorage/通知/EventSource
   只在這裡（effects）直接碰瀏覽器 API；呼叫點走 api/apiRaw/fetchRaw/
   openExternal/store/notify，行為與錯誤文案不變（store 不吞例外，
   原呼叫點的 try/catch 照舊）。 */
const fetchRaw=(path,opt)=>fetch(path,opt);
const apiRaw=(path,opt={})=>fetchRaw(path,{...opt,headers:{"Content-Type":"application/json","x-meowse-token":token,...(opt.headers||{})}});
async function api(path,opt={}){
  /* lastTrigger 只給「這次點擊引發的第一個 api」：消費後清空，
     之後 SSE/計時器引發的背景 api 不可再停用使用者上次點的按鈕 */
  const trigger=lastTrigger;lastTrigger=null;
  const busyEl=busyStart(trigger);
  try{
    const r=await apiRaw(path,opt);
    const t=await r.text();let d;try{d=JSON.parse(t)}catch(e){d={ok:false,error:t}}
    if(!r.ok){const e=new Error(d.error||("HTTP "+r.status));e.status=r.status;throw e}return d;
  }finally{busyEnd(busyEl)}
}
const get=p=>api(p), post=(p,b)=>api(p,{method:"POST",body:JSON.stringify(b||{})}),
      patch=(p,b)=>api(p,{method:"PATCH",body:JSON.stringify(b||{})}),
      put=(p,b)=>api(p,{method:"PUT",body:JSON.stringify(b||{})}),
      del=p=>api(p,{method:"DELETE"});
const fileUrl=path=>`/api/spaces/file?path=${encodeURIComponent(path)}&token=${encodeURIComponent(token)}`;
const store={get:k=>localStorage.getItem(k),set:(k,v)=>localStorage.setItem(k,v),
  remove:k=>localStorage.removeItem(k)};
const openExternal=(url,target)=>window.open(url,target);
const notifySupported=()=>"Notification"in window;
function notify(title,body){
  if(notifySupported()&&Notification.permission==="granted"&&docHidden()){
    try{new Notification(title,{body})}catch(e){}}}
const requestNotifyPermission=()=>Notification.requestPermission();
const openEventSource=url=>new EventSource(url);
function toast(msg,kind,action){
  /* v0.14 精巧通知：toast 可點直達（對話/面板/分頁）；同訊息短時間
     合併計數不洗版 */
  const box=$("#toasts");
  const existing=[...box.children].find(el=>el.dataset.msg===msg);
  if(existing){
    const n=(+existing.dataset.count||1)+1;existing.dataset.count=n;
    existing.textContent=`${msg}（×${n}）`;
    clearTimeout(existing._timer);
    existing._timer=later(()=>existing.remove(),3800);
    return;
  }
  const el=mkEl("div");el.className="toast"+(kind?" "+kind:"");
  el.setAttribute("role",kind==="error"?"alert":"status");
  el.setAttribute("aria-live",kind==="error"?"assertive":"polite");
  el.dataset.msg=msg;el.dataset.count=1;el.textContent=msg;
  if(action){
    el.style.cursor="pointer";el.title="點擊查看";
    el.onclick=()=>{el.remove();action()};
  }
  appendTo(box,el);el._timer=later(()=>el.remove(),action?6000:3800);
  if(kind!=="error"&&state.config&&state.config.notifications)
    notify(state.identity.assistantName||"喵斯",msg);}
function guard(p){return Promise.resolve(p).catch(e=>{toast(e.message||String(e),"error")})}
const fmtTime=ts=>ts?new Date(ts).toLocaleString("zh-TW",{month:"numeric",day:"numeric",hour:"2-digit",minute:"2-digit"}):"";
const fmtNum=n=>Number(n||0).toLocaleString("zh-TW");
