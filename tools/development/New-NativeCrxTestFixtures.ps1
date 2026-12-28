[CmdletBinding()]
param([Parameter(Mandatory)][string]$OutputDirectory,[switch]$Installable)
# Disposable signing keys exist only in memory; no production identity or trust store is used.
$ErrorActionPreference='Stop'
if(Test-Path $OutputDirectory){throw 'Use a fresh fixture output directory.'}
[void][IO.Directory]::CreateDirectory($OutputDirectory)
. (Join-Path $PSScriptRoot NativeTestCrypto.ps1) # Same fixtures under Windows PowerShell 5.1 and PowerShell 7
Add-Type -AssemblyName System.IO.Compression
function Varint([UInt64]$n){$b=[Collections.Generic.List[byte]]::new();do{$v=[byte]($n -band 127);$n=$n -shr 7;if($n){$v=$v -bor 128};$b.Add($v)}while($n);return ,$b.ToArray()}
function Field([int]$n,[byte[]]$bytes){return ,[byte[]]((Varint (($n -shl 3) -bor 2))+(Varint $bytes.Length)+$bytes)}
foreach($kind in @('rsa2048','p256','rsa1024','wrong-id')){
 $key=[RaijinTestCrypto]::NewKey($(if($kind -eq 'wrong-id'){'rsa2048'}else{$kind}))
 try{
  [byte[]]$pub=[RaijinTestCrypto]::Spki($key)
  [byte[]]$id=([RaijinTestCrypto]::Sha256($pub))[0..15]
  if($kind -eq 'wrong-id'){$id=New-Object byte[] 16}
  [byte[]]$signed=Field 1 $id
  [byte[]]$payload=[Text.Encoding]::UTF8.GetBytes('PK test-only signed payload; no executable extension')
  if($Installable){
   $memory=[IO.MemoryStream]::new();$zip=[IO.Compression.ZipArchive]::new($memory,[IO.Compression.ZipArchiveMode]::Create,$true)
   try{foreach($item in @(@('manifest.json','{"manifest_version":3,"name":"Raijin Store Fixture","version":"1.0","content_scripts":[{"matches":["http://127.0.0.1/*"],"js":["content.js"]}]}'),@('content.js',"document.title='STORE '+document.title;"))){$entry=$zip.CreateEntry($item[0]);$stream=$entry.Open();try{$bytes=[Text.Encoding]::UTF8.GetBytes($item[1]);$stream.Write($bytes,0,$bytes.Length)}finally{$stream.Dispose()}}}finally{$zip.Dispose()}
   $payload=$memory.ToArray();$memory.Dispose()
  }
  [byte[]]$data=[Text.Encoding]::ASCII.GetBytes("CRX3 SignedData`0")+[BitConverter]::GetBytes([uint32]$signed.Length)+$signed+$payload
  [byte[]]$sig=[RaijinTestCrypto]::Sign($key,$data)
  [byte[]]$proof=(Field 1 $pub)+(Field 2 $sig)
  [byte[]]$header=(Field $(if($kind -eq 'p256'){3}else{2}) $proof)+(Field 10000 $signed)
  [byte[]]$file=[Text.Encoding]::ASCII.GetBytes('Cr24')+[BitConverter]::GetBytes([uint32]3)+[BitConverter]::GetBytes([uint32]$header.Length)+$header+$payload
  [IO.File]::WriteAllBytes((Join-Path $OutputDirectory ($kind+'.crx')),$file)
  $hash=[RaijinTestCrypto]::Sha256($pub)
  $extensionId=-join @($hash[0..15]|ForEach-Object {[char](97+($_ -shr 4));[char](97+($_ -band 15))})
  @{id=$extensionId;sha256=[RaijinTestCrypto]::Hex([RaijinTestCrypto]::Sha256($file));size=$file.Length}|ConvertTo-Json|Set-Content (Join-Path $OutputDirectory ($kind+'.json'))
 }finally{([IDisposable]$key).Dispose()}
}
