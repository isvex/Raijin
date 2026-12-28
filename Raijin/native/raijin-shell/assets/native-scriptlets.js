(function(key,version,rules,bypass,paused,hostIndex){
 'use strict';
 // Natives captured before any trap can replace a global: a trap on `Object` or `Object.prototype` must never re-enter itself through the helpers it uses.
 const gopd=Object.getOwnPropertyDescriptor,dpr=Object.defineProperty,gpo=Object.getPrototypeOf;
 const BUILTIN=new Set(['Object','Array','Function','String','Number','Boolean','Symbol','Math','JSON','Reflect','Promise','Date','RegExp','Map','Set','WeakMap','WeakSet','Error','Proxy','Intl','URL','Event','EventTarget','Node','Element','HTMLElement','XMLHttpRequest','document','navigator','location','history','console','performance','screen','localStorage','sessionStorage']);
 // A rule needle is plain text or a linear-time /pattern/; delays are N or a range A-B.
 const needleCache=new Map();
 function needleMatches(needle,text){let f=needleCache.get(needle);if(f===undefined){f=matcher(needle)||false;needleCache.set(needle,f);}return f?f(text):false;}
 function delayOk(spec,delay){if(!spec)return true;const m=/^(\d+)-(\d+)$/.exec(spec);if(m){const d=+delay;return d>=+m[1]&&d<=+m[2];}return spec===delay;}
 const began=performance.now();const NativeFn=Function,NativeRegex=RegExp,regexExec=RegExp.prototype.exec,regexTest=Function.prototype.call.bind(RegExp.prototype.test);
 // Linear-time regular expressions for list data (Thompson NFA simulation, no backtracking, no lookaround, no back-references): a list pattern can never hang the page. Anything outside
 // the supported subset makes the rule be ignored (compile returns null). Supports literals, `.`, classes, \d \w \s (and negations), escapes, groups (also (?:)), `|`, `? * + {n,m}`, `^`, `$`, flag `i`.
 function safeRegex(src,flags){
  if(typeof src!=='string'||src.length>512||(flags&&flags!=='i'))return null;const ci=flags==='i';let pos=0,repeats=false;
  const fail=()=>{throw 0;};
  const cls=(c)=>{const w=[[48,57],[65,90],[95,95],[97,122]];return c==='d'?[[48,57]]:c==='w'?w:c==='s'?[[9,13],[32,32],[160,160]]:null;};
  const neg=(rs)=>{const out=[];let lo=0;for(const [a,b] of rs.slice().sort((x,y)=>x[0]-y[0])){if(a>lo)out.push([lo,a-1]);lo=Math.max(lo,b+1);}out.push([lo,0x10FFFF]);return out;};
  const fold=(c)=>ci?c.toLowerCase():c;
  function parseAlt(){const alts=[parseSeq()];while(src[pos]==='|'){pos++;alts.push(parseSeq());}return alts.length===1?alts[0]:{t:'alt',a:alts};}
  function parseSeq(){const items=[];while(pos<src.length&&src[pos]!=='|'&&src[pos]!==')'){let atom=parseAtom();let q=src[pos];
    if(q==='?'||q==='*'||q==='+'){repeats=true;pos++;atom={t:'rep',n:atom,min:q==='+'?1:0,max:q==='?'?1:Infinity};if(src[pos]==='?')pos++;}
    else if(q==='{'){repeats=true;const m=/^\{(\d{1,2})(,(\d{0,2}))?\}/.exec(src.slice(pos));if(!m)fail();pos+=m[0].length;const min=+m[1],max=m[2]===undefined?min:(m[3]===''?Infinity:+m[3]);if(max<min||(max!==Infinity&&max>20)||min>20)fail();atom={t:'rep',n:atom,min,max};if(src[pos]==='?')pos++;}
    items.push(atom);}return{t:'seq',a:items};}
  function parseAtom(){const c=src[pos++];
   if(c==='('){if(src[pos]==='?'){if(src.slice(pos,pos+2)!=='?:')fail();pos+=2;}const n=parseAlt();if(src[pos++]!==')')fail();return n;}
   if(c==='.')return{t:'any'};if(c==='^')return{t:'bol'};if(c==='$')return{t:'eol'};
   if(c==='['){let negate=false,rs=[];if(src[pos]==='^'){negate=true;pos++;}let first=true;
    while(pos<src.length&&(src[pos]!==']'||first)){first=false;let a=src[pos++];if(a==='\\'){const e=src[pos++];const k=cls(e&&e.toLowerCase());if(k){rs.push(...(e===e.toLowerCase()?k:neg(k)));continue;}a=e==='n'?'\n':e==='t'?'\t':e;if(!e)fail();}
     if(src[pos]==='-'&&src[pos+1]!==']'&&pos+1<src.length){pos++;let b=src[pos++];if(b==='\\')b=src[pos++];if(!b||b.codePointAt(0)<a.codePointAt(0))fail();rs.push([a.codePointAt(0),b.codePointAt(0)]);}else rs.push([a.codePointAt(0),a.codePointAt(0)]);}
    if(src[pos++]!==']')fail();if(ci)rs=rs.concat(rs.filter(([x,y])=>y-x<200).flatMap(([x,y])=>{const o=[];for(let i=x;i<=y;i++){const ch=String.fromCharCode(i);const u=ch.toUpperCase(),l=ch.toLowerCase();if(u!==ch)o.push([u.codePointAt(0),u.codePointAt(0)]);if(l!==ch)o.push([l.codePointAt(0),l.codePointAt(0)]);}return o;}));
    return{t:'set',r:negate?neg(rs):rs};}
   if(c==='\\'){const e=src[pos++];if(!e)fail();const k=cls(e.toLowerCase());if(k)return{t:'set',r:e===e.toLowerCase()?k:neg(k)};
    if(/[1-9bBkpPuxcA-Za-z]/.test(e)&&!/[nt]/.test(e))fail();return{t:'char',c:fold(e==='n'?'\n':e==='t'?'\t':e)};}
   if('*+?{)'.includes(c)||c===undefined)fail();return{t:'char',c:fold(c)};}
  let ast;try{ast=parseAlt();if(pos!==src.length)fail();}catch{return null;}
  // Without any repetition the engine's own matcher cannot backtrack for long either, and it is about 150 times faster on a large inline script (300 KB: 0.2 ms, not 30).
  if(!repeats)try{const re=new NativeRegex(src,ci?'i':'');re.exec=regexExec;return{test:text=>regexTest(re,text)};}catch{return null;}
  const states=[];const S=(s)=>{states.push(s);return states.length-1;};
  // fragment: {start, outs:[state indexes whose .next must be patched]}
  function build(n){
   switch(n.t){
    case'char':{const s=S({k:'c',c:n.c,next:-1});return{start:s,outs:[[s,'next']]};}
    case'any':{const s=S({k:'any',next:-1});return{start:s,outs:[[s,'next']]};}
    case'set':{const s=S({k:'set',r:n.r,next:-1});return{start:s,outs:[[s,'next']]};}
    case'bol':{const s=S({k:'bol',next:-1});return{start:s,outs:[[s,'next']]};}
    case'eol':{const s=S({k:'eol',next:-1});return{start:s,outs:[[s,'next']]};}
    case'seq':{if(!n.a.length){const s=S({k:'eps',next:-1});return{start:s,outs:[[s,'next']]};}let f=build(n.a[0]);for(let i=1;i<n.a.length;i++){const g=build(n.a[i]);for(const [s,k] of f.outs)states[s][k]=g.start;f={start:f.start,outs:g.outs};}return f;}
    case'alt':{const fs=n.a.map(build);let start=fs[fs.length-1].start,outs=fs[fs.length-1].outs.slice();for(let i=fs.length-2;i>=0;i--){const s=S({k:'split',a:fs[i].start,b:start});start=s;outs=outs.concat(fs[i].outs);}return{start,outs};}
    case'rep':{const copies=[];const need=n.max===Infinity?n.min+1:n.max;if(need>40)fail();
     let first=null,outs=[];const parts=[];
     for(let i=0;i<n.min;i++)parts.push(build(n.n));
     if(n.max===Infinity){const g=build(n.n);const sp=S({k:'split',a:g.start,b:-1});for(const [s,k] of g.outs)states[s][k]=sp;parts.push({start:sp,outs:[[sp,'b']]});}
     else{for(let i=n.min;i<n.max;i++){const g=build(n.n);const sp=S({k:'split',a:g.start,b:-1});parts.push({start:sp,outs:g.outs.concat([[sp,'b']]),opt:true});}}
     if(!parts.length){const s=S({k:'eps',next:-1});return{start:s,outs:[[s,'next']]};}
     let f=parts[0];for(let i=1;i<parts.length;i++){const g=parts[i];for(const [s,k] of f.outs)states[s][k]=g.start;f={start:f.start,outs:g.outs};}
     return f;}
   }
  }
  let frag;try{frag=build(ast);}catch{return null;}if(states.length>3000)return null;
  const m=S({k:'match'});for(const [s,k] of frag.outs)states[s][k]=m;const start=frag.start;
  const inSet=(r,cp)=>{for(const [a,b] of r)if(cp>=a&&cp<=b)return true;return false;};
  const seen=new Int32Array(states.length);let stamp=0;
  function closure(list,pos0,len){const st=++stamp;const stack=list.slice();const out=[];while(stack.length){const i=stack.pop();if(seen[i]===st)continue;seen[i]=st;const s=states[i];
    if(s.k==='split'){stack.push(s.a,s.b);}else if(s.k==='eps'){stack.push(s.next);}else if(s.k==='bol'){if(pos0===0)stack.push(s.next);}else if(s.k==='eol'){if(pos0===len)stack.push(s.next);}else out.push(i);}return out;}
  return{test(text){const len=text.length;let cur=closure([start],0,len);
   for(let p=0;p<=len;p++){if(cur.some(i=>states[i].k==='match'))return true;if(p===len)break;const ch=text[p];const cp=text.codePointAt(p);const cf=ci?ch.toLowerCase():ch;const nextList=[];
    for(const i of cur){const s=states[i];if(s.k==='c'){if(s.c===cf)nextList.push(s.next);}else if(s.k==='any'){if(ch!=='\n')nextList.push(s.next);}else if(s.k==='set'){if(inSet(s.r,cp)||(ci&&(inSet(s.r,ch.toUpperCase().codePointAt(0))||inSet(s.r,ch.toLowerCase().codePointAt(0)))))nextList.push(s.next);}}
    cur=closure(nextList.concat([start]),p+1,len);}
   return cur.some(i=>states[i].k==='match');}};
 }
 // Original bounded implementation. List data never becomes source or a regular expression.
 // A same-site frame can be given this script only on its temporary blank document, whose window the real page then reuses (the engine does not run it again).
 // The blank or srcdoc frame therefore takes its parent's address: what is set on the window and its prototypes here is what the real page has.
 const location=(()=>{const own=window.location;if(own.protocol==='about:'&&window.parent!==window){try{if(window.parent.location.hostname)return window.parent.location;}catch{}}return own;})();
 if(!/^https?:$/.test(location.protocol))return;
 // Global Privacy Control, the page-side half (the Sec-GPC request header is added by the shell): sites that read navigator.globalPrivacyControl see an opt-out.
 try{Object.defineProperty(Navigator.prototype,'globalPrivacyControl',{get(){return true},configurable:true,enumerable:true})}catch{}
// Web APIs stay exactly as in Edge (owner, 2026-12-21: no robot CAPTCHAs). Deleting PressureObserver, IdleDetector, Private State Tokens and the keyboard map
// (uBO's `$permissions` rules, here until 0.10.232) made the page-visible feature set differ from the Edge version Raijin reports, a bot signal
// (Measure-BotChecks.ps1 + Compare-BotChecks.ps1). Idle detection still needs a permission Raijin refuses.
 const prior=window[key];if(prior?.version===version&&!prior.stopped)return;prior?.stopTree();
 const matchHost=(host,domain)=>host===domain||host.endsWith('.'+domain);
 const host=location.hostname.toLowerCase().replace(/\.$/,'');
 // YouTube players (including ones embedded on other sites) get the built-in ad guard below, independent of list rules.
 const youtube=['youtube.com','youtube-nocookie.com'].some(d=>matchHost(host,d));
 let parent=null,topOrigin=location.origin,crossFrame=false;
 // A frame of another origin (an embedded player or ad frame) runs on its own: it asks the shell for its own host's rules, so only hosts that rules name cost anything (one Bloom test per frame).
 const ancestors=[];try{for(const o of (location.ancestorOrigins||[])){const h=new URL(o).hostname.toLowerCase().replace(/\.$/,'');if(h&&ancestors.length<8)ancestors.push(h);}}catch{}
 if(window!==top){
  try{if(location.origin!==top.location.origin)throw 0;parent=top[key];topOrigin=top.location.origin;if(!parent||parent.stopped||parent.frames.size>=4)return;}
  catch{crossFrame=true;parent=null;topOrigin=location.ancestorOrigins?.[location.ancestorOrigins.length-1]??'';}
 }
 const allowed=!paused&&!bypass.includes(location.origin)&&!bypass.includes(topOrigin);
 // `name.*` (an entity) stands for that name under any public suffix: one suffix label, or two when the first is a common second-level label (co.uk, com.au).
 const SECOND_LEVEL=new Set(['co','com','org','net','gov','edu','ac','or','ne','go','gob','nom']);
 function matchEntity(host,entity){const name=entity.slice(0,-2),n=name.split('.').length,labels=host.split('.');for(let i=0;i+n<labels.length;i++){if(labels.slice(i,i+n).join('.')!==name)continue;const rest=labels.length-(i+n);if(rest===1||(rest===2&&SECOND_LEVEL.has(labels[i+n])))return true;}return false;}
 const matchAny=(host,d)=>d.endsWith('.*')?matchEntity(host,d):matchHost(host,d);
 // `host>>` (uBO): the rule also applies to a frame that has `host` among its ancestors; an exclusion that matches an ancestor cancels such a rule.
 function applies(domains){if(!domains)return true;const parts=domains.split(',');let included=parts.every(p=>p[0]==='~');const anc=parts.some(p=>p.endsWith('>>'));for(const part of parts){if(part[0]==='~'){const d=part.slice(1);if(matchAny(host,d)||(anc&&ancestors.some(a=>matchAny(a,d))))return false;}else if(part.endsWith('>>')){const d=part.slice(0,-2);if(matchAny(host,d)||ancestors.some(a=>matchAny(a,d)))included=true;}else if(matchAny(host,part))included=true;}return included;}
 // The rules arrive as one JSON string with a newline-delimited index of the hosts they name: pages on other hosts never parse it (parsing 300 KB in every frame would cost more than the rules save).
 // Registered mode: `rules` is null and `hostIndex` is a Bloom filter ({m: bits, b: 6 bits per character offset by 48}) of every host the rules name. Only a page whose host, a parent of it or an
 // entity of it may be listed asks the shell for the rules of its own host, with one same-origin synchronous request that the shell answers locally (nothing reaches the network); a failed
 // request, a policy that forbids it or a false positive simply leaves the page without rules. The document therefore carries a few dozen KB however many rules exist.
 if(rules===null&&hostIndex&&typeof hostIndex==='object'){
  let hit=youtube&&allowed;
  if(!hit&&allowed&&(parent||window===top||crossFrame)){
   const fnv=t=>{let h=0x811c9dc5;for(let i=0;i<t.length;i++){h^=t.charCodeAt(i);h=Math.imul(h,0x01000193)>>>0;}return h>>>0;};
   const has=t=>{const a=fnv(t),b=fnv(t+'#');for(let i=0;i<4;i++){const p=(a+i*b)%hostIndex.m;if(!(((hostIndex.b.charCodeAt((p/6)|0)-48)>>(p%6))&1))return false;}return true;};
   const labels=host.split('.');
   for(let i=0;i<labels.length-1&&!hit;i++){hit=has(labels.slice(i).join('.'));for(let k=1;k<=3&&!hit&&i+k<labels.length;k++)hit=has(labels.slice(i,i+k).join('.')+'.*');}
   // rules written `host>>` name an ancestor: their keys carry a `>>` prefix in the filter
   for(const a of ancestors){if(hit)break;const al=a.split('.');for(let i=0;i<al.length-1&&!hit;i++){hit=has('>>'+al.slice(i).join('.'));for(let k=1;k<=3&&!hit&&i+k<al.length;k++)hit=has('>>'+al.slice(i,i+k).join('.')+'.*');}}
  }
  rules=[];hostIndex=null;
  if(hit){try{const x=new XMLHttpRequest();x.open('GET','/__raijin/rules?v='+encodeURIComponent(version)+(ancestors.length?'&a='+encodeURIComponent(ancestors.join(',')):''),false);x.send();if(x.status===200)rules=JSON.parse(x.responseText);}catch{}}
 }
 if(typeof rules==="string"){if(!youtube&&typeof hostIndex==="string"){const labels=host.split(".");let hit=false;for(let i=0;i<labels.length-1&&!hit;i++){hit=hostIndex.includes("\n"+labels.slice(i).join(".")+"\n");for(let k=1;k<=3&&!hit&&i+k<labels.length;k++)hit=hostIndex.includes("\n"+labels.slice(i,i+k).join(".")+".*\n");}if(!hit)rules="[]";}rules=JSON.parse(rules);}
 // The registered script carries rules as compact arrays [domains, action, needle, attr, selector, chain, exception] (smaller to lex in every document); objects are still accepted.
 if(Array.isArray(rules))rules=rules.map(r=>Array.isArray(r)?{Domains:r[0],Action:r[1],Needle:r[2],Attr:r[3],Selector:r[4],Chain:r[5],Exception:r[6]===1}:r);
 if(crossFrame&&!youtube&&!rules.length)return;
 const selected=allowed&&(parent||window===top||crossFrame)?rules.filter(r=>applies(r.Domains)):[];
 const sameRule=(e,r)=>e.Action===r.Action&&(r.Action==="rmel"?e.Selector===r.Selector&&e.Needle===r.Needle:r.Action==="aopr"||r.Action==="aopw"||r.Action==="acs"||r.Action==="set"?(!e.Chain||(e.Chain===r.Chain&&(!e.Needle||e.Needle===r.Needle))):r.Action==="ra"?(!e.Attr||(e.Attr===r.Attr&&(!e.Selector||e.Selector===r.Selector))):(!e.Needle||e.Needle===r.Needle));
 const effective=selected.filter(r=>!r.Exception&&!selected.some(e=>e.Exception&&sameRule(e,r)));
 const fetchRules=effective.filter(r=>r.Action==='no-fetch-if').map(r=>r.Needle),xhrRules=effective.filter(r=>r.Action==='no-xhr-if').map(r=>r.Needle);
 const fetchBodies=effective.filter(r=>r.Action==='tprevfetch'&&r.Needle).map(r=>[r.Needle,r.Attr]),xhrBodies=effective.filter(r=>r.Action==='tprevxhr'&&r.Needle).map(r=>[r.Needle,r.Attr]);
 const raRules=effective.filter(r=>r.Action==="ra");
 const guardYouTube=youtube&&allowed;
 const abortAny=effective.some(r=>r.Action==="rmel"||r.Action==="aopr"||r.Action==="aopw"||r.Action==="acs"||r.Action==="rmnt"||r.Action==="set"||r.Action==="nostif"||r.Action==="nosiif"||r.Action==="aeld"||["aost","nowebrtc","noeval","setls","setss","rmck","jprune","rpnt","hrefsan","noevalif","setck","nanosib","nanostb","nobab","nofab","popads","tsetck","tprevfetch","tprevxhr","norafif","libcode"].includes(r.Action));
 if(!fetchRules.length&&!xhrRules.length&&!raRules.length&&!abortAny&&!guardYouTube)return;
 const state={version,stopped:false,libraryRan:prior?.libraryRan===true,frames:new Set(),stopTree,stats:()=>({rules:fetchRules.length+xhrRules.length+raRules.length+abortRules.length,fetchBlocked,xhrBlocked,youtubePruned,attributesRemoved:raRemoved,nodesCleared:rmntCleared,abortsArmed:abortArmed,constantsSet:constArmed,timersDefused:timersDefused,timersBoosted:timersBoosted,listenersDropped:listenersDropped,jsonPruned:jsonPruned,stopped:state.stopped,frames:state.frames.size,initializationMilliseconds})};
 window[key]=state;if(parent)parent.frames.add(state);
 rules=null;let fetchBlocked=0,xhrBlocked=0,youtubePruned=0,raRemoved=0,abortArmed=0,constArmed=0,timersDefused=0,timersBoosted=0,listenersDropped=0,jsonPruned=0;
 // Reversible native hooks are restored in reverse installation order, only while still owned. Page replacements are never overwritten.
 let hookRestores=null;
 const ownHook=(owner,name,original,wrapped)=>{owner[name]=wrapped;if(owner[name]===wrapped)(hookRestores??=[]).push([owner,name,original,wrapped]);};
 const restoreHooks=()=>{if(!hookRestores)return;for(let i=hookRestores.length-1;i>=0;i--){const [owner,name,original,wrapped]=hookRestores[i];try{if(owner[name]===wrapped)owner[name]=original;}catch{}}hookRestores=null;};
 // Reviewed actions `nostif`/`nosiif` (setTimeout/setInterval with a callback whose text contains a plain needle, optionally for one exact delay: the callback is replaced by a no-op so
 // timer ids stay valid) and `aeld` (addEventListener calls for one event type, optionally only for handlers whose text contains a plain needle, are dropped). Plain text only.
 const timerRules=effective.filter(r=>r.Action==='nostif'||r.Action==='nosiif'||r.Action==='norafif'),listenerRules=effective.filter(r=>r.Action==='aeld');
 if((timerRules.length||listenerRules.length)&&!state.stopped){
  const text=f=>{try{return typeof f==='function'?Function.prototype.toString.call(f):String(f);}catch{return '';}};
  const noop=function(){};
  for(const [name,action] of [['setTimeout','nostif'],['setInterval','nosiif'],['requestAnimationFrame','norafif']]){
   const rs=timerRules.filter(r=>r.Action===action);const orig=window[name];
   if(!rs.length||typeof orig!=='function')continue;
   try{ownHook(window,name,orig,new Proxy(orig,{apply(target,thisArg,args){
    if(state.stopped)return Reflect.apply(target,thisArg,args);
    try{let src;const delay=args[1]===undefined?'':String(args[1]);for(const r of rs){if((r.Needle||r.Attr)&&delayOk(r.Attr,delay)&&(!r.Needle||needleMatches(r.Needle,src??=text(args[0])))){timersDefused++;args=[noop,...args.slice(1)];break;}}}catch{}
    return Reflect.apply(target,thisArg,args);}}));}catch{}
  }
  if(listenerRules.length){
   try{const add=EventTarget.prototype.addEventListener;
    ownHook(EventTarget.prototype,'addEventListener',add,new Proxy(add,{apply(target,thisArg,args){
     if(state.stopped)return Reflect.apply(target,thisArg,args);
     try{let src;const type=String(args[0]);for(const r of listenerRules){if((!r.Attr||(r.Attr.length>2&&r.Attr[0]==='/'?needleMatches(r.Attr,type):r.Attr===type))&&(!r.Needle||needleMatches(r.Needle,src??=text(args[1])))){listenersDropped++;return undefined;}}}catch{}
     return Reflect.apply(target,thisArg,args);}}));}catch{}
  }
 }
 // Reviewed action `set` (set-constant): pins a dotted property chain to one constant of a fixed vocabulary (undefined, booleans, null, 0/1, '', yes/no, noop/true/false functions,
 // one empty object or array). The final property becomes a getter that always returns the constant and ignores writes; missing or replaced intermediate objects are trapped as they appear.
 const setRules=effective.filter(r=>r.Action==='set'&&r.Chain);
 if(setRules.length&&!state.stopped){
  const noop=function(){},yes=function(){return true},no=function(){return false},emptyObj={},emptyArr=[];
  const table={emptyStr:'',undefined:undefined,false:false,true:true,null:null,noopFunc:noop,trueFunc:yes,falseFunc:no,0:0,1:1,emptyObj,emptyArr,yes:'yes',no:'no'};
  const isObj=v=>v&&(typeof v==='object'||typeof v==='function');
  // As for abort traps: remember which rule layers an owned accessor holds, so parent reads do not redefine or nest child accessors.
  const pins=new WeakMap(),getPin=pins.get.bind(pins),setPin=pins.set.bind(pins);
  const pin=(owner,parts,i,value,token)=>{
   if(!isObj(owner)||i>=parts.length)return;
   const prop=parts[i],last=i===parts.length-1;
   // Never replace a built-in global with an accessor (descend into it instead), and never trap an intermediate property of Object.prototype (it would be shared by every object).
   if(!last&&owner===window&&BUILTIN.has(prop)){let v;try{v=owner[prop];}catch{return;}pin(v,parts,i+1,value,token);return;}
   if(!last&&owner===Object.prototype)return;
   let desc=null;
   try{desc=gopd(owner,prop);const known=desc&&getPin(desc.get);if(known&&known.setter===desc.set){for(let h=known;h;h=h.prior)if(h.token===token[i])return;}}catch{return;}
   if(desc&&desc.configurable===false){if(!last){let v;try{v=owner[prop];}catch{return;}pin(v,parts,i+1,value,token);}return;}
   const getter=desc&&desc.get,setter=desc&&desc.set,prior=getPin(getter);let replacement;
   if(last)replacement={configurable:true,enumerable:desc?desc.enumerable!==false:true,get(){return value;},set(){}};
   let held;
   if(!last){held=desc&&('value' in desc)?desc.value:undefined;
    replacement={configurable:true,enumerable:desc?desc.enumerable!==false:true,
    get(){const v=getter?getter.call(this):held;if(isObj(v))pin(v,parts,i+1,value,token);return v;},
    set(v){if(setter)setter.call(this,v);else held=v;if(isObj(v))pin(v,parts,i+1,value,token);}};}
   try{dpr(owner,prop,replacement);setPin(replacement.get,{setter:replacement.set,token:token[i],prior:prior&&prior.setter===setter?prior:null});}catch{return;}
   if(last){constArmed++;return;}
   if(!getter&&isObj(held))pin(held,parts,i+1,value,token);
  };
  const arm=(chain,value)=>{const parts=chain.split('.');pin(window,parts,0,value,parts.map(()=>({})));};
  for(const r of setRules){if(Object.prototype.hasOwnProperty.call(table,r.Needle)){try{arm(r.Chain,table[r.Needle]);}catch{}}else if(/^\d{1,9}$/.test(r.Needle)){try{arm(r.Chain,+r.Needle);}catch{}}}
 }
 // Reviewed actions `nowebrtc`/`noeval` (the page's RTCPeerConnection or eval is replaced by an inert stand-in), `setls`/`setss` (one storage key written from a fixed vocabulary, or removed),
 // `rmck` (script-readable cookies whose name matches are expired) and `jprune` (plain dotted paths deleted from objects returned by JSON.parse and Response.json). No list text is ever run as code.
 const matcher=p=>{const m=/^\/(.+)\/([gimsu]*)$/.exec(p);if(m){const re=safeRegex(m[1],m[2]);return re?t=>re.test(t):null;}return t=>t.includes(p);};
 // nano-setInterval/Timeout-booster: the delay (never the callback) of a matching timer is multiplied by the boost (default 0.05, delay default 1000, `*` = any), floor 4 ms.
 const boostRules=effective.filter(r=>r.Action==='nanosib'||r.Action==='nanostb');
 if(boostRules.length&&!state.stopped){
  for(const [name,action] of [['setTimeout','nanostb'],['setInterval','nanosib']]){
   const rs=boostRules.filter(r=>r.Action===action);const orig=window[name];
   if(!rs.length||typeof orig!=='function')continue;
   try{ownHook(window,name,orig,new Proxy(orig,{apply(target,thisArg,args){
    if(state.stopped)return Reflect.apply(target,thisArg,args);
    try{if(typeof args[0]==='function'){const d=args[1]===undefined?0:+args[1];let src;
     for(const r of rs){if((r.Attr==='*'||d===(r.Attr?+r.Attr:1000))&&(!r.Needle||needleMatches(r.Needle,src??=Function.prototype.toString.call(args[0])))){args=[args[0],Math.max(4,d*(r.Selector?+r.Selector:0.05)),...args.slice(2)];timersBoosted++;break;}}}}catch{}
    return Reflect.apply(target,thisArg,args);}}));}catch{}
  }
 }
 // nobab / nofab / popads-dummy: the page's anti-adblock bait objects become inert stand-ins that say "not detected" and run nothing; the property is locked so the real library cannot replace it.
 const baitNames=[];for(const r of effective){if(r.Action==='nobab')baitNames.push('BlockAdBlock','blockAdBlock','SniffAdBlock','sniffAdBlock');else if(r.Action==='nofab')baitNames.push('FuckAdBlock','fuckAdBlock');else if(r.Action==='popads')baitNames.push('PopAds','popns');}
 if(baitNames.length&&!state.stopped){
  const Dummy=function(){};const self=function(){return this;};
  Dummy.prototype={check:self,clearEvent:self,emitEvent:self,on:function(d,f){if(!d&&typeof f==='function'){try{f();}catch{}}return this;},onDetected:self,onNotDetected:function(f){if(typeof f==='function'){try{f();}catch{}}return this;},setOption:self};
  const inst=new Dummy();
  for(const n of new Set(baitNames)){try{const isCtor=/^[A-Z]/.test(n)&&n!=='PopAds';dpr(window,n,{configurable:false,enumerable:false,get(){return isCtor?Dummy:inst;},set(){}});}catch{}}
 }
 if(effective.some(r=>r.Action==='nowebrtc')&&!state.stopped){
  for(const name of ['RTCPeerConnection','webkitRTCPeerConnection']){
   try{if(typeof window[name]!=='function')continue;
    const Stub=function(){};Stub.prototype={close(){},createDataChannel(){return {close(){},send(){},addEventListener(){},removeEventListener(){}};},createOffer(){return Promise.resolve({});},createAnswer(){return Promise.resolve({});},setLocalDescription(){return Promise.resolve();},setRemoteDescription(){return Promise.resolve();},addIceCandidate(){return Promise.resolve();},addEventListener(){},removeEventListener(){},getStats(){return Promise.resolve(new Map());}};
    window[name]=Stub;}catch{}
  }
 }
 // noeval-if: an eval call whose argument text contains the needle (or matches the /pattern/) returns undefined; other calls run normally.
 const evalRules=effective.filter(r=>r.Action==='noevalif'&&r.Needle);
 if(evalRules.length&&!state.stopped){try{const orig=window.eval;ownHook(window,'eval',orig,new Proxy(orig,{apply(t,self,args){if(state.stopped)return Reflect.apply(t,self,args);try{const text=String(args[0]);for(const r of evalRules){if(needleMatches(r.Needle,text))return undefined;}}catch{}return Reflect.apply(t,self,args);}}));}catch{}}
 // set-cookie: writes one cookie (name and a value from a fixed vocabulary) for the whole site, for a year.
 // libcode: the uBlock Origin scriptlet library script composed for this host (scriptlet_library.rs: only the functions this host's rules name, plus their helpers). It is compiled and run
 // here and only here, on a host that has library rules; a DevTools-injected script may compile code even under a strict page CSP (measured), the same as the rest of this script.
 // Once per document: its hooks cannot be removed, so a live rule update must not run it again (each run would wrap fetch, JSON.stringify and the rest once more, slower every time and visible to the
 // page). As in uBlock Origin, changed library rules reach an open page when it next loads.
 if(!state.libraryRan)for(const r of effective){if(r.Action==='libcode'&&r.Needle&&!state.stopped){state.libraryRan=true;try{(0,NativeFn)(r.Needle)();}catch{}}}
 // trusted-set-cookie: name, value, optional expiry (seconds/1day/1year; 0 expires it) and an optional domain that must contain this page's host.
 for(const r of effective){if(r.Action!=='tsetck'||!r.Chain||state.stopped)continue;try{let c=r.Chain+'='+r.Needle+';path=/';if(r.Attr){const sec=r.Attr==='1day'?86400:r.Attr==='1year'?31536000:+r.Attr;c+=';expires='+new Date(Date.now()+sec*1000).toUTCString();}if(r.Selector){const d=r.Selector.replace(/^\./,'');if(location.hostname!==d&&!location.hostname.endsWith('.'+d))continue;c+=';domain='+r.Selector;}document.cookie=c+';SameSite=Lax'+(location.protocol==='https:'?';Secure':'');}catch{}}
 for(const r of effective){if(r.Action!=='setck'||!r.Chain||!r.Needle||state.stopped)continue;try{document.cookie=r.Chain+'='+r.Needle+';path=/;max-age=31536000;SameSite=Lax'+(location.protocol==='https:'?';Secure':'');}catch{}}
 if(effective.some(r=>r.Action==='noeval')&&!state.stopped){try{const orig=window.eval;ownHook(window,'eval',orig,new Proxy(orig,{apply(t,self,args){return state.stopped?Reflect.apply(t,self,args):undefined;}}));}catch{}}
 for(const r of effective){
  if((r.Action!=='setls'&&r.Action!=='setss')||!r.Chain||state.stopped)continue;
  const values={emptyStr:'',undefined:'undefined',false:'false',true:'true',null:'null',yes:'yes',no:'no',0:'0',1:'1',accept:'accept',reject:'reject',on:'on',off:'off'};
  try{const st=r.Action==='setls'?window.localStorage:window.sessionStorage;if(r.Needle==='$remove$'&&r.Chain.length>2&&r.Chain[0]==='/'){for(let i=st.length-1;i>=0;i--){const k=st.key(i);if(k!==null&&needleMatches(r.Chain,k))st.removeItem(k);}}else if(r.Needle==='$remove$')st.removeItem(r.Chain);else if(Object.prototype.hasOwnProperty.call(values,r.Needle))st.setItem(r.Chain,values[r.Needle]);else if(/^\d{1,9}$/.test(r.Needle))st.setItem(r.Chain,r.Needle);}catch{}
 }
 let stopCookies=null;
 const cookieRules=effective.filter(r=>r.Action==='rmck'&&r.Needle).map(r=>matcher(r.Needle)).filter(Boolean);
 if(cookieRules.length&&!state.stopped){
  const sweep=()=>{if(state.stopped)return;try{
   const host=location.hostname,parts=host.split('.'),domains=[''];for(let i=0;i<parts.length-1;i++)domains.push(';domain='+parts.slice(i).join('.'),';domain=.'+parts.slice(i).join('.'));
   for(const c of document.cookie.split(';')){const name=c.split('=')[0].trim();if(!name||!cookieRules.some(m=>m(name)))continue;
    for(const d of domains)document.cookie=name+'=;expires=Thu, 01 Jan 1970 00:00:00 GMT;path=/'+d;}
  }catch{}};
  stopCookies=()=>{document.removeEventListener('DOMContentLoaded',sweep);window.removeEventListener('load',sweep);};
  sweep();document.addEventListener('DOMContentLoaded',sweep,{once:true});window.addEventListener('load',sweep,{once:true});
 }
 const prunes=effective.filter(r=>r.Action==='jprune'&&r.Needle).map(r=>({paths:r.Needle.split(' ').map(p=>p.split('.')),need:r.Attr?r.Attr.split(' ').map(p=>p.split('.')):[]}));
 if(prunes.length&&!state.stopped){
  // Paths are dotted; `*`, `[]` and `[-]` visit every element or property. At most 5000 nodes are visited per path so a huge response cannot stall the page.
  const wild=s=>s==='*'||s==='[]'||s==='[-]';
  const collect=(o,path)=>{
   const found=[];let budget=5000;
   const visit=(node,i)=>{
    if(budget--<=0||!node||(typeof node!=='object'))return;
    const last=i===path.length-1;
    const keys=wild(path[i])?Object.keys(node):(Object.prototype.hasOwnProperty.call(node,path[i])?[path[i]]:[]);
    for(const k of keys){if(last)found.push([node,k]);else visit(node[k],i+1);}
   };
   visit(o,0);return found;
  };
  const prune=o=>{
   if(state.stopped||!o||typeof o!=='object')return;
   for(const rule of prunes){try{
    if(rule.need.length&&!rule.need.every(p=>collect(o,p).length>0))continue;
    for(const p of rule.paths){for(const [parent,key] of collect(o,p)){delete parent[key];jsonPruned++;}}
   }catch{}}
  };
  try{const parse=JSON.parse;ownHook(JSON,'parse',parse,new Proxy(parse,{apply(t,thisArg,args){const v=Reflect.apply(t,thisArg,args);if(!state.stopped)prune(v);return v;}}));}catch{}
  try{const json=Response.prototype.json;ownHook(Response.prototype,'json',json,new Proxy(json,{apply(t,thisArg,args){const p=Reflect.apply(t,thisArg,args);return state.stopped?p:p.then(v=>{prune(v);return v;});}}));}catch{}
 }
 // Reviewed action `hrefsan` (href-sanitizer): links matching the rule's selector get their href replaced by the http(s) URL found in a query parameter (`?name`) or an attribute (`[name]`) of the same
 // link, so tracking redirectors are skipped. Nothing but an absolute http(s) URL is ever written. Only what changed is checked: the document once, then the elements the page adds and the
 // links whose href (or the rule's attribute) changes. A link already checked is not checked again until it changes. Bounded: at most one pass per 250 ms, 2,000 link checks per pass (the rest
 // continue in the next pass), at most 4,096 queued elements; past that one document rescan, which skips links already checked, replaces the queue. An idle page schedules nothing.
 const hrefRules=effective.filter(r=>r.Action==='hrefsan'&&r.Selector&&r.Needle);
 let stopHref=null;
 if(hrefRules.length&&!state.stopped){
  const extract=(a,spec)=>{let v=null;try{v=spec[0]==='?'?new URL(a.href,location.href).searchParams.get(spec.slice(1)):a.getAttribute(spec.slice(1,-1));}catch{return null;}
   return v&&v.length<=2048&&/^https?:\/\//i.test(v)?v:null;};
  const attrs=['href',...new Set(hrefRules.filter(r=>r.Needle[0]==='[').map(r=>r.Needle.slice(1,-1)))];
  const checked=new WeakSet(),queue=new Set();let timer=null,rescan=true,budget=0;
  const clean=a=>{if(checked.has(a))return;checked.add(a);budget--;
   for(const r of hrefRules){let m=false;try{m=a.matches(r.Selector);}catch{continue;}if(!m)continue;const v=extract(a,r.Needle);if(v&&v!==a.getAttribute('href'))a.setAttribute('href',v);}};
  const within=root=>{if(root.tagName==='A')clean(root);if(!root.firstElementChild)return true;
   for(const r of hrefRules){let list;try{list=root.querySelectorAll(r.Selector);}catch{continue;}for(const a of list){if(budget<=0)return false;if(a.tagName==='A')clean(a);}}return true;};
  const run=()=>{timer=null;if(state.stopped)return;budget=2000;
   if(rescan){if(!document.documentElement)return;if(within(document.documentElement))rescan=false;}
   else for(const n of queue){if(budget<=0)break;queue.delete(n);if(n.isConnected&&!within(n)){queue.add(n);break;}}
   if(rescan||queue.size)later();};
  const later=()=>{if(timer===null&&!state.stopped)timer=setTimeout(run,250);};
  const enqueue=n=>{if(rescan)return;if(queue.size>=4096){queue.clear();rescan=true;return;}queue.add(n);};
  let observer=null;
  try{observer=new MutationObserver(rs=>{if(state.stopped)return;for(const r of rs){if(r.type==='attributes'){if(r.target.tagName==='A'){checked.delete(r.target);enqueue(r.target);}}else for(const n of r.addedNodes)if(n.nodeType===1)enqueue(n);}later();});
   observer.observe(document,{childList:true,subtree:true,attributes:true,attributeFilter:attrs});}catch{}
  const onReady=()=>{rescan=true;queue.clear();run();};
  stopHref=()=>{observer?.disconnect();clearTimeout(timer);timer=null;queue.clear();document.removeEventListener('DOMContentLoaded',onReady);};
  document.addEventListener('DOMContentLoaded',onReady,{once:true});run();
 }
 // Reviewed action `ra` (remove-attribute): drops the named attributes from elements that match a plain selector, once now and again as the page changes during its first 10 seconds.
 // Attribute removal only: it never runs list data as code or as a regular expression.
 // Reviewed actions `aopr`, `aopw` (abort when a property is read or written) and `acs` (abort when a script whose text contains the needle reads or writes it): the property is
 // trapped with an accessor that throws a ReferenceError at the access, so the page's own script stops there. Plain dotted property chains and plain needles only.
 const abortRules=effective.filter(r=>r.Action==="aopr"||r.Action==="aopw"||r.Action==="acs"||r.Action==="aost");
 if(abortRules.length&&!state.stopped){
  // Remember which rules an owned accessor already contains. Parent reads must not repeatedly wrap
  // the same child; weak keys release detached accessors, and changed page descriptors are re-armed.
  const hooks=new WeakMap(),getHook=hooks.get.bind(hooks),setHook=hooks.set.bind(hooks);
  const fail=()=>{throw new ReferenceError(Math.random().toString(36).slice(2,10));};
  const fromStack=needle=>{try{return needleMatches(needle,String(new Error().stack||"").slice(0,4096));}catch{return false;}};
  const fromScript=needle=>{const s=document.currentScript;if(!s)return false;if(!needle)return true;try{return needle.length>2&&needle[0]==='/'?needleMatches(needle,s.textContent||''):(s.textContent||'').includes(needle);}catch{return false;}};
  const trap=(owner,parts,i,mode,needle,token)=>{
   if(!owner||(typeof owner!=='object'&&typeof owner!=='function')||i>=parts.length)return;
   const prop=parts[i],last=i===parts.length-1;
   if(!last&&owner===window&&BUILTIN.has(prop)){let v;try{v=owner[prop];}catch{return;}if(v&&(typeof v==="object"||typeof v==="function"))trap(v,parts,i+1,mode,needle,token);return;}
   if(!last&&owner===Object.prototype)return;
   let desc=null;try{desc=gopd(owner,prop);const known=desc&&getHook(desc.get);if(known&&known.setter===desc.set){for(let h=known;h;h=h.prior)if(h.token===token[i])return;}let o=gpo(owner);while(o&&!desc){desc=gopd(o,prop);o=gpo(o);}}catch{return;}
   if(desc&&desc.configurable===false&&gopd(owner,prop)){if(!last){let v;try{v=owner[prop];}catch{return;}if(v&&(typeof v==="object"||typeof v==="function"))trap(v,parts,i+1,mode,needle,token);}return;}
   let held=desc?(('value' in desc)?desc.value:undefined):undefined;const getter=desc&&desc.get,setter=desc&&desc.set;
   const gate=(op)=>mode==="aost"?(op==="read"&&fromStack(needle)):mode==="acs"?fromScript(needle):(mode==='aopr'?op==='read':op==='write');
   const replacement={configurable:true,enumerable:desc?desc.enumerable!==false:true,
    get(){if(last){if(gate('read'))fail();return getter?getter.call(this):held;}const v=getter?getter.call(this):held;if(v&&(typeof v==='object'||typeof v==='function'))trap(v,parts,i+1,mode,needle,token);return v;},
    set(v){if(last){if(gate('write'))fail();if(setter)setter.call(this,v);else held=v;return;}if(setter)setter.call(this,v);else held=v;if(v&&(typeof v==='object'||typeof v==='function'))trap(v,parts,i+1,mode,needle,token);}};
   try{dpr(owner,prop,replacement);const prior=getHook(getter);setHook(replacement.get,{setter:replacement.set,token:token[i],prior:prior&&prior.setter===setter?prior:null});}catch{return;}
   if(!last){const v=getter?undefined:held;if(v&&(typeof v==='object'||typeof v==='function'))trap(v,parts,i+1,mode,needle,token);}
  };
  for(const r of abortRules){try{const parts=r.Chain.split('.');trap(window,parts,0,r.Action,r.Needle||'',parts.map(()=>({})));abortArmed++;}catch{}}
 }
 // Reviewed action `rmnt` (remove-node-text): empties the text of inline <script>/<style> elements whose text matches the list's plain needle or linear-time pattern (safeRegex), before they run:
 // on elements already parsed, on elements added later (observer) and on elements scripts append (appendChild/insertBefore). Elements with a src are never touched.
 let rmntObserver=null,rmntHooked=null;let rmntCleared=0;
 // `rpnt` (replace-node-text) shares this machinery: the first occurrence of a plain pattern in such a node becomes the rule's literal-only replacement (the shell validated it to
 // identifiers, quotes, braces and punctuation, never calls or statements), optionally only when the node also contains the rule's `condition` text.
 const rmntRules=effective.filter(r=>r.Action==='rmnt'||r.Action==='rpnt');
 if(rmntRules.length&&!state.stopped){
  const matchers=[];
  for(const r of rmntRules){const p=r.Needle||'';
   if(r.Action==='rpnt'){if(p&&typeof r.Selector==='string'&&r.Selector.length<=128){const cond=r.Chain||'';matchers.push({tag:(r.Attr||'script').toUpperCase(),m:t=>t.includes(p)&&(!cond||t.includes(cond)),rep:{from:p,to:r.Selector}});}continue;}
   const rx=/^\/([\s\S]*)\/(i?)$/.exec(p);let m=null;
   if(rx){const re=safeRegex(rx[1],rx[2]);if(re)m=t=>re.test(t);}else if(p)m=t=>t.includes(p);
   // `excludes` (Selector) and `condition` (Chain): the node must also contain the condition text and must not contain the excluded text (plain text or a linear-time /pattern/).
   if(m&&(r.Selector||r.Chain)){const ex=r.Selector?matcher(r.Selector):null,co=r.Chain?matcher(r.Chain):null;if((r.Selector&&!ex)||(r.Chain&&!co))m=null;else{const base=m;m=t=>base(t)&&(!co||co(t))&&(!ex||!ex(t));}}
   if(m)matchers.push({tag:(r.Attr||'script').toUpperCase(),m});}
  if(matchers.length){
   const tags=[...new Set(matchers.map(x=>x.tag.toLowerCase()))].join(',');
   const scrub=(n)=>{if(!n||n.nodeType!==1)return;for(const x of matchers){if(n.nodeName!==x.tag)continue;const t=n.textContent;if(!n.src&&t&&t.length<=300000&&x.m(t)){n.textContent=x.rep?t.replace(x.rep.from,()=>x.rep.to):'';rmntCleared++;}}};
   const scan=(root)=>{if(state.stopped)return;try{scrub(root);if(root.querySelectorAll)for(const e of root.querySelectorAll(tags))scrub(e);}catch{}};
   scan(document);
   try{rmntObserver=new MutationObserver(ms=>{for(const m of ms)for(const n of m.addedNodes)scan(n);});rmntObserver.observe(document,{childList:true,subtree:true});}catch{}
   const NA=Node.prototype.appendChild,NI=Node.prototype.insertBefore;
   const wrapA=function(node){scan(node);return NA.call(this,node);},wrapI=function(node,ref){scan(node);return NI.call(this,node,ref);};
   Node.prototype.appendChild=wrapA;Node.prototype.insertBefore=wrapI;rmntHooked={NA,NI,wrapA,wrapI};
  }
 }
 // `rmel`: uBO HTML filters (`host##^selector[:has-text(text)]`) take elements out of the page source before the parser acts on them. While the document is still being parsed, each
 // element the parser inserts is checked; the observer runs at the microtask checkpoint the parser takes before it prepares a script, so a removed script is never fetched-and-run.
 // Like uBO's filter, only the parsed source is affected: the observer stops when parsing ends, and elements that scripts add later are left alone.
 let rmelObserver=null;
 const rmelRules=effective.filter(r=>r.Action==='rmel');
 if(rmelRules.length&&!state.stopped&&document.readyState==='loading'){
  const list=[];
  for(const r of rmelRules){try{document.createDocumentFragment().querySelector(r.Selector);}catch{continue;}const t=r.Needle?matcher(r.Needle):null;if(r.Needle&&!t)continue;list.push({s:r.Selector,t,tag:subjectTag(r.Selector)});}
  // Most filters name the element's tag (`script[...]`): other elements are skipped by name before any selector matching (measured on a 2,200-element page: ~14 ms -> ~1 ms).
  // Only a selector without combinators names its subject this way (`html > head > script` removes scripts, not <html>).
  function subjectTag(sel){const m=/^([a-z][a-z0-9-]*)/i.exec(sel);if(!m)return null;let depth=0;for(const c of sel){if(c==='['||c==='(')depth++;else if(c===']'||c===')')depth--;else if(depth===0&&(c===' '||c==='>'||c==='+'||c==='~'||c===','))return null;}return m[1].toUpperCase();}
  const take=(e,x)=>{if(!x.t||x.t(e.textContent||'')){e.remove();rmntCleared++;return true;}return false;};
  const visit=n=>{if(state.stopped)return;if(n.nodeType===3){n=n.parentElement;if(!n||n.nodeName!=='SCRIPT'&&n.nodeName!=='STYLE')return;}if(n.nodeType!==1||!n.isConnected)return;
   for(const x of list){try{if((!x.tag||x.tag===n.nodeName)&&n.matches(x.s)){if(take(n,x))return;}else if(n.firstElementChild)for(const e of n.querySelectorAll(x.s))take(e,x);}catch{}}};
  for(const x of list){try{for(const e of document.querySelectorAll(x.s))take(e,x);}catch{}}
  if(list.length){
   try{rmelObserver=new MutationObserver(ms=>{for(const m of ms)for(const n of m.addedNodes)visit(n);});rmelObserver.observe(document,{childList:true,subtree:true});}catch{}
   document.addEventListener('DOMContentLoaded',()=>{rmelObserver?.disconnect();rmelObserver=null;},{once:true});
  }
 }
 let raObserver=null,raTimer=0;
 if(raRules.length){
  const attrs=[...new Set(raRules.flatMap(r=>r.Attr.split('|')))];
  // Split once per rule/pass, rather than once per node; no persistent rule cache is needed.
  const runRa=()=>{if(state.stopped)return;for(const r of raRules){const names=r.Attr.split('|');let nodes;try{nodes=document.querySelectorAll(r.Selector||('['+names[0]+']'));}catch{continue;}for(const n of nodes){for(const a of names){if(n.hasAttribute(a)){n.removeAttribute(a);raRemoved++;}}}}};
  let queued=false;const schedule=()=>{if(queued)return;queued=true;queueMicrotask(()=>{queued=false;runRa();});};
  runRa();
  try{raObserver=new MutationObserver(schedule);raObserver.observe(document,{childList:true,subtree:true,attributes:true,attributeFilter:attrs});}catch{}
  raTimer=setTimeout(()=>{raObserver?.disconnect();raObserver=null;},10000);
 }
 // Built-in YouTube ad guard: remove the ad schedule from player data before the player reads it, wherever that data
 // arrives (inline initial data, JSON.parse, fetch().json()). Only these fixed keys are deleted; nothing else changes.
 const AdKeys=['adPlacements','playerAds','adSlots','adBreakHeartbeatParams'];
 const NativeParse=JSON.parse,NativeJson=window.Response?.prototype.json;let wrappedParse=null,wrappedJson=null,heldPlayer,guardedPlayer=false;
 function prune(value,depth=0){
  if(state.stopped||!value||typeof value!=='object'||depth>2)return value;
  try{for(const k of AdKeys)if(Object.prototype.hasOwnProperty.call(value,k)){delete value[k];youtubePruned++;}
   if(value.playerResponse&&typeof value.playerResponse==='object')prune(value.playerResponse,depth+1);
   if(Array.isArray(value))for(const item of value.slice(0,8))prune(item,depth+1);}catch{}
  return value;
 }
 if(guardYouTube){
  try{const existing=window.ytInitialPlayerResponse;heldPlayer=prune(existing);
   Object.defineProperty(window,'ytInitialPlayerResponse',{configurable:true,enumerable:true,get(){return heldPlayer;},set(v){heldPlayer=prune(v);}});guardedPlayer=true;}catch{}
  wrappedParse=new Proxy(NativeParse,{apply(target,thisArg,args){return prune(Reflect.apply(target,thisArg,args));}});JSON.parse=wrappedParse;
  if(NativeJson){wrappedJson=new Proxy(NativeJson,{apply(target,thisArg,args){return Reflect.apply(target,thisArg,args).then(prune);}});window.Response.prototype.json=wrappedJson;}
 }
 // If YouTube still shows its ad-blocker notice in a tab that has been open for a while (or since before the last filter update), a fresh page runs the current rules: load it again at the same
 // spot, as the reader would with F5. A page that shows it right after loading is left alone, so this can never loop; a comment being written is never thrown away.
 let noticeTimer=null;
 if(guardYouTube&&window===top){
  const notices=document.getElementsByTagName('ytd-enforcement-message-view-model'),outdated=prior?.libraryRan===true;
  noticeTimer=setInterval(()=>{try{
   if(!notices.length||(!outdated&&performance.now()<300000)||!Array.from(notices).some(n=>n.getClientRects().length))return;
   if(Array.from(document.querySelectorAll('#contenteditable-root')).some(n=>n.textContent.trim()))return;
   clearInterval(noticeTimer);
   const url=new URL(location.href),player=document.getElementById('movie_player'),video=player?.querySelector('video'),at=Math.floor(video?.currentTime||0);
   if(at>5&&Number.isFinite(video.duration)&&url.pathname==='/watch'&&player.getVideoData?.().video_id===url.searchParams.get('v')){url.searchParams.set('t',at+'s');if(url.href!==location.href){location.replace(url.href);return;}}
   location.reload();
  }catch{}},1000);
 }
 const NativeFetch=window.fetch,NativeXHR=window.XMLHttpRequest,NativeRequest=window.Request,NativeResponse=window.Response,NativeURL=window.URL,NativePromise=window.Promise;
 const requestUrl=Object.getOwnPropertyDescriptor(NativeRequest.prototype,'url').get;
 const states=new WeakMap();let wrappedFetch=null,WrappedXHR=null;
 const has=(list,url)=>list.some(needle=>needleMatches(needle,url));
 function absolute(value){try{if(typeof value!=='string'||value.length>8192)return null;const url=new NativeURL(value,document.baseURI);return /^https?:$/.test(url.protocol)&&url.href.length<=8192?url.href:null;}catch{return null;}}
 if(fetchRules.length||fetchBodies.length){
  wrappedFetch=new Proxy(NativeFetch,{apply(target,thisArg,args){
   if(state.stopped)return Reflect.apply(target,thisArg,args);
   let url=absolute(args[0]);if(!url&&args[0] instanceof NativeRequest)try{url=Reflect.apply(requestUrl,args[0],[]);}catch{}
   if(!url||url.length>8192||!/^https?:\/\//.test(url))return Reflect.apply(target,thisArg,args);
   const bodyHit=fetchBodies.find(([n])=>needleMatches(n,url));
   if(!bodyHit&&!has(fetchRules,url))return Reflect.apply(target,thisArg,args);
   try{const request=new NativeRequest(...args);if(request.signal.aborted)return NativePromise.reject(request.signal.reason??new DOMException('The operation was aborted.','AbortError'));
    fetchBlocked++;return NativePromise.resolve(bodyHit?new NativeResponse(request.method==='HEAD'?null:bodyHit[1],{status:200,statusText:'OK',headers:{'content-type':'text/xml; charset=utf-8'}}):new NativeResponse(request.method==='HEAD'?null:'',{status:200,statusText:'OK'}));
   }catch(error){return NativePromise.reject(error);}
  }});window.fetch=wrappedFetch;
 }
 if(xhrRules.length||xhrBodies.length){
  const invalid=()=>new DOMException('The object is in an invalid state.','InvalidStateError');
  function fire(xhr,name){xhr.dispatchEvent(name==='readystatechange'?new Event(name):new ProgressEvent(name,{lengthComputable:false,loaded:0,total:0}));}
  WrappedXHR=class XMLHttpRequest extends NativeXHR{
   open(...args){
    // Native open validates method/URL/credentials and preserves its exceptions.
    const old=states.get(this);const wasFake=old?.fake,wasOpened=this.readyState===1,nativeOpened=super.readyState===1;if(old)old.fake=false;
    try{super.open(...args);}catch(error){if(old)old.fake=wasFake;throw error;}if(old)old.generation++;
    states.set(this,{url:absolute(args[1]),async:args.length<3||args[2]===undefined?true:Boolean(args[2]),sent:false,fake:false,phase:1,generation:0});
    if(nativeOpened&&!wasOpened)fire(this,'readystatechange');
   }
   send(...args){
    const s=states.get(this);if(s?.fake&&(s.sent||s.phase!==1))throw invalid();
    if(state.stopped||!s||s.phase!==1||!s.async||!s.url)return super.send(...args);
    const bodyHit=xhrBodies.find(([n])=>needleMatches(n,s.url));if(!bodyHit&&!has(xhrRules,s.url))return super.send(...args);s.body=bodyHit?bodyHit[1]:'';
    if(s.sent)throw invalid();s.sent=true;s.fake=true;xhrBlocked++;const generation=s.generation;
    queueMicrotask(()=>{
     const current=()=>states.get(this)===s&&s.generation===generation&&s.fake;
     if(!current())return;fire(this,'loadstart');
     for(const phase of [2,3,4]){if(!current())return;s.phase=phase;fire(this,'readystatechange');}
     if(current())fire(this,'load');if(current())fire(this,'loadend');
    });
   }
   abort(){const s=states.get(this);if(!s?.fake)return super.abort();const pending=s.sent&&s.phase!==4;s.generation++;s.phase=0;s.sent=false;super.abort();if(pending){fire(this,'abort');fire(this,'loadend');}}
   setRequestHeader(...args){const s=states.get(this);if(s?.fake&&(s.sent||s.phase!==1))throw invalid();return super.setRequestHeader(...args);}
   overrideMimeType(...args){if(states.get(this)?.fake&&states.get(this).phase>=3)throw invalid();return super.overrideMimeType(...args);}
   get readyState(){const s=states.get(this);return s?.fake?s.phase:super.readyState;}
   get status(){const s=states.get(this);return s?.fake?(s.phase>=2?200:0):super.status;}
   get statusText(){const s=states.get(this);return s?.fake?(s.phase>=2?'OK':''):super.statusText;}
   get responseURL(){const s=states.get(this);return s?.fake?(s.phase>=2?s.url:''):super.responseURL;}
   get responseText(){const s=states.get(this);if(!s?.fake)return super.responseText;if(super.responseType!==''&&super.responseType!=='text')throw invalid();return s.phase>=3?(s.body||''):'';}
   get responseXML(){const s=states.get(this);if(!s?.fake)return super.responseXML;if(!['','text','document'].includes(super.responseType))throw invalid();if(s.body&&s.phase===4)try{return s.xml??=new DOMParser().parseFromString(s.body,'text/xml');}catch{}return null;}
   get response(){const s=states.get(this);if(!s?.fake)return super.response;if(s.phase!==4)return super.responseType===''||super.responseType==='text'?'':null;switch(super.responseType){case 'arraybuffer':return s.response??=new ArrayBuffer(0);case 'blob':return s.response??=new Blob([]);case 'json':case 'document':return null;default:return s.body||'';}}
   get responseType(){return super.responseType;}
   set responseType(value){const s=states.get(this);if(s?.fake&&s.phase>=3)throw invalid();super.responseType=value;}
   getResponseHeader(...args){if(states.get(this)?.fake){if(!args.length)throw new TypeError('Header name required');return null;}return super.getResponseHeader(...args);}
   getAllResponseHeaders(){return states.get(this)?.fake?'':super.getAllResponseHeaders();}
  };window.XMLHttpRequest=WrappedXHR;
 }
 function stopTree(){if(state.stopped)return;state.stopped=true;clearInterval(noticeTimer);stopCookies?.();stopCookies=null;stopHref?.();stopHref=null;raObserver?.disconnect();rmntObserver?.disconnect();rmelObserver?.disconnect();if(rmntHooked){if(Node.prototype.appendChild===rmntHooked.wrapA)Node.prototype.appendChild=rmntHooked.NA;if(Node.prototype.insertBefore===rmntHooked.wrapI)Node.prototype.insertBefore=rmntHooked.NI;}clearTimeout(raTimer);for(const child of Array.from(state.frames))child.stopTree();state.frames.clear();if(parent)parent.frames.delete(state);if(wrappedFetch&&window.fetch===wrappedFetch)window.fetch=NativeFetch;if(WrappedXHR&&window.XMLHttpRequest===WrappedXHR)window.XMLHttpRequest=NativeXHR;
  if(wrappedParse&&JSON.parse===wrappedParse)JSON.parse=NativeParse;if(wrappedJson&&window.Response.prototype.json===wrappedJson)window.Response.prototype.json=NativeJson;
  restoreHooks();
  if(guardedPlayer)try{Object.defineProperty(window,'ytInitialPlayerResponse',{configurable:true,enumerable:true,writable:true,value:heldPlayer});}catch{}
  window.removeEventListener('pagehide',stopTree);}
 const initializationMilliseconds=performance.now()-began;window.addEventListener('pagehide',stopTree,{once:true});return state.stats();
})
