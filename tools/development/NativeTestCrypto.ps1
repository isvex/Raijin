# Disposable test-only signing helpers that run in Windows PowerShell 5.1 (.NET Framework 4.8) and PowerShell 7 alike:
# in-memory RSA/P-256 keys, X.509 SubjectPublicKeyInfo built from the public parameters, PKCS#1 v1.5 and DER ECDSA
# signatures over SHA-256. No key is stored, no certificate store or production identity is touched.
if(-not ('RaijinTestCrypto' -as [type])){
 $refs=@(); if($PSVersionTable.PSVersion.Major -lt 6){$refs=@('System.Core','System.Numerics')}
 Add-Type -ReferencedAssemblies $refs -TypeDefinition @'
using System; using System.Collections.Generic; using System.Security.Cryptography;
public static class RaijinTestCrypto {
 public static object NewKey(string kind){ if(kind=="p256") return ECDsa.Create(ECCurve.NamedCurves.nistP256); return new RSACryptoServiceProvider(kind=="rsa1024"?1024:2048); }
 static byte[] Len(int n){ if(n<128) return new[]{(byte)n}; var b=new List<byte>(); while(n>0){ b.Insert(0,(byte)(n&255)); n>>=8; } b.Insert(0,(byte)(0x80|b.Count)); return b.ToArray(); }
 static byte[] Tlv(byte tag, params byte[][] parts){ var body=new List<byte>(); foreach(var p in parts) body.AddRange(p); var o=new List<byte>{tag}; o.AddRange(Len(body.Count)); o.AddRange(body); return o.ToArray(); }
 static byte[] Int(byte[] v){ int i=0; while(i<v.Length-1&&v[i]==0) i++; var t=new List<byte>(); if((v[i]&0x80)!=0) t.Add(0); for(;i<v.Length;i++) t.Add(v[i]); return Tlv(0x02,t.ToArray()); }
 static byte[] Bits(byte[] v){ var b=new byte[v.Length+1]; Buffer.BlockCopy(v,0,b,1,v.Length); return Tlv(0x03,b); }
 public static byte[] Spki(object key){
  var rsa=key as RSA; if(rsa!=null){ var p=rsa.ExportParameters(false);
   return Tlv(0x30, Tlv(0x30, new byte[]{0x06,0x09,0x2a,0x86,0x48,0x86,0xf7,0x0d,0x01,0x01,0x01}, new byte[]{0x05,0x00}), Bits(Tlv(0x30, Int(p.Modulus), Int(p.Exponent)))); }
  var ec=(ECDsa)key; var q=ec.ExportParameters(false).Q; var point=new byte[65]; point[0]=4; Buffer.BlockCopy(q.X,0,point,1,32); Buffer.BlockCopy(q.Y,0,point,33,32);
  return Tlv(0x30, Tlv(0x30, new byte[]{0x06,0x07,0x2a,0x86,0x48,0xce,0x3d,0x02,0x01}, new byte[]{0x06,0x08,0x2a,0x86,0x48,0xce,0x3d,0x03,0x01,0x07}), Bits(point));
 }
 public static byte[] Sign(object key, byte[] data){
  var rsa=key as RSA; if(rsa!=null) return rsa.SignData(data, HashAlgorithmName.SHA256, RSASignaturePadding.Pkcs1);
  var raw=((ECDsa)key).SignData(data, HashAlgorithmName.SHA256); var r=new byte[32]; var s=new byte[32]; Buffer.BlockCopy(raw,0,r,0,32); Buffer.BlockCopy(raw,32,s,0,32);
  return Tlv(0x30, Int(r), Int(s)); // IEEE P1363 r||s to the DER form CRX3 carries
 }
 public static byte[] Sha256(byte[] data){ using(var h=SHA256.Create()) return h.ComputeHash(data); }
 public static string Hex(byte[] data){ return BitConverter.ToString(data).Replace("-","").ToLowerInvariant(); }
}
'@
}
