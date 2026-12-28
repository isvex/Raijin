[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output)
# Universal Reader mode (ADR 0074), on owned loopback pages (no external traffic, disposable profile). Each page is a different way real sites are built; the reader tab's text and block types come from
# the fixture state file (native-reader-media-state.txt: shown count, header line + block types, plain text).
#   /semantic  <article> with site navigation, a sidebar, share buttons, related links, comments and a footer around it
#   /soup      no <article>/<main> at all: a div-soup blog (post body in plain divs and paragraphs next to a link-heavy sidebar)
#   /wrapped   <main> whose inner wrapper class contains "social-share" but which holds the whole article (must not be thrown away)
#   /br        text only in a div, paragraphs separated by <br><br>
#   /rich      headings, bulleted/nested/numbered lists, a quote, a code block, a figure caption, byline/date/site metadata
#   /long      300 paragraphs (the old limit was 128 blocks)
#   /rtl       a right-to-left article
#   /clean     a title with a site suffix and a permalink mark, citation markers, a hidden element holding CSS, and noscript text (none of which belong in the reader)
#   /plain     almost no text: refused
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path $Output){throw 'Use fresh output.'}
# A bare cargo output folder has no WebView2Loader.dll: the engine cannot start and every check would read as "unavailable" (2026-12-07).
if(!(Test-Path (Join-Path (Split-Path $NativeExe) WebView2Loader.dll))){throw 'NativeExe must be in a complete runtime folder (WebView2Loader.dll and Assets beside it).'}
function Free-Port{$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);try{$l.Start();$l.LocalEndpoint.Port}finally{$l.Stop()}}
$checks=[Collections.Generic.List[object]]::new();$failure=$null;$p=$null
function Check($name,$ok,$value){$checks.Add(@{name=$name;success=[bool]$ok;value="$value"});if(!$ok){throw "Failed: $name ($value)"}}
$sentence='This sentence carries enough ordinary words, commas, and detail to count as real article text for a reader view.'
$para={param($n,$t)"<p>$t $n. $sentence</p>"}
$he=[regex]::Unescape('שלום עולם, זהו משפט ארוך מספיק בעברית, כדי להיחשב כטקסט של מאמר ')
$pages=@{
 '/semantic'="<!doctype html><title>Semantic | Example News</title><body><nav><a href=/a>HOME LINK</a><a href=/b>NEWS LINK</a><a href=/c>SPORT LINK</a></nav><div class=sidebar><h3>SIDEBAR HEAD</h3><ul><li><a href=/x>Sidebar story one</a></li><li><a href=/y>Sidebar story two</a></li></ul></div><article><h1>Semantic title</h1>"+((1..5|%{& $para $_ 'Semantic body'}) -join '')+"<div class=share-buttons>SHARE THIS ARTICLE NOW ON EVERY SOCIAL NETWORK YOU KNOW</div><div class=related-posts><a href=/r1>RELATED ONE</a> <a href=/r2>RELATED TWO</a></div><section class=comments><h3>COMMENTS</h3><p>First commenter says a long thing that should never show up in the reader view of the article.</p></section></article><footer>FOOTER TEXT LINKS</footer>"
 '/soup'="<!doctype html><title>Soup blog</title><body><div id=top><a href=/>Home</a> <a href=/about>About</a> <a href=/contact>Contact</a></div><div id=side><a href=/1>Link one</a> <a href=/2>Link two</a> <a href=/3>Link three</a> <a href=/4>Link four</a></div><div id=wrap><div class=post-body><div class=title>Soup post title</div>"+((1..6|%{& $para $_ 'Soup body'}) -join '')+"</div></div><div id=bottom>Copyright and other legal small print text that goes on a bit but is not part of the story at all.</div>"
 '/wrapped'="<!doctype html><title>Wrapped</title><body><main><div class='social-share-layout'><h1>Wrapped title</h1>"+((1..6|%{& $para $_ 'Wrapped body'}) -join '')+"</div></main>"
 '/br'="<!doctype html><title>Break page</title><body><div id=nav><a href=/>Home</a></div><div class=entry>"+((1..5|%{"Break paragraph $_ . $sentence<br><br>"}) -join '')+"</div>"
 '/rich'="<!doctype html><html lang=en><head><title>Rich | Site</title><meta name=author content='By Jane Writer'><meta property=og:site_name content='The Example'><meta property=article:published_time content='2026-03-04T10:00:00Z'></head><body><article><h1>Rich title</h1><p>$sentence Intro.</p><h2>Second level heading</h2><p>$sentence Body one.</p><ul><li>Bullet alpha</li><li>Bullet beta<ul><li>Nested gamma</li></ul></li></ul><ol><li>Step one</li><li>Step two</li></ol><blockquote><p>A quoted sentence that is long enough to be a real quotation in the article.</p></blockquote><pre>let a = 1;`nlet b = 2;</pre><figure><img src=x.png><figcaption>Figure caption text</figcaption></figure><h3>Third level heading</h3><p>$sentence Body two.</p></article>"
 '/long'="<!doctype html><title>Long</title><body><article><h1>Long article</h1>"+((1..300|%{& $para $_ 'Long body'}) -join '')+"</article>"
 '/rtl'="<!doctype html><html dir=rtl lang=he><title>RTL</title><body dir=rtl><article><h1>Hebrew title</h1>"+((1..5|%{"<p>"+(($he*2)+" $_")+"</p>"}) -join '')+"</article>"
 '/clean'="<!doctype html><title>Clean page | Some Site</title><body><div class=entry><h1>Clean title<a class=headerlink href=#t>$([char]0xB6)</a></h1><p>$sentence First[12] with a hidden <span style='display:none'><style>.zz{color:red}</style></span>part kept clean.</p><p>$sentence Second paragraph.<noscript>NOSCRIPTTEXT</noscript></p><div>Third paragraph held directly in a div, with <span style='display:none'><style>.yy{color:blue}</style></span>a hidden part and enough words to count as article text for the reader.</div></div>"
 '/plain'="<!doctype html><title>Plain</title><div>short</div>"
}
$port=Free-Port;$data=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-reader-'+[guid]::NewGuid().ToString('N').Substring(0,8));[void][IO.Directory]::CreateDirectory($data)
$srv=[Net.HttpListener]::new();$srv.Prefixes.Add("http://127.0.0.1:$port/");$srv.Start()
$ps=[PowerShell]::Create();[void]$ps.AddScript({param($s,$pages)while($s.IsListening){try{$x=$s.GetContext();$h=$pages[$x.Request.Url.AbsolutePath];if(!$h){$h='<title>x</title>'};$b=[Text.Encoding]::UTF8.GetBytes($h);$x.Response.ContentType='text/html; charset=utf-8';$x.Response.OutputStream.Write($b,0,$b.Length);$x.Response.Close()}catch{break}}}).AddArgument($srv).AddArgument($pages);[void]$ps.BeginInvoke()
function Cmd($v,[int]$sec=10){$f=Join-Path $data "native-commands-$($p.Id).txt";[IO.File]::WriteAllText($f,$v);for($i=0;$i -lt $sec*10 -and (Test-Path $f);$i++){Start-Sleep -Milliseconds 100};Start-Sleep -Milliseconds 300}
function Parse($line){$m=@{};foreach($pair in $line -split ';'){$k,$v=$pair -split '=',2;$m[$k]=$v};[pscustomobject]$m}
function State{Cmd 'state';$l=@(Get-Content -Encoding UTF8 (Join-Path $data native-reader-media-state.txt));@{head=(Parse $l[0]);meta=(($l|?{$_ -match '^readermeta='})-replace '^readermeta=','');text=(($l|?{$_ -match '^text='})-replace '^text=','')}}
# Opens the page in tab 0, runs the reader on it and returns the state; the reader tab is then closed again.
function Active-Tab{Cmd 'state';@(Get-Content (Join-Path $data native-state.txt)|?{$_ -like 'tab=*' -and $_ -match ';active=true;'})[0]}
function Read-Page($path){
 Cmd "select:0";$before=[regex]::Match((Active-Tab),';navigation=([^;]+);').Value;Cmd "navigate-active:http://127.0.0.1:$port$path"
 # The reader refuses a page that is still loading (reader.rs), so wait for the load instead of a fixed delay (a fresh profile's first load can take longer than 3 s).
 # "Not loading" alone also describes the previous page before the new navigation has begun, so the navigation id must have changed too.
 for($i=0;$i -lt 60;$i++){Start-Sleep -Milliseconds 250;$t=Active-Tab;if($t -match ';loading=false;' -and [regex]::Match($t,';navigation=([^;]+);').Value -ne $before){break}}
 Start-Sleep -Milliseconds 500;Cmd 'reader';Start-Sleep 1;$s=State
 if($s.head.readers -ne '0'){Cmd 'close:1'}
 $s
}
try{
 $p=Start-Process $NativeExe -ArgumentList @('--data-dir',('"'+$data+'"'),'--test-open-file','--test-eager-home') -PassThru
 for($i=0;$i -lt 80;$i++){Start-Sleep -Milliseconds 250;try{Cmd 'state' 2;break}catch{}}
 $s=Read-Page '/semantic'
 Check 'a semantic article opens with only its own paragraphs' ($s.head.reader -eq 'shown:5' -and $s.text -like 'Semantic title\n\nSemantic body 1.*' -and $s.text -like '*Semantic body 5.*') "$($s.head.reader) $($s.text.Substring(0,[Math]::Min(100,$s.text.Length)))"
 Check 'navigation, sidebar, share bar, related links, comments and footer are left out' ($s.text -notmatch 'HOME LINK|SIDEBAR|SHARE THIS|RELATED|COMMENTS|First commenter|FOOTER') $s.text
 $s=Read-Page '/soup'
 Check 'a page with no article or main element is still read (densest text block)' ($s.head.reader -eq 'shown:6' -and $s.text -like '*Soup body 1.*' -and $s.text -like '*Soup body 6.*') "$($s.head.reader) $($s.text.Substring(0,[Math]::Min(100,$s.text.Length)))"
 Check 'its link lists and small print are left out' ($s.text -notmatch 'Link one|Home|Copyright') $s.text
 $s=Read-Page '/wrapped'
 Check 'a wrapper whose class says "share" is not thrown away when it holds the article' ($s.head.reader -eq 'shown:6') "$($s.head.reader)"
 $s=Read-Page '/br'
 Check 'paragraphs separated by line breaks in a plain div become separate blocks' ($s.head.reader -eq 'shown:5' -and $s.text -like '*Break paragraph 1*\n\nBreak paragraph 2*') "$($s.head.reader)"
 $s=Read-Page '/rich'
 $m=$s.meta -split '\|'
 Check 'the header shows site, author, date and reading time' ($m[0] -eq ('The Example {0} Jane Writer {0} 2026-03-04 {0} 1 min read' -f [char]0xB7)) $m[0]
 Check 'block types are kept: headings, paragraphs, bullets, nested bullet, numbers, quote, code, caption' ($m[1] -eq 'p2pllmnnqcf3p') $m[1]
 Check 'the code block keeps its line break and the numbers keep their order' ($s.text -like '*let a = 1;\nlet b = 2;*' -and $s.text -like '*1.*Step one*2.*Step two*') $s.text
 $s=Read-Page '/long'
 Check 'a long article is not cut at the old 128-block limit' ($s.head.reader -eq 'shown:300') $s.head.reader
 $s=Read-Page '/rtl'
 Check 'a right-to-left article opens' ($s.head.reader -eq 'shown:5') $s.head.reader
 $s=Read-Page '/clean'
 $bad='color:|NOSCRIPT|\[12\]|Some Site|'+[char]0xB6
 Check 'hidden CSS, noscript text, citation markers and permalink marks stay out of the article and its title' ($s.head.reader -eq 'shown:3' -and $s.text -like 'Clean title\n\nThis sentence*' -and $s.text -notmatch $bad) "$($s.head.reader) $($s.text.Substring(0,[Math]::Min(120,$s.text.Length)))"
 $s=Read-Page '/plain'
 Check 'a page without article text is refused' ($s.head.reader -eq 'no-article' -and $s.head.readers -eq '0') $s.head.reader
}catch{$failure=$_.Exception.Message;throw}finally{
 if($p -and !$p.HasExited){Stop-NativeFixture $p $data;[void]$p.WaitForExit(12000);if(!$p.HasExited){Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue}}
 $srv.Stop();$ps.Dispose()
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;failure=$failure;checks=$checks.ToArray();scope='Owned disposable profile, loopback pages only. Text and block types come from the fixture state file; how the typeset view looks is checked by screenshot, not here.'}|ConvertTo-Json -Depth 5|Set-Content -LiteralPath $Output
}
$checks|ForEach-Object{[pscustomobject]$_}|Format-Table name,success,value -AutoSize
