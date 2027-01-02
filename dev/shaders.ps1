# Compiles the shaders (the glass, and the pointer of instant replay) to the bytecode kept beside them, with the
# compiler that is part of Windows. Run it after changing one. Cross-building from Linux then needs no shader compiler.
$ErrorActionPreference = 'Stop'
Add-Type @'
using System;using System.Runtime.InteropServices;
public static class Hlsl{
 [DllImport("d3dcompiler_47.dll")]static extern int D3DCompile(byte[] src,IntPtr n,string name,IntPtr defs,IntPtr inc,string entry,string target,uint f1,uint f2,out IntPtr code,out IntPtr err);
 [DllImport("d3dcompiler_47.dll")]static extern int D3DStripShader(IntPtr code,IntPtr n,uint flags,out IntPtr blob);
 [UnmanagedFunctionPointer(CallingConvention.StdCall)]delegate IntPtr Get(IntPtr t);
 static IntPtr Call(IntPtr b,int slot){return ((Get)Marshal.GetDelegateForFunctionPointer(Marshal.ReadIntPtr(Marshal.ReadIntPtr(b),slot*IntPtr.Size),typeof(Get)))(b);}
 static byte[] Bytes(IntPtr b){var a=new byte[(int)Call(b,4)];Marshal.Copy(Call(b,3),a,0,a.Length);return a;}
 public static byte[] Make(byte[] src,string entry,string target){IntPtr c,e,s;
  if(D3DCompile(src,(IntPtr)src.Length,"shader",IntPtr.Zero,IntPtr.Zero,entry,target,0x8000,0,out c,out e)<0)throw new Exception(entry+": "+System.Text.Encoding.UTF8.GetString(Bytes(e)));
  // Without what is only for finding mistakes and for asking what is in it.
  if(D3DStripShader(Call(c,3),Call(c,4),3,out s)<0)throw new Exception(entry+": could not be stripped");return Bytes(s);}
}
'@
foreach ($shader in 'render\src\glass\glass', 'meniscus\src\replay\pointer') {
    $path = Join-Path (Resolve-Path (Join-Path $PSScriptRoot '..\crates')).Path $shader
    $from = [IO.File]::ReadAllBytes("$path.hlsl")
    foreach ($stage in @(('vertex', 'vs_5_0', 'vs'), ('pixel', 'ps_5_0', 'ps'), ('lens', 'ps_5_0', 'lens'), ('edge', 'ps_5_0', 'edge'))) {
        if ($stage[2] -in 'lens', 'edge' -and $shader -notlike '*glass') { continue }
        $made = [Hlsl]::Make($from, $stage[0], $stage[1])
        [IO.File]::WriteAllBytes("$path.$($stage[2]).cso", $made)
        "$(Split-Path $path -Leaf).$($stage[2]).cso: $($made.Length) bytes"
    }
}
