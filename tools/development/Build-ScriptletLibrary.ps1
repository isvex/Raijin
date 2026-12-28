[CmdletBinding()]
param([Parameter(Mandatory)][string]$UboLiteDirectory,[Parameter(Mandatory)][string]$Output)
# Extracts uBlock Origin's scriptlet library (the `js/resources/*.js` modules shipped in a uBlock Origin Lite package, GPL-3.0-or-later) into a plain-text asset the native shell embeds:
# one record per scriptlet with its name, aliases, JavaScript function name, world, trust requirement, dependencies and source. Headless Edge loads the real ES modules from a loopback
# server (no Node is needed) and reports uBlock's own registry, the same one its `make-scriptlets.js` compiles from. Run once per uBOL update; the output is committed.
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path -LiteralPath $Output){throw 'Use a fresh output file.'}
$root=(Resolve-Path $UboLiteDirectory).Path
if(!(Test-Path (Join-Path $root 'js/resources/scriptlets.js'))){throw 'Not a uBlock Origin Lite package (js/resources/scriptlets.js missing).'}
function Free-Port{$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);try{$l.Start();$l.LocalEndpoint.Port}finally{$l.Stop()}}
$web=Free-Port;$cdp=Free-Port
$srv=[Net.HttpListener]::new();$srv.Prefixes.Add("http://127.0.0.1:$web/");$srv.Start()
$page=@'
<!doctype html><meta charset=utf-8><title>lib</title><script type="module">
import { builtinScriptlets } from '/js/resources/scriptlets.js';
const out=[];
for(const s of builtinScriptlets){
  const aliases=Array.isArray(s.aliases)?s.aliases:(typeof s.alias==='string'?[s.alias]:(Array.isArray(s.alias)?s.alias:[]));
  out.push({name:s.name,aliases,fnName:s.fn.name,world:s.world||'MAIN',trust:s.requiresTrust===true,deps:(s.dependencies||[]).map(d=>typeof d==='function'?d.details.name:d),code:s.fn.toString()});
}
window.__lib=JSON.stringify(out);
</script>
'@
$ps=[PowerShell]::Create();[void]$ps.AddScript({param($s,$root,$page)while($s.IsListening){try{$x=$s.GetContext();$p=$x.Request.Url.AbsolutePath
  if($p -eq '/'){$b=[Text.Encoding]::UTF8.GetBytes($page);$x.Response.ContentType='text/html'}
  else{$f=Join-Path $root ($p.TrimStart('/') -replace '/','\');if(Test-Path -LiteralPath $f -PathType Leaf){$b=[IO.File]::ReadAllBytes($f);$x.Response.ContentType='text/javascript'}else{$x.Response.StatusCode=404;$b=[byte[]]@()}}
  $x.Response.OutputStream.Write($b,0,$b.Length);$x.Response.Close()}catch{break}}}).AddArgument($srv).AddArgument($root).AddArgument($page);[void]$ps.BeginInvoke()
$profile=Join-Path $env:LOCALAPPDATA ('RaijinDevTests\scriptlet-lib-'+[guid]::NewGuid().ToString('N').Substring(0,8))
$p=Start-Process 'C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe' -PassThru -ArgumentList @('--headless=new','--disable-gpu',"--remote-debugging-port=$cdp",'--remote-allow-origins=*',"--user-data-dir=`"$profile`"",'--no-first-run',"http://127.0.0.1:$web/")
try{
 $t=$null;for($i=0;$i -lt 60 -and !$t;$i++){Start-Sleep -Milliseconds 500;try{$t=(Invoke-RestMethod "http://127.0.0.1:$cdp/json/list" -TimeoutSec 2)|Where-Object{$_.type -eq 'page' -and $_.url -like "http://127.0.0.1:$web/*"}|Select-Object -First 1}catch{}}
 if(!$t){throw 'page target not found'}
 $sock=[Net.WebSockets.ClientWebSocket]::new();[void]$sock.ConnectAsync([Uri]$t.webSocketDebuggerUrl,[Threading.CancellationToken]::None).GetAwaiter().GetResult();$id=0
 $json=$null;for($i=0;$i -lt 40 -and !$json;$i++){Start-Sleep -Milliseconds 500;$r=Cdp $sock ([ref]$id) Runtime.evaluate @{expression='window.__lib||""';returnByValue=$true};$json=$r.result.result.value}
 if(!$json){throw 'the scriptlet modules did not load'}
 $entries=$json|ConvertFrom-Json
 foreach($name in 'collate-fetch-arguments.fn','json-prune-fetch-response.js','json-prune-xhr-response.js'){
  if(@($entries|Where-Object {$_.name -ceq $name}).Count -ne 1){
   throw "Expected one $name registry entry for the Raijin request scope fixes."
  }
 }
 # Plain-text format the shell parses without a JSON reader: records start with a line "@@RECORD", then "key: value" lines, then "code:" and the source up to the next record.
 $sb=[Text.StringBuilder]::new()
 [void]$sb.Append("@@LIBRARY uBlock Origin scriptlets from uBlock Origin Lite (GPL-3.0-or-later), extracted by tools/development/Build-ScriptletLibrary.ps1`n")
 foreach($e in $entries){
  $code=$e.code.Replace("`r`n","`n")
  if($e.name -ceq 'collate-fetch-arguments.fn'){
   # RequestInit has no URL field. Keep attribution on the fetch input.
   $upstreamFields='''redirect'', ''referrer'', ''referrerPolicy'', ''url'''
   $inputFields='''redirect'', ''referrer'', ''referrerPolicy'''
   $upstreamInput='collateFetchArgumentsFn.collateKnownProps(clone || resource, out);'
   $inputSource=@'
const request = clone || resource;
        out.url = request.url;
        collateFetchArgumentsFn.collateKnownProps(request, out);
'@ -replace "`r`n","`n"
   if(!$code.Contains($upstreamFields) -or !$code.Contains($upstreamInput)){
    throw 'Review the Raijin Fetch URL attribution fix against the updated upstream scriptlet before extracting the registry.'
   }
   $code=$code.Replace($upstreamFields,$inputFields).Replace($upstreamInput,$inputSource)
  }
  if($e.name -ceq 'json-prune-fetch-response.js'){
   # Match against Fetch's GET default and require every named request property.
   $upstreamMatch='const matched = matchObjectPropertiesFn(propNeedles, props);'
   $upstreamGuard='if ( matched === undefined ) { return fetchPromise; }'
   $methodPolicy=@'
if ( propNeedles.has('method') ) {
                if ( props.method === undefined ) {
                    props.method = 'GET';
                } else if ( typeof props.method === 'string' && safe.RegExp_test(/^(?:DELETE|GET|HEAD|OPTIONS|POST|PUT)$/i, props.method) ) {
                    props.method = props.method.toUpperCase();
                }
            }
'@ -replace "`r`n","`n"
   $scopedMatch=$methodPolicy+"`n            "+$upstreamMatch
   $scopedGuard='if ( matched === undefined || matched.length !== propNeedles.size ) { return fetchPromise; }'
   if(!$code.Contains($upstreamMatch) -or !$code.Contains($upstreamGuard)){
    throw 'Review the Raijin Fetch predicate fix against the updated upstream scriptlet before extracting the registry.'
   }
   $code=$code.Replace($upstreamMatch,$scopedMatch).Replace($upstreamGuard,$scopedGuard)
  }
  if($e.name -ceq 'json-prune-xhr-response.js'){
   # Keep request matching scoped when a page reopens an XHR or reads a pending JSON response.
   $upstreamOpen=@'
                xhrInstances.set(this, xhrDetails);
            }
            return super.open(method, url, ...args);
'@ -replace "`r`n","`n"
   $scopedOpen=@'
            }
            // open() reuses the object and can dispatch a synchronous state change.
            xhrDetails.bypass = outcome !== 'match';
            const previous = xhrInstances.get(this);
            xhrInstances.set(this, xhrDetails);
            try {
                const result = super.open(method, url, ...args);
                if ( xhrDetails.bypass && xhrInstances.get(this) === xhrDetails ) {
                    xhrInstances.delete(this);
                }
                return result;
            } catch ( error ) {
                if ( xhrInstances.get(this) === xhrDetails ) {
                    if ( previous === undefined ) { xhrInstances.delete(this); }
                    else { xhrInstances.set(this, previous); }
                }
                throw error;
            }
'@ -replace "`r`n","`n"
   $upstreamGuard='if ( xhrDetails === undefined ) {'
   $scopedGuard='if ( xhrDetails === undefined || xhrDetails.bypass || innerResponse === null ) {'
   $upstreamMatch='if ( matchObjectPropertiesFn(propNeedles, xhrDetails) === undefined ) {'
   $methodPolicy=@'
if ( propNeedles.has('method') && typeof method === 'string' && safe.RegExp_test(/^(?:DELETE|GET|HEAD|OPTIONS|POST|PUT)$/i, method) ) {
                    xhrDetails.method = method.toUpperCase();
                }
'@ -replace "`r`n","`n"
   $scopedMatch=$methodPolicy+"`n                "+'const matched = matchObjectPropertiesFn(propNeedles, xhrDetails);'+"`n                "+'if ( matched === undefined || matched.length !== propNeedles.size ) {'
   if(!$code.Contains($upstreamOpen) -or !$code.Contains($upstreamGuard) -or !$code.Contains($upstreamMatch)){
    throw 'Review the Raijin XHR state fix against the updated upstream scriptlet before extracting the registry.'
   }
   $code=$code.Replace($upstreamOpen,$scopedOpen).Replace($upstreamGuard,$scopedGuard).Replace($upstreamMatch,$scopedMatch)
  }
  [void]$sb.Append("@@RECORD`nname: $($e.name)`nfn: $($e.fnName)`nworld: $($e.world)`ntrust: $(([string]$e.trust).ToLowerInvariant())`naliases: $(@($e.aliases) -join ' ')`ndeps: $(@($e.deps) -join ' ')`ncode:`n$code`n")
 }
 [IO.File]::WriteAllText($Output,$sb.ToString().Replace("`r`n","`n"),[Text.UTF8Encoding]::new($false))
 "{0} scriptlets, {1} bytes" -f @($entries).Count,(Get-Item $Output).Length
}finally{
 $srv.Stop();$ps.Dispose()
 Get-CimInstance Win32_Process|Where-Object{$_.Name -eq 'msedge.exe' -and $_.CommandLine -and $_.CommandLine.Contains($profile)}|ForEach-Object{Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue}
 Start-Sleep -Milliseconds 600;if(Test-Path $profile){Remove-Item $profile -Recurse -Force -ErrorAction SilentlyContinue}
}
