(function(key,url,selectors){
 'use strict';
 // The page may change its own address (pushState): it stays the same document on the same site, so only the site is compared. Raijin sends new rules when an address has others.
 if(location.origin!==new URL(url).origin || !/^https?:$/.test(location.protocol))return;
 const prior=window[key];if(prior?.url===url&&!prior.stopped)return;prior?.stop();
 // The index arrives packed ({s: "\n.a\n.b\n" sorted single-token selectors, c: [compound selectors]}) and is searched in place, so no array or Set of tens of thousands of strings is ever built;
 // an array (older producers) is still accepted and becomes a Set as before.
 const packed=!Array.isArray(selectors)&&selectors&&typeof selectors.s==='string';const text=packed?selectors.s:'';
 function packedIndex(){
  // Binary search over line starts of the sorted text, comparing character codes in place (no substrings).
  function order(at,tok){const n=tok.length;for(let i=0;;i++){const c=text.charCodeAt(at+i);if(i===n)return c===10?0:1;if(c===10)return -1;const d=c-tok.charCodeAt(i);if(d)return d;}}
  return{size:0,has(tok){let lo=0,hi=text.length-1;while(lo<hi){const mid=(lo+hi)>>1,a=text.lastIndexOf('\n',mid),b=text.indexOf('\n',a+1),r=order(a+1,tok);if(r===0)return true;if(r<0)lo=b;else hi=a;}return false;},clear(){}};
 }
 const began=performance.now(),index=packed?packedIndex():new Set(selectors),compounds=new Map(),seen=new Set(),matched=new Set(),roots=[];
 if(packed)selectors=Array.isArray(selectors.c)?selectors.c:[];
 // Compound rules are keyed by their leading class or id (`.a.b`, `#gdpr[data-x]`, `.ad > div` -> `.a`, `#gdpr`, `.ad`), as the engine keys them.
 const indexed=/^([.#][A-Za-z_][A-Za-z0-9_-]{0,127})(?![A-Za-z0-9_-])/;
 for(const selector of selectors){if(selector.length>512)continue;const rule=indexed.exec(selector);if(!rule||rule[1]===selector)continue;const previous=compounds.get(rule[1]);if(!previous)compounds.set(rule[1],selector);else if(Array.isArray(previous))previous.push(selector);else compounds.set(rule[1],[previous,selector]);}
 // This index is inert data. At most 256 encountered rules become CSS; no host messaging.
 const ROOT_LIMIT=128, SUBTREE_LIMIT=16384, SLICE_NODES=512, SLICE_MS=4, SEEN_LIMIT=4096;
 let walker=null,walked=0,timer=null,style=null,sheet=null,stopped=false,visits=0,scans=0,work=0,publishes=0,limited=false,compoundCount=0,waitingCount=0;
 selectors.length=0;selectors=null;
 const styleId=key+'-style';
 const valid=t=>/^[A-Za-z_][A-Za-z0-9_-]{0,127}$/.test(t);
 function enqueue(node,deep=true){
  if(!node||node.nodeType!==1)return;
  if(roots.length===ROOT_LIMIT){roots.shift();limited=true;}
  roots.push({node,deep});
 }
 function schedule(){if(timer===null&&!stopped)timer=setTimeout(drain,32);}
 function add(selector,compound=false){if(matched.has(selector))return;if(matched.size>=256||(compound&&compoundCount>=64)){limited=true;return;}matched.add(selector);if(compound)compoundCount++;}
 function token(prefix,value){
  if(!valid(value))return;
  const selector=prefix+value;
  if(seen.has(selector))return;
  // Bound the cache without preventing discovery of new tokens on a long-lived page.
  if(seen.size===SEEN_LIMIT)seen.delete(seen.values().next().value);
  seen.add(selector);
  if(index.has(selector))add(selector);
 }
 // A rule with a combinator (`.ad > div`) hides another element than the one carrying the key, so it is tested against the document, at most once per scan pass.
 const combinator=/[ >+~]/,triedThisPass=new Set();
 function test(el,rule){try{if(el.matches(rule))return true;if(!combinator.test(rule)||triedThisPass.has(rule))return false;triedThisPass.add(rule);return document.querySelector(rule)!==null;}catch{return false;}}
 // A rule that is its key plus attribute tests can start matching later without a class or id change (a player that gains data-state when it floats), which the observer
 // does not watch: publish it on sight and let CSS apply it. Bounded separately, and only for keys with few rules, so a shared anchor cannot spend the budget.
 // Only well-formed tests: a rule published unmatched is not checked by the browser first, and an open bracket or string would swallow the rules after it.
 const attributesOnly=/^[.#][A-Za-z0-9_-]+(?:\[[A-Za-z0-9_-]+(?:[~|^$*]?=(?:"[^"\\\]]*"|'[^'\\\]]*'|[A-Za-z_-][A-Za-z0-9_-]*))?(?: [is])?\])+$/;
 function publishWaiting(rules){if(rules.length>4)return;for(const rule of rules){if(waitingCount>=32||matched.size>=256)return;if(!matched.has(rule)&&attributesOnly.test(rule)){matched.add(rule);waitingCount++;}}}
 // A compound rule takes one of the 64 slots only when it actually matches; merely seeing a shared anchor (such as .ad) must not exhaust the budget.
 function conjunctions(prefix,value,el){if(compoundCount>=64||!valid(value))return;const extra=compounds.get(prefix+value);if(!extra)return;if(Array.isArray(extra)){publishWaiting(extra);for(const rule of extra){if(compoundCount>=64)return;if(!matched.has(rule)&&test(el,rule))add(rule,true);}}else{if(!matched.has(extra)&&test(el,extra))add(extra,true);else publishWaiting([extra]);}}
 function inspect(el){if(el.tagName==='STYLE'||el.tagName==='SCRIPT')return;const id=el.id||'';token('#',id);if(compounds.size)conjunctions('#',id,el);for(const c of el.classList||[]){token('.',c);if(compounds.size)conjunctions('.',c,el);}}
 function publish(){if(!matched.size)return;if(!style){style=document.createElement('style');style.id=styleId;(document.head||document.documentElement).appendChild(style);}const css=Array.from(matched,s=>s+'{display:none!important}').join('\n');if(style.textContent!==css){style.textContent=css;publishes++;adopt(css);}}
 // A page whose CSP forbids inline styles refuses the element (`sheet` stays null); a constructed stylesheet is outside that policy.
 function adopt(css){if(style.sheet!==null)return;try{sheet||=new CSSStyleSheet();sheet.replaceSync(css);if(!document.adoptedStyleSheets.includes(sheet))document.adoptedStyleSheets=[...document.adoptedStyleSheets,sheet];}catch{}}
 function drain(){
  timer=null;
  if(stopped)return;
  const start=performance.now(), previous=matched.size;
  let budget=SLICE_NODES;
  triedThisPass.clear();
  while(budget-->0&&performance.now()-start<SLICE_MS){
   if(walker){
    const node=walker.nextNode();
    if(!node){walker=null;continue;}
    inspect(node);
    visits++;
    // Retire this traversal only. The observer stays available for later mutations.
    if(++walked===SUBTREE_LIMIT){limited=true;walker=null;}
    continue;
   }
   const next=roots.shift();
   if(!next)break;
   if(!next.node.isConnected)continue;
   if(next.deep){walker=document.createTreeWalker(next.node,1);walked=1;}
   inspect(next.node);
   visits++;
  }
  scans++;
  if(previous!==matched.size)publish();
  work+=performance.now()-start;
  if(walker||roots.length)schedule();
 }
 const observer=new MutationObserver(records=>{
  if(stopped)return;
  // Read the newest changes first so a huge observer delivery cannot do unbounded
  // synchronous work or crowd out a late addition. Restore chronological order in the queue.
  if(records.length>ROOT_LIMIT)limited=true;
  const recent=[];
  let budget=ROOT_LIMIT;
  for(let i=records.length-1,first=Math.max(0,records.length-ROOT_LIMIT);i>=first;i--){
   const r=records[i];
   if(r.type==='attributes'){
    if(budget--===0){limited=true;break;}
    recent.push({node:r.target,deep:false});
   }else{
    const nodes=r.addedNodes;
    const count=Math.min(budget,nodes.length);
    for(let j=nodes.length-1;j>=nodes.length-count;j--)recent.push({node:nodes[j],deep:true});
    budget-=count;
    if(count<nodes.length){limited=true;break;}
   }
   if(budget===0){if(i>0)limited=true;break;}
  }
  for(let i=recent.length-1;i>=0;i--)enqueue(recent[i].node,recent[i].deep);
  if(roots.length)schedule();
 });
 function ready(){if(stopped)return;if(document.documentElement){observer.observe(document.documentElement,{childList:true,subtree:true,attributes:true,attributeFilter:['class','id']});enqueue(document.documentElement);drain();}}
 function stop(){if(stopped)return;stopped=true;observer.disconnect();if(timer!==null)clearTimeout(timer);timer=null;document.removeEventListener('DOMContentLoaded',ready);window.removeEventListener('pagehide',stop);style?.remove();style=null;if(sheet){try{document.adoptedStyleSheets=document.adoptedStyleSheets.filter(x=>x!==sheet);}catch{}sheet=null;}roots.length=0;walker=null;seen.clear();matched.clear();index.clear();compounds.clear();}
 const initializationMilliseconds=performance.now()-began;window[key]={url,get stopped(){return stopped;},stop,stats:()=>({indexEntries:index.size,seen:seen.size,matched:matched.size,queuedRoots:roots.length,visits,scans,publishes,limited,workMilliseconds:work,initializationMilliseconds,baitInIndex:index.has('.ad-banner-300x250'),baitTokenSeen:seen.has('.ad-banner-300x250'),baitMatched:matched.has('.ad-banner-300x250'),cssSelectorCount:matched.size,styleConnected:!!style?.isConnected,styleRemoved:publishes>0&&!document.getElementById(styleId),documentMatches:location.origin===new URL(url).origin,baitVisible:!!document.getElementById('generic-bait')&&getComputedStyle(document.getElementById('generic-bait')).display!=='none',styleCount:document.getElementById(styleId)?1:0})};
 window.addEventListener('pagehide',stop,{once:true});if(document.readyState==='loading')document.addEventListener('DOMContentLoaded',ready,{once:true});else ready();return window[key].stats();
})
