// Repairs what Chromium's website dark mode gets wrong on a light page that is being darkened (ADR 0096):
//  - content under a multiply blend turns black over a darkened card;
//  - small grey icons drawn with an image mask turn dark on dark;
//  - dark text on a mid-bright background, or on a large photograph, is turned pale although what is behind it stays.
// Elements are only marked and one style sheet does the work, on screen only and not under forced colours. The marker is a
// new random name in every document and nothing here names the browser. Work is budgeted: a fixed number of elements and of
// later batches, after which the watcher disconnects. Called with true it removes everything again.
(off=>{
  const started=performance.now(), LIMIT=12000, BATCHES=40, rule=/^\[(data-x[a-z0-9]+)="b"\]/;
  const nameIn=x=>{const r=x.cssRules[0]?.cssRules?.[0];const m=r&&rule.exec(r.cssText);return m&&m[1]};
  const sheetOf=root=>[...root.adoptedStyleSheets].find(nameIn);
  // This document, its open shadow roots and same-origin frames. Removing has no element limit, so nothing is left behind.
  const roots=(root,out,seen)=>{
    out.push(root);
    for(const e of root.querySelectorAll('*')){if(++seen.n>LIMIT&&!seen.all)break;
      if(e.shadowRoot)roots(e.shadowRoot,out,seen);
      else if(e.tagName==='IFRAME'){let d=null;try{d=e.contentDocument}catch{}if(d&&d.body)roots(d,out,seen);}}
    return out;
  };
  if(off){
    for(const root of roots(document,[],{n:0,all:true})){const sheet=sheetOf(root);if(!sheet)continue;const mark=nameIn(sheet);
      root.adoptedStyleSheets=root.adoptedStyleSheets.filter(x=>x!==sheet);for(const e of root.querySelectorAll('['+mark+']'))e.removeAttribute(mark);}
    return 'off';
  }
  if(!document.body)return 'no body';
  // A page that refuses forced colours is not darkened, so there is nothing to repair.
  if(/only\s+light/.test(document.querySelector('meta[name="color-scheme"]')?.content||''))return 'opted out';
  const old=sheetOf(document), mark=old?nameIn(old):'data-x'+Math.random().toString(36).slice(2,10);
  const css='@media screen and (forced-colors: none){['+mark+'="b"]{mix-blend-mode:normal!important;isolation:isolate!important}'   // Keeps the layer order the blend gave
    // The grey stays below the renderer's own darkening threshold, so it is painted as written.
    +'['+mark+'="m"]{background-color:#aaa6a0!important}'
    // "only light" tells the renderer to leave this element's own colours alone.
    +'['+mark+'="k"]{color-scheme:only light!important}}';
  const rgba=c=>{const m=/rgba?\((\d+), (\d+), (\d+)(?:, ([\d.]+))?/.exec(c);return m?[+m[1],+m[2],+m[3],m[4]===undefined?1:+m[4]]:null};
  const lum=c=>0.299*c[0]+0.587*c[1]+0.114*c[2];   // The renderer's brightness measure
  const solid=s=>{const c=rgba(s.backgroundColor);return c&&c[3]>0.5?c:null};
  // A large photograph painted behind the text, in view. Patterns, sprites and icons say nothing about brightness.
  const onPhoto=(e,r,view)=>{
    // Controls draw surfaces of their own that cannot be seen from outside them.
    if(e.closest('a,button,label,[role=button],[role=tab]'))return false;
    // The nearest filled ancestor must hold the photograph; a fill above the picture hides it from the text.
    let fill=e.parentElement;while(fill&&!solid(view.getComputedStyle(fill)))fill=fill.parentElement;
    if(r.bottom<=0||r.top>=view.innerHeight||r.right<=0||r.left>=view.innerWidth)return false;
    let under=null;
    for(const u of e.ownerDocument.elementsFromPoint(r.left+Math.min(r.width/2,40),r.top+r.height/2)){
      if(u===e||e.contains(u))continue;const s=view.getComputedStyle(u);
      if(u.tagName==='IMG'&&u.naturalWidth>=600&&!/\.svg(\?|$)/i.test(u.currentSrc)){const q=u.getBoundingClientRect();
        return (!fill||fill.contains(u))&&q.width>=view.innerWidth*0.5&&q.left<=r.left+2&&q.top<=r.top+2&&q.bottom>=r.bottom-2&&(!under||under.contains(u));}
      if(solid(s)){if(!u.contains(e))return false;under=under||u;}
    }
    return false;
  };
  // The renderer lightens text of brightness 150 or less, but leaves backgrounds below 205 as they are.
  const staysReadable=(e,s,view)=>{
    const c=rgba(s.color);if(!c||lum(c)>150)return false;
    let text=false;for(const n of e.childNodes)if(n.nodeType===3&&n.textContent.trim().length>1){text=true;break}
    if(!text)return false;
    // color-scheme is inherited, so only mark an element whose children are plain inline text.
    for(const k of e.children){const t=view.getComputedStyle(k);if(t.display!=='inline'||solid(t))return false;}
    const r=e.getBoundingClientRect();if(!r.width||!r.height)return false;
    // A photograph is looked for first: a section's white fill lies under its picture.
    if(!solid(s)&&onPhoto(e,r,view))return true;
    for(let a=e;a&&a.nodeType===1;a=a.parentElement){const t=view.getComputedStyle(a),bg=solid(t);
      if(t.backgroundImage!=='none')return false;
      if(bg){const l=lum(bg);return l<205&&l-lum(c)>=80;}}
    return false;
  };
  const count={blend:0,mask:0,keep:0};
  const look=e=>{
    const view=e.ownerDocument.defaultView;if(!view)return;const s=view.getComputedStyle(e);
    if(s.mixBlendMode==='multiply'||s.mixBlendMode==='darken'||s.mixBlendMode==='color-burn'){
      // An element with its own fill is a tint laid over something; unblending it would hide what is underneath.
      if(s.backgroundImage==='none'&&/^rgba\(.*, 0\)$/.test(s.backgroundColor)){e.setAttribute(mark,'b');count.blend++;}
    }else if(String(s.maskImage+s.webkitMaskImage).includes('url(')){
      // Neutral dark greys only: a coloured icon carries meaning. Icon-sized and shown: a hidden one has no size to judge.
      const c=solid(s);if(c&&Math.max(c[0],c[1],c[2])-Math.min(c[0],c[1],c[2])<40&&lum(c)<110){const r=e.getBoundingClientRect();if(r.width>0&&r.height>0&&r.width<=200&&r.height<=64){e.setAttribute(mark,'m');count.mask++;}}
    }else if(staysReadable(e,s,view)){e.setAttribute(mark,'k');count.keep++;}
  };
  const adopt=root=>{if(sheetOf(root))return;const doc=root.nodeType===9?root:root.ownerDocument;const sheet=new doc.defaultView.CSSStyleSheet();sheet.replaceSync(css);root.adoptedStyleSheets=[...root.adoptedStyleSheets,sheet];};
  // The work is done in short slices so that a large page stays responsive.
  let spent=0,next=0,busy=false,pending=[];
  const drain=()=>{
    busy=false;if(!sheetOf(document)){pending=[];next=0;return;}
    const end=performance.now()+12;
    while(next<pending.length&&spent<LIMIT){const e=pending[next++];spent++;if(e.isConnected)look(e);if(performance.now()>end){busy=true;setTimeout(drain,0);return;}}
    pending=[];next=0;
  };
  const walk=list=>{for(const e of list){if(pending.length-next>=LIMIT)break;pending.push(e);}if(!busy)drain();};
  for(const root of roots(document,[],{n:0})){adopt(root);for(const e of (root.body||root).querySelectorAll('*')){if(pending.length>=LIMIT)break;pending.push(e);}}
  drain();
  if(!old){
    // Content the page adds afterwards. The watcher ends itself: when the budget is spent or the repairs were removed.
    let queue=[],batches=0,waiting=false;
    const watch=new MutationObserver(records=>{
      for(const m of records)for(const n of m.addedNodes)if(n.nodeType===1&&queue.length<200)queue.push(n);
      if(waiting||!queue.length)return;waiting=true;
      setTimeout(()=>{waiting=false;const nodes=queue;queue=[];
        if(!sheetOf(document)||++batches>BATCHES||spent>=LIMIT){watch.disconnect();return;}
        for(const n of nodes)if(n.isConnected){walk([n]);walk(n.querySelectorAll('*'));}
      },500);
    });
    watch.observe(document.body,{childList:true,subtree:true});
    // A page brought back by Back or Forward may no longer be darkened; drop the repairs and let the next look decide.
    addEventListener('pageshow',ev=>{if(!ev.persisted)return;watch.disconnect();for(const root of roots(document,[],{n:0,all:true})){const sheet=sheetOf(root);if(!sheet)continue;root.adoptedStyleSheets=root.adoptedStyleSheets.filter(x=>x!==sheet);for(const e of root.querySelectorAll('['+mark+']'))e.removeAttribute(mark);}},{once:true});
  }
  return JSON.stringify({...count,seen:spent,ms:Math.round(performance.now()-started)});
})
