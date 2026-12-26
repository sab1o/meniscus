# How long a folder takes in a new Files window, step by step, for dev/benchmark.ps1. What each step means stands in
# benchmarks/methodology/folders.md. It opens windows of the installed Meniscus on folders that it made itself, looks at
# the list in the middle of them, and closes them again. No key, no mouse. Nothing may lie over the window meanwhile.
param([Parameter(Mandatory)][string]$Out, [Parameter(Mandatory)][string]$Exe, [int]$Trials = 10, [int]$Warmups = 1, [int[]]$Sizes = (1000, 10000, 100000))
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\benchmark-common.ps1"
Add-Type -ReferencedAssemblies System.Drawing @'
using System;using System.Collections.Generic;using System.Diagnostics;using System.Drawing;using System.Drawing.Imaging;using System.Runtime.InteropServices;using System.Threading;
public static class Bf{
 [StructLayout(LayoutKind.Sequential)]struct R{public int l,t,r,b;}
 [DllImport("user32.dll",CharSet=CharSet.Unicode)]static extern IntPtr FindWindowEx(IntPtr p,IntPtr a,string c,string n);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)]static extern IntPtr GetProp(IntPtr h,string n);
 [DllImport("user32.dll")]static extern bool IsWindow(IntPtr h);
 [DllImport("user32.dll")]static extern bool IsWindowVisible(IntPtr h);
 [DllImport("user32.dll")]static extern bool GetWindowRect(IntPtr h,out R r);
 [DllImport("user32.dll")]static extern bool SetProcessDPIAware();
 [DllImport("user32.dll")]static extern bool PostMessage(IntPtr h,uint m,IntPtr w,IntPtr l);
 [DllImport("user32.dll")]static extern IntPtr SendMessageTimeout(IntPtr h,uint m,IntPtr w,IntPtr l,uint f,uint ms,out IntPtr r);
 [DllImport("user32.dll")]static extern uint GetWindowThreadProcessId(IntPtr h,out uint p);
 [DllImport("user32.dll",EntryPoint="GetWindowLongPtrW")]static extern IntPtr GetWindowLongPtr(IntPtr h,int n);
 // Without it a sleep of 1 ms takes up to 15.6, and so much too long is what comes out.
 [DllImport("winmm.dll")]static extern uint timeBeginPeriod(uint ms);
 [DllImport("winmm.dll")]static extern uint timeEndPeriod(uint ms);
 static List<IntPtr> All(){var s=new List<IntPtr>();IntPtr a=IntPtr.Zero;while((a=FindWindowEx(IntPtr.Zero,a,"meniscus.Files",null))!=IntPtr.Zero)s.Add(a);return s;}
 static IntPtr Waiting(){foreach(var h in All())if(GetProp(h,"meniscus.ready")!=IntPtr.Zero)return h;return IntPtr.Zero;}
 public static bool Waits(){return Waiting()!=IntPtr.Zero;}
 // As the dock tells the window that waits once the pointer comes near.
 public static void Near(){var h=Waiting();if(h!=IntPtr.Zero)PostMessage(h,0x8000+70,IntPtr.Zero,IntPtr.Zero);}
 // Ends the one that waits, as Meniscus does itself.
 public static void NoneWaits(){var h=Waiting();if(h!=IntPtr.Zero)PostMessage(h,0x10,IntPtr.Zero,IntPtr.Zero);}
 // Every third row of the picture, for later, and a number that differs when the picture does.
 static long Take(Bitmap b,out int[] all){int rows=(b.Height+2)/3;all=new int[rows*b.Width];var d=b.LockBits(new Rectangle(0,0,b.Width,b.Height),ImageLockMode.ReadOnly,PixelFormat.Format32bppRgb);for(int i=0;i<rows;i++)Marshal.Copy(new IntPtr(d.Scan0.ToInt64()+(long)i*3*d.Stride),all,i*b.Width,b.Width);b.UnlockBits(d);long s=17;foreach(var v in all)s=s*31+(v&0xF8F8F8);return s;}
 static bool Near(int a,int b){return Math.Abs((a&0xFF)-(b&0xFF))<=60&&Math.Abs(((a>>8)&0xFF)-((b>>8)&0xFF))<=60&&Math.Abs(((a>>16)&0xFF)-((b>>16)&0xFF))<=60;}
 // The ground of a picture is the colour most of it has.
 static int Ground(int[] p){var n=new Dictionary<int,int>();int best=0,many=0;foreach(var v in p){int k=v&0xFFFFFF,c;n.TryGetValue(k,out c);n[k]=++c;if(c>many){many=c;best=k;}}return best;}
 static double Like(int[] a,int[] b){double x=0,y=0,xx=0,yy=0,xy=0;int n=a.Length;for(int i=0;i<n;i++){double p=(a[i]>>8)&0xFF,q=(b[i]>>8)&0xFF;x+=p;y+=q;xx+=p*p;yy+=q*q;xy+=p*q;}double d=Math.Sqrt((xx-x*x/n)*(yy-y*y/n));return d<=0?0:(xy-x*y/n)/d;}
 public class Steps{public double started=-1,taken=-1,window=-1,visible=-1,answers=-1,opaque=-1,first=-1,names=-1,still=-1,look=-1;public int looks,lit;public uint process;public string wrong;}
 public static Steps Run(string exe,string at){
  SetProcessDPIAware();timeBeginPeriod(1);var o=new Steps();
  try{
   var had=new HashSet<IntPtr>();foreach(var h in All())if(IsWindowVisible(h))had.Add(h);
   var hidden=new HashSet<IntPtr>(All());var ready=Waiting();
   var t=Stopwatch.StartNew();Process.Start(new ProcessStartInfo(exe,"--files \""+at+"\""){UseShellExecute=false}).Dispose();o.started=t.Elapsed.TotalMilliseconds;
   IntPtr w=IntPtr.Zero;
   while(w==IntPtr.Zero&&t.ElapsedMilliseconds<8000){
    if(ready!=IntPtr.Zero&&o.taken<0&&(!IsWindow(ready)||GetProp(ready,"meniscus.ready")==IntPtr.Zero))o.taken=t.Elapsed.TotalMilliseconds;
    foreach(var h in All()){if(o.window<0&&(h==ready?o.taken>=0:!hidden.Contains(h)))o.window=t.Elapsed.TotalMilliseconds;if(!had.Contains(h)&&IsWindowVisible(h))w=h;}
    if(w==IntPtr.Zero)Thread.Sleep(1);}
   if(w==IntPtr.Zero){o.wrong="no window";return o;}
   o.visible=t.Elapsed.TotalMilliseconds;if(o.window<0)o.window=o.visible;GetWindowThreadProcessId(w,out o.process);
   // Beside the pictures, so that neither waits for the other: when it answers, and when it does not fade any more.
   var side=new Thread(()=>{IntPtr r2;if(SendMessageTimeout(w,0,IntPtr.Zero,IntPtr.Zero,2,8000,out r2)!=IntPtr.Zero)o.answers=t.Elapsed.TotalMilliseconds;
    while(t.ElapsedMilliseconds<9000){if(((long)GetWindowLongPtr(w,-20)&0x80000)==0){o.opaque=t.Elapsed.TotalMilliseconds;break;}Thread.Sleep(1);}});side.IsBackground=true;side.Start();
   R r;GetWindowRect(w,out r);double still=o.visible;
   // The list alone, without the bar and the places beside it.
   int x=r.l+(r.r-r.l)*2/5,y=r.t+(r.b-r.t)/4,cw=(r.r-r.l)/2,ch=(r.b-r.t)/2;long last=0;var steps=new List<KeyValuePair<double,int[]>>();int[] now;double from=t.Elapsed.TotalMilliseconds;
   using(var b=new Bitmap(cw,ch,PixelFormat.Format32bppRgb))using(var g=Graphics.FromImage(b))
    while(t.Elapsed.TotalMilliseconds-still<1300&&t.ElapsedMilliseconds<9000){g.CopyFromScreen(x,y,0,0,b.Size);long s=Take(b,out now);o.looks++;if(s!=last){last=s;still=t.Elapsed.TotalMilliseconds;steps.Add(new KeyValuePair<double,int[]>(still,now));}}
   o.look=(t.Elapsed.TotalMilliseconds-from)/Math.Max(1,o.looks);side.Join(200);
   // Each picture next to the last one: how many dots of the letters, and of the ground beside them, are as they stay.
   var end=steps[steps.Count-1].Value;int ground=Ground(end);foreach(var v in end)if(!Near(v,ground))o.lit++;o.still=still;
   foreach(var q in steps){int ink=0,bare=0;for(int i=0;i<end.Length;i++)if(Near(q.Value[i],end[i])){if(Near(end[i],ground))bare++;else ink++;}
    if(o.first<0&&Like(q.Value,end)>=0.5)o.first=q.Key;
    if(o.names<0&&o.lit>0&&ink>=o.lit*0.9&&bare>=(end.Length-o.lit)*0.9)o.names=q.Key;}
   if(o.lit<200)o.wrong="nothing to read was seen: is something over the window, or the screen off?";
   else if(t.ElapsedMilliseconds>=9000)o.wrong="it never stood still";
   return o;}
  finally{timeEndPeriod(1);}}
 public static void Close(uint p){foreach(var h in All()){uint q;GetWindowThreadProcessId(h,out q);if(q==p&&IsWindowVisible(h))PostMessage(h,0x10,IntPtr.Zero,IntPtr.Zero);}}
}
'@
function Wait-Ready([bool]$Is, [int]$Seconds) { $s = [Diagnostics.Stopwatch]::StartNew(); while ([Bf]::Waits() -ne $Is) { if ($s.Elapsed.TotalSeconds -gt $Seconds) { return $false }; Start-Sleep -Milliseconds 50 }; $true }
$top = Join-Path $env:TEMP "meniscus-lists-$PID"
try {
    foreach ($n in $Sizes) {
        $at = "$top\$n"; $null = [IO.Directory]::CreateDirectory($at)
        for ($i = 0; $i -lt $n; $i++) { [IO.File]::Create("$at\file $i.txt").Dispose() }
        Write-Line $Out ([ordered]@{ kind = 'files'; bench = 'folder'; workload = "$n files"; files = $n; bytes = 0 })
    }
    # Once each to begin with: after that every folder has been read before, and is in the file cache.
    $ways = 'waiting, pointer near', 'waiting', 'from scratch'
    foreach ($round in 1..($Warmups + $Trials)) {
        foreach ($n in $Sizes) {
            foreach ($turn in 0..2) {
                $way = $ways[($round + $turn) % 3]
                $wrong = $null
                # One waits again some seconds after the last one was used.
                if ($way -eq 'from scratch') { [Bf]::NoneWaits(); $there = Wait-Ready $false 5 } else { $there = Wait-Ready $true 20 }
                if ($way -eq 'waiting, pointer near') { [Bf]::Near(); Start-Sleep -Milliseconds 900 }
                if (-not $there) { $wrong = if ($way -eq 'from scratch') { 'one still waits' } else { 'none waits: does the dock run, and is a sixth of the memory free?' } }
                $l = [ordered]@{ kind = 'run'; bench = 'folder'; workload = "$n files"; way = $way; round = $round; turn = $turn + 1; warmup = $round -le $Warmups; ok = $true; ms = $null }
                $touched = [Bm]::Input()
                $s = if (-not $wrong) { [Bf]::Run($Exe, "$top\$n") }
                if ($s) {
                    # Time zero is just before the process is started that asks for the folder. -1: not seen.
                    foreach ($step in 'started', 'taken', 'window', 'visible', 'answers', 'first', 'names', 'opaque', 'still') { $l["${step}_ms"] = if ($s.$step -ge 0) { [math]::Round($s.$step, 2) } else { $null } }
                    $l.look_ms = [math]::Round($s.look, 2); $l.looks = $s.looks; $l.lit = $s.lit
                    $l.ms = $l.names_ms; $wrong = $s.wrong
                    if ($s.process) { [Bf]::Close($s.process) }
                }
                if (-not $wrong -and [Bm]::Input() -ne $touched) { $wrong = 'somebody used the PC meanwhile' }
                if ($wrong) { $l.ok = $false; $l.error = $wrong }
                Write-Line $Out $l
                Write-Host ("  {0}{1} files, {2}: {3}" -f $(if ($l.warmup) { '(warm-up) ' }), $n, $way, $(if ($wrong) { "WRONG: $wrong" } else { "names after $($l.names_ms) ms" }))
                Start-Sleep -Milliseconds 2500
            }
        }
    }
}
finally { if (Test-Path $top) { [IO.Directory]::Delete($top, $true) } }
