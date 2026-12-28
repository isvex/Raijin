(function(key,url,rules){
 'use strict';
 // Bounded procedural cosmetic filters (uBO `#?#` / ABP-style `:has-text`, `:min-text-length`, `:upward`). The rules are inert data already validated by the engine:
 // [[kind,arg],...] with a safe CSS selector first. Plain-text has-text only (a /regex/ argument disables that rule). The result is only `display:none !important` on
 // matching elements; no host messaging, no remote code. At most 128 rules and 500 candidates per rule; each coalesced drain has a soft 4 ms / 512-step budget.
 if(location.origin!==new URL(url).origin||!/^https?:$/.test(location.protocol))return; // the site, not the address: see native-generic.js
 const prior=window[key];if(prior&&prior.stop)prior.stop();
 const compiled=[];
 for(const rule of rules.slice(0,128)){
  if(!Array.isArray(rule)||!rule.length||rule[0][0]!=='css-selector')continue;
  let ok=true;const ops=[];let style=null;
  for(const [kind,arg] of rule.slice(1)){
   if(kind==='has-text'){if(/^\/.*\/[a-z]*$/.test(arg)){ok=false;break;}ops.push([0,arg]);}
   else if(kind==='min-text-length'){ops.push([1,+arg]);}
   else if(kind==='upward'){ops.push(/^[1-8]$/.test(arg)?[2,+arg]:[3,arg]);}
   else if(kind==='style'){style=String(arg).split(';').map(d=>d.split(':')).filter(p=>p.length===2&&/^[a-z-]+$/.test(p[0])).slice(0,8);if(!style.length){ok=false;break;}}
   else{ok=false;break;}
  }
  if(ok)compiled.push({base:rule[0][1],ops,style});
 }
 if(!compiled.length)return;
 const watchText=compiled.some(r=>r.ops.some(([kind])=>kind===0||kind===1));
 const attributes=new Set();
 function collectAttributes(selector){
  // Follow the bounded selector grammar for ordinary attributes and skip quoted values.
  for(const [token,name] of selector.matchAll(/\[\s*([a-zA-Z_-][\w-]*)(?:[^"'\x5b\x5d]|"[^"]*"|'[^']*')*\]|[.#]/g)){
   if(name){
    attributes.add(name); // SVG attributes can be case-sensitive.
    attributes.add(name.toLowerCase()); // HTML reports the folded name.
   }else attributes.add(token==='.'?'class':'id');
  }
 }
 for(const rule of compiled){
  collectAttributes(rule.base);
  for(const [kind,arg] of rule.ops)if(kind===3)collectAttributes(arg);
 }
 const watchAttributes=attributes.size!==0;
 const hidden=new WeakSet();let timer=null,observer=null,stopped=false,passes=0,spent=0,drains=0,visited=0,maxDrain=0,activeRules=compiled.length;
 let dirty=true,running=false,ruleIndex=-1,nodes=null,nodeIndex=0;
 const stop=()=>{stopped=true;if(timer!==null)clearTimeout(timer);timer=null;observer?.disconnect();observer=null;nodes=null;dirty=false;running=false;};
 function apply(rule,el){
    for(const [kind,arg] of rule.ops){
     if(!el)break;
     if(kind===0){if((el.textContent||'').indexOf(arg)<0)el=null;}
     else if(kind===1){if((el.textContent||'').length<arg)el=null;}
     else if(kind===2){for(let k=0;k<arg&&el;k++)el=el.parentElement;}
     else{try{el=el.parentElement&&el.parentElement.closest(arg);}catch{el=null;}}
    }
    if(!el||el===document.documentElement||el===document.body||hidden.has(el))return;
    hidden.add(el);if(rule.style){for(const [p,v] of rule.style)el.style.setProperty(p,v,'important');}else el.style.setProperty('display','none','important');
 }
 function drain(){
  timer=null;if(stopped)return;
  const began=performance.now();drains++;
  if(!running){dirty=false;running=true;ruleIndex=compiled.length-1;nodes=null;nodeIndex=0;}
  let budget=512;
  while(budget-->0&&performance.now()-began<4&&ruleIndex>=0){
   const rule=compiled[ruleIndex];
   if(!rule){ruleIndex--;continue;}
   if(nodes===null){
    try{const list=document.querySelectorAll(rule.base);nodes=[];for(let i=0;i<Math.min(list.length,500);i++)nodes.push(list[i]);}
    catch{compiled[ruleIndex]=null;ruleIndex--;if(--activeRules===0){spent+=performance.now()-began;stop();return;}continue;}
   }
   if(nodeIndex<nodes.length){apply(rule,nodes[nodeIndex++]);visited++;}
   if(nodeIndex===nodes.length){nodes=null;nodeIndex=0;ruleIndex--;}
  }
  if(ruleIndex<0){running=false;passes++;}
  const work=performance.now()-began;spent+=work;maxDrain=Math.max(maxDrain,work);
  // Mutations during a partial pass request one follow-up, never restart it.
  // Keep observing late changes instead of exhausting a lifetime pass allowance.
  if(running||dirty)schedule();
 }
 function schedule(){if(timer===null&&!stopped)timer=setTimeout(drain,passes<3?60:250);}
 window[key]={url,stop,get stopped(){return stopped;},stats:()=>({passes,drains,visited,workMilliseconds:spent,maxDrainMilliseconds:maxDrain,retainedCandidates:nodes?.length||0,pending:running||dirty,watchText,watchAttributes})};
 observer=new MutationObserver(()=>{if(stopped)return;dirty=true;schedule();});
 const options={childList:true,subtree:true,characterData:watchText};
 if(watchAttributes){options.attributes=true;options.attributeFilter=[...attributes];}
 observer.observe(document.documentElement,options);
 schedule();
})
