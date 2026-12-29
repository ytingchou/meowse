/* v0.24.9 Library Markdown + Mermaid 離線渲染器（懶載入 asset，
   不進主頁面 INDEX_HTML 首載；Library 內預覽懶載入、新分頁 MD 殼
   伺服器端內嵌同一份，sandbox opaque origin 下零 fetch）。
   為何不用官方 mermaid 函式庫：完整版 minified 約 2.5MB、gzip 約
   800KB，且 AGENTS 硬規則不新增外部依賴、公司內網連不到 CDN；
   改自製精簡子集渲染器（flowchart/graph、sequenceDiagram、stateDiagram
   基本形），不支援圖型誠實降級為程式碼區塊。安全：所有標籤 escape、
   raw HTML 不渲染、click/連結指令忽略、外部圖片 click-to-load，
   等同 mermaid securityLevel=strict 的收緊方向。純函式、無 DOM 副作用，
   可抽出以 node 真跑（tests/v248）。 */
"use strict";
const libEsc=s=>String(s??"").replace(/[&<>\"']/g,c=>({"&":"&amp;","<":"&lt;",">":"&gt;",'"':"&quot;","'":"&#39;"}[c]));
/* ---------- Mermaid 子集 ---------- */
function libMermaidLabel(raw){
  let s=String(raw||"").trim();
  s=s.replace(/^["']|["']$/g,"").replace(/<br\s*\/?>/gi," ").replace(/&quot;/g,'"');
  return s.slice(0,120);
}
function libMermaidNodes(){
  return {order:[],map:new Map()};
}
function libMermaidNode(st,id,label,shape){
  id=String(id).trim();
  if(!id)return null;
  let n=st.map.get(id);
  if(!n){n={id,label:label||id,shape:shape||"rect"};st.map.set(id,n);st.order.push(n)}
  else if(label){n.label=label;if(shape)n.shape=shape}
  return n;
}
/* 解析節點 token：A、A[標籤]、A(標籤)、A{標籤}、A((標籤))、A>標籤]、A[[標籤]] */
function libMermaidParseNode(tok,st){
  tok=String(tok||"").trim().replace(/;$/,"");
  const m=tok.match(/^([A-Za-z0-9_\-\u4e00-\u9fff]+)\s*(\[\[|\(\(|\[|\(|\{|>)([\s\S]*?)(\]\]|\)\)|\]|\)|\})?$/);
  if(m){
    const shape=m[2]==="{"?"diamond":(m[2]==="(("?"circle":(m[2]==="("?"round":"rect"));
    return libMermaidNode(st,m[1],libMermaidLabel(m[3]),shape);
  }
  const bare=tok.match(/^([A-Za-z0-9_\-\u4e00-\u9fff]+)$/);
  return bare?libMermaidNode(st,bare[1]):null;
}
const LIB_EDGE_RE=/\s*(?:-->\|([^|]*)\||--\s+([^-|>]+?)\s+-->|-\.->\|([^|]*)\||==>\|([^|]*)\||-->|---|-\.->|==>|--x|--o)\s*/;
function libMermaidFlow(lines,dir){
  const st=libMermaidNodes(),edges=[];
  for(let line of lines){
    line=line.trim();
    if(!line||line.startsWith("%%"))continue;
    if(/^(click|style|classDef|class|linkStyle|direction)\b/.test(line))continue;
    if(/^subgraph\b/.test(line)){
      const m=line.match(/^subgraph\s+(?:\w+\s*)?\[([^\]]*)\]/)||line.match(/^subgraph\s+(\S+)/);
      if(m)libMermaidNode(st,"__sg_"+st.order.length,libMermaidLabel(m[1]),"subgraph");
      continue;
    }
    if(line==="end")continue;
    const parts=line.split(LIB_EDGE_RE);
    // split 帶捕獲組：[node, label1,label2,label3,label4, node, ...]
    if(parts.length===1){libMermaidParseNode(line,st);continue}
    let prev=null,pendingLabel="";
    for(let i=0;i<parts.length;i++){
      const part=parts[i];
      if(part===undefined)continue;
      if(i%5!==0){if(part)pendingLabel=libMermaidLabel(part);continue}
      const node=libMermaidParseNode(part,st);
      if(prev&&node)edges.push({from:prev.id,to:node.id,label:pendingLabel});
      if(node)prev=node;
      pendingLabel="";
    }
  }
  if(!st.order.length)return "";
  // BFS 分層（環路以已訪保護；未連通節點自成一層接在後面）
  const layer=new Map(),adj=new Map();
  edges.forEach(e=>{if(!adj.has(e.from))adj.set(e.from,[]);adj.get(e.from).push(e.to)});
  const indeg=new Map(st.order.map(n=>[n.id,0]));
  edges.forEach(e=>indeg.set(e.to,(indeg.get(e.to)||0)+1));
  let queue=st.order.filter(n=>!indeg.get(n.id)).map(n=>n.id);
  if(!queue.length)queue=[st.order[0].id];
  queue.forEach(id=>layer.set(id,0));
  while(queue.length){
    const id=queue.shift(),lv=layer.get(id);
    for(const to of adj.get(id)||[]){
      if(!layer.has(to)||layer.get(to)<lv+1&&!edges.some(e=>e.from===to&&e.to===id)){
        if(!layer.has(to)){layer.set(to,lv+1);queue.push(to)}
      }
    }
  }
  let maxLv=Math.max(0,...layer.values());
  st.order.forEach(n=>{if(!layer.has(n.id))layer.set(n.id,++maxLv)});
  const horiz=(dir==="LR"||dir==="RL");
  const byLayer=new Map();
  st.order.forEach(n=>{const lv=layer.get(n.id);if(!byLayer.has(lv))byLayer.set(lv,[]);byLayer.get(lv).push(n)});
  const NW=170,NH=54,GX=36,GY=44;
  const layers=[...byLayer.keys()].sort((a,b)=>a-b);
  const maxInLayer=Math.max(...layers.map(l=>byLayer.get(l).length));
  const W=horiz?layers.length*(NW+GX)+GX:maxInLayer*(NW+GX)+GX;
  const H=horiz?maxInLayer*(NH+GY)+GY:layers.length*(NH+GY)+GY;
  const pos=new Map();
  layers.forEach((lv,li)=>{
    const nodes=byLayer.get(lv);
    nodes.forEach((n,i)=>{
      const main=GX+li*((horiz?NW:NH)+(horiz?GX:GY));
      const cross=(horiz?GY:GX)+i*((horiz?NH:NW)+(horiz?GY:GX))
        +((maxInLayer-nodes.length)*((horiz?NH:NW)+(horiz?GY:GX)))/2;
      pos.set(n.id,horiz?{x:main,y:cross}:{x:cross,y:main});
    });
  });
  const center=id=>{const p=pos.get(id);return{x:p.x+NW/2,y:p.y+NH/2}};
  let svg=`<svg class="lib-mermaid" viewBox="0 0 ${W} ${H}" width="${Math.min(W,860)}" role="img" xmlns="http://www.w3.org/2000/svg">`
    +`<defs><marker id="libArrow" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="7" markerHeight="7" orient="auto-start-reverse"><path d="M0 0L10 5L0 10z" fill="currentColor"/></marker></defs>`;
  for(const e of edges){
    if(!pos.has(e.from)||!pos.has(e.to))continue;
    const a=center(e.from),b=center(e.to);
    const x1=horiz?a.x+NW/2:a.x,y1=horiz?a.y:a.y+NH/2;
    const x2=horiz?b.x-NW/2:b.x,y2=horiz?b.y:b.y-NH/2;
    const back=horiz?x2<x1:y2<y1;
    svg+=back
      ?`<path d="M${x1} ${y1} C ${x1+(horiz?40:60)} ${y1}, ${x2+(horiz?40:60)} ${y2}, ${x2} ${y2}" fill="none" stroke="currentColor" marker-end="url(#libArrow)"/>`
      :`<line x1="${x1}" y1="${y1}" x2="${x2}" y2="${y2}" stroke="currentColor" marker-end="url(#libArrow)"/>`;
    if(e.label)svg+=`<text x="${(x1+x2)/2}" y="${(y1+y2)/2-4}" text-anchor="middle" font-size="12" fill="currentColor">${libEsc(e.label)}</text>`;
  }
  for(const n of st.order){
    const p=pos.get(n.id),cx=p.x+NW/2,cy=p.y+NH/2;
    if(n.shape==="diamond")
      svg+=`<polygon points="${cx},${p.y} ${p.x+NW},${cy} ${cx},${p.y+NH} ${p.x},${cy}" fill="none" stroke="currentColor"/>`;
    else if(n.shape==="circle")
      svg+=`<ellipse cx="${cx}" cy="${cy}" rx="${NW/2}" ry="${NH/2}" fill="none" stroke="currentColor"/>`;
    else
      svg+=`<rect x="${p.x}" y="${p.y}" width="${NW}" height="${NH}" rx="${n.shape==="round"?24:8}" fill="none" stroke="currentColor" ${n.shape==="subgraph"?'stroke-dasharray="5 4"':""}/>`;
    const label=n.label.length>22?n.label.slice(0,21)+"…":n.label;
    svg+=`<text x="${cx}" y="${cy+5}" text-anchor="middle" font-size="14" fill="currentColor">${libEsc(label)}</text>`;
  }
  return svg+"</svg>";
}
function libMermaidSequence(lines){
  const st=libMermaidNodes(),msgs=[];
  for(let line of lines){
    line=line.trim();
    if(!line||line.startsWith("%%"))continue;
    let m=line.match(/^(?:participant|actor)\s+(\S+)(?:\s+as\s+(.+))?$/);
    if(m){libMermaidNode(st,m[1],libMermaidLabel(m[2]||m[1]));continue}
    m=line.match(/^(\S+?)\s*(-->>|->>|-->|->|--x|-x)\s*(\S+?)\s*:\s*(.*)$/);
    if(m){
      libMermaidNode(st,m[1]);libMermaidNode(st,m[3]);
      msgs.push({from:m[1],to:m[3],label:libMermaidLabel(m[4]),dashed:m[2].startsWith("--")});
      continue;
    }
    if(/^Note\b/i.test(line)){
      const t=line.split(":").slice(1).join(":");
      if(t.trim())msgs.push({note:libMermaidLabel(t)});
    }
  }
  if(!st.order.length)return "";
  const colW=190,top=64,rowH=44;
  const W=Math.max(colW,st.order.length*colW),H=top+msgs.length*rowH+24;
  const x=id=>st.order.findIndex(n=>n.id===id)*colW+colW/2;
  let svg=`<svg class="lib-mermaid" viewBox="0 0 ${W} ${H}" width="${Math.min(W,860)}" role="img" xmlns="http://www.w3.org/2000/svg">`
    +`<defs><marker id="libArrow" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="7" markerHeight="7" orient="auto-start-reverse"><path d="M0 0L10 5L0 10z" fill="currentColor"/></marker></defs>`;
  for(const n of st.order){
    svg+=`<rect x="${x(n.id)-70}" y="10" width="140" height="38" rx="8" fill="none" stroke="currentColor"/>`
      +`<text x="${x(n.id)}" y="34" text-anchor="middle" font-size="14" fill="currentColor">${libEsc(n.label.slice(0,18))}</text>`
      +`<line x1="${x(n.id)}" y1="48" x2="${x(n.id)}" y2="${H-10}" stroke="currentColor" stroke-dasharray="4 4" opacity="0.5"/>`;
  }
  msgs.forEach((m,i)=>{
    const y=top+i*rowH+18;
    if(m.note){svg+=`<text x="${W/2}" y="${y}" text-anchor="middle" font-size="12" fill="currentColor">${libEsc(m.note)}</text>`;return}
    const x1=x(m.from),x2=x(m.to);
    svg+=`<line x1="${x1}" y1="${y}" x2="${x2}" y2="${y}" stroke="currentColor" ${m.dashed?'stroke-dasharray="6 4"':""} marker-end="url(#libArrow)"/>`
      +`<text x="${(x1+x2)/2}" y="${y-6}" text-anchor="middle" font-size="12" fill="currentColor">${libEsc(m.label.slice(0,40))}</text>`;
  });
  return svg+"</svg>";
}
function libMermaidSvg(src){
  const lines=String(src||"").split("\n");
  const head=(lines.find(l=>l.trim()&&!l.trim().startsWith("%%"))||"").trim();
  const rest=lines.slice(lines.indexOf(lines.find(l=>l.trim()===head))+1);
  let m=head.match(/^(?:flowchart|graph)\s+(TD|TB|LR|RL|BT)?/i);
  if(m)return libMermaidFlow(rest,(m[1]||"TD").toUpperCase()==="TB"?"TD":(m[1]||"TD").toUpperCase());
  if(/^sequenceDiagram/i.test(head))return libMermaidSequence(rest);
  if(/^stateDiagram/i.test(head))return libMermaidFlow(
    rest.map(l=>l.replace(/\[([^\]]*)\]/g,"[$1]")),"TD");
  return "";
}
/* ---------- Markdown（escape-first，raw HTML 不渲染） ---------- */
function libMdInline(s,base){
  // s 已 escape；先保護 inline code，避免內部被連結/強調規則改寫
  const codes=[];
  s=s.replace(/`([^`\n]+)`/g,(m,c)=>{codes.push(c);return "\u0001"+(codes.length-1)+"\u0001"});
  s=s.replace(/!\[([^\]]*)\]\(([^)\s]+)\)/g,(m,alt,url)=>{
    if(/^https?:\/\//i.test(url))
      return `<button type="button" class="btn" data-extimg="${url}" onclick="loadExternalImage(this)">載入外部圖片：${alt}</button>`;
    if(/^(data:image\/|blob:)/i.test(url))return `<img src="${url}" alt="${alt}" loading="lazy">`;
    if(/^[a-z][a-z0-9+.-]*:/i.test(url)||url.startsWith("//"))return libEsc(alt);
    const rel=url.replace(/^\.\//,"");
    return `<img src="${base||""}${rel}" alt="${alt}" loading="lazy" style="max-width:100%">`;
  });
  s=s.replace(/\[([^\]]+)\]\(([^)\s]+)\)/g,(m,text,url)=>{
    if(/^https?:\/\//i.test(url)||/^mailto:/i.test(url))
      return `<a href="${url}" target="_blank" rel="noopener noreferrer">${text}</a>`;
    if(/^[a-z][a-z0-9+.-]*:/i.test(url)||url.startsWith("//"))return text;
    if(url.startsWith("#"))return `<a href="${url}">${text}</a>`;
    return `<a href="${base||""}${url.replace(/^\.\//,"")}">${text}</a>`;
  });
  s=s.replace(/\*\*([^*]+)\*\*/g,"<strong>$1</strong>")
     .replace(/(^|[^*])\*([^*\n]+)\*/g,"$1<em>$2</em>")
     .replace(/~~([^~]+)~~/g,"<del>$1</del>");
  s=s.replace(/\u0001(\d+)\u0001/g,(m,i)=>`<code>${codes[+i]}</code>`);
  return s;
}
function libMdHtml(src,base){
  const lines=String(src||"").replace(/\r\n?/g,"\n").split("\n");
  let out="",i=0;
  const inline=t=>libMdInline(libEsc(t),base);
  while(i<lines.length){
    const line=lines[i];
    const fence=line.match(/^```(\w*)\s*$/);
    if(fence){
      const buf=[];i++;
      while(i<lines.length&&!/^```\s*$/.test(lines[i]))buf.push(lines[i++]);
      i++;
      const code=buf.join("\n");
      if(fence[1]==="mermaid"){
        const svg=libMermaidSvg(code);
        out+=svg?`<div class="lib-mermaid-wrap">${svg}</div>`
          :`<div class="lib-mermaid-unsupported">此 Mermaid 圖型尚未支援離線渲染，以下為原始碼：</div><pre><code>${libEsc(code)}</code></pre>`;
      }else{
        out+=`<pre><code>${libEsc(code)}</code></pre>`;
      }
      continue;
    }
    const h=line.match(/^(#{1,6})\s+(.*)$/);
    if(h){out+=`<h${h[1].length}>${inline(h[2])}</h${h[1].length}>`;i++;continue}
    if(/^\s*(-{3,}|\*{3,}|_{3,})\s*$/.test(line)){out+="<hr>";i++;continue}
    if(/^\|.*\|\s*$/.test(line.trim())&&i+1<lines.length&&/^\|?[\s:|-]+\|?$/.test(lines[i+1].trim())){
      const cells=l=>l.trim().replace(/^\||\|$/g,"").split("|").map(c=>c.trim());
      out+=`<div class="table-wrap"><table><tr>${cells(line).map(c=>`<th>${inline(c)}</th>`).join("")}</tr>`;
      i+=2;
      while(i<lines.length&&/^\|.*\|\s*$/.test(lines[i].trim())){
        out+=`<tr>${cells(lines[i]).map(c=>`<td>${inline(c)}</td>`).join("")}</tr>`;i++;
      }
      out+="</table></div>";continue;
    }
    if(/^\s*[-*+]\s+/.test(line)||/^\s*\d+[.)]\s+/.test(line)){
      const ordered=/^\s*\d+[.)]\s+/.test(line);
      out+=ordered?"<ol>":"<ul>";
      while(i<lines.length&&(/^\s*[-*+]\s+/.test(lines[i])||/^\s*\d+[.)]\s+/.test(lines[i]))){
        let item=lines[i].replace(/^\s*(?:[-*+]|\d+[.)])\s+/,"");
        item=item.replace(/^\[x\]\s*/i,"☑ ").replace(/^\[ \]\s*/,"☐ ");
        out+=`<li>${inline(item)}</li>`;i++;
      }
      out+=ordered?"</ol>":"</ul>";continue;
    }
    if(/^\s*>\s?/.test(line)){
      const buf=[];
      while(i<lines.length&&/^\s*>\s?/.test(lines[i]))buf.push(lines[i++].replace(/^\s*>\s?/,""));
      out+=`<blockquote>${buf.map(inline).join("<br>")}</blockquote>`;continue;
    }
    if(!line.trim()){i++;continue}
    const buf=[line.trim()];i++;
    while(i<lines.length&&lines[i].trim()&&!/^(#{1,6}\s|```|\s*[-*+]\s|\s*\d+[.)]\s|\s*>)/.test(lines[i])
      &&!/^\|.*\|\s*$/.test(lines[i].trim()))buf.push(lines[i++].trim());
    out+=`<p>${buf.map(inline).join("<br>")}</p>`;
  }
  return out;
}
if(typeof module!=="undefined"&&module.exports)module.exports={libMdHtml,libMermaidSvg};
