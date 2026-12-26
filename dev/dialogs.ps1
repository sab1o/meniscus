# Tests the window other programs pick files in, without the registry and without showing anything:
# the library is put in place of Windows' own for this process alone, and the picker answers by itself.
# All of it runs on a desktop of its own that is never switched to: should Windows' window come up after
# all, nobody sees it, it is noted and cancelled. With -Show it is shown, to be used by hand.
param([switch]$Show, [string]$Built, [string]$At, [string]$Log)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
if (-not $Built) { $Built = "$root\target\quick\x86_64-pc-windows-gnu\release" }
if (-not $At) { $At = "$root\target\dev\dialogs" }

if (-not $Show -and -not $Log) {
    $null = New-Item -ItemType Directory -Force $At; $to = "$At\log.txt"; Set-Content $to $null
    Add-Type @'
using System;using System.Runtime.InteropServices;
public static class Aside{
 [StructLayout(LayoutKind.Sequential,CharSet=CharSet.Unicode)]struct SI{public int cb;public string r,desktop,title;public int x,y,w,h,cx,cy,fill,flags;public short show,r2;public IntPtr r3,i,o,e;}
 [StructLayout(LayoutKind.Sequential)]struct PI{public IntPtr process,thread;public int pid,tid;}
 [DllImport("user32.dll",CharSet=CharSet.Unicode,SetLastError=true)]static extern IntPtr CreateDesktop(string n,IntPtr d,IntPtr m,int f,uint access,IntPtr sa);
 [DllImport("user32.dll")]static extern bool CloseDesktop(IntPtr d);
 [DllImport("kernel32.dll",CharSet=CharSet.Unicode,SetLastError=true)]static extern bool CreateProcess(string app,string line,IntPtr a,IntPtr b,bool inherit,uint flags,IntPtr env,string dir,ref SI si,out PI pi);
 [DllImport("kernel32.dll")]static extern uint WaitForSingleObject(IntPtr h,uint ms);
 [DllImport("kernel32.dll")]static extern bool TerminateProcess(IntPtr h,uint code);
 public static bool Run(string line,uint ms){var name="meniscus-test-"+System.Diagnostics.Process.GetCurrentProcess().Id;var d=CreateDesktop(name,IntPtr.Zero,IntPtr.Zero,0,0x10000000,IntPtr.Zero);if(d==IntPtr.Zero)throw new Exception("no desktop: "+Marshal.GetLastWin32Error());
  var si=new SI();si.cb=Marshal.SizeOf(typeof(SI));si.desktop=name;PI pi;if(!CreateProcess(null,line,IntPtr.Zero,IntPtr.Zero,false,0x08000000,IntPtr.Zero,null,ref si,out pi))throw new Exception("not started: "+Marshal.GetLastWin32Error());
  var done=WaitForSingleObject(pi.process,ms)==0;if(!done)TerminateProcess(pi.process,1);CloseDesktop(d);return done;}
}
'@
    $done = [Aside]::Run("powershell -NoProfile -STA -ExecutionPolicy Bypass -File `"$PSCommandPath`" -Built `"$Built`" -At `"$At`" -Log `"$to`"", 70000)
    Get-Content $to
    if (-not $done) { 'HANGS' }
    Get-Process Meniscus -ErrorAction SilentlyContinue | Where-Object { $_.Path -like "$At\*" } | Stop-Process -Force
    return
}

trap { say "STOPPED: $_"; break }
function say($words) { if ($Log) { Add-Content $Log $words } else { Write-Host $words } }
$null = New-Item -ItemType Directory -Force "$At\play\inner", "$At\data"
Copy-Item "$Built\Meniscus.exe" "$At\Meniscus.exe" -Force
Copy-Item "$Built\meniscus_dialog.dll" "$At\" -Force
'one' | Set-Content "$At\play\one.txt"; 'two' | Set-Content "$At\play\two.txt"; Remove-Item "$At\play\new*" -ErrorAction SilentlyContinue
# What the picker remembers stays out of the user's own.
if (-not $Show) { $env:LOCALAPPDATA = "$At\data"; $env:APPDATA = "$At\data" }
Add-Type -AssemblyName System.Windows.Forms
Add-Type @'
using System;using System.Text;using System.Threading;using System.Runtime.InteropServices;
public static class Stand{
 [DllImport("kernel32.dll",CharSet=CharSet.Unicode,SetLastError=true)]static extern IntPtr LoadLibrary(string p);
 [DllImport("kernel32.dll")]static extern IntPtr GetProcAddress(IntPtr h,string n);
 delegate int Get(ref Guid c,ref Guid i,out IntPtr o);
 [DllImport("ole32.dll")]static extern int CoRegisterClassObject(ref Guid c,IntPtr f,uint ctx,uint how,out uint cookie);
 public static void In(string dll){var h=LoadLibrary(dll);if(h==IntPtr.Zero)throw new Exception("not loaded: "+Marshal.GetLastWin32Error());
  var get=(Get)Marshal.GetDelegateForFunctionPointer(GetProcAddress(h,"DllGetClassObject"),typeof(Get));
  foreach(var s in new[]{"DC1C5A9C-E88A-4dde-A5A1-60F82A20AEF7","C0B4E2F3-BA21-4773-8DBA-335EC946EB8B"}){var c=new Guid(s);var i=new Guid("00000001-0000-0000-C000-000000000046");IntPtr o;uint k;
   Marshal.ThrowExceptionForHR(get(ref c,ref i,out o));Marshal.ThrowExceptionForHR(CoRegisterClassObject(ref c,o,1,1,out k));}}
 // Windows' own window, should it come: noted and cancelled.
 delegate bool P(IntPtr h,IntPtr l);[DllImport("user32.dll")]static extern bool EnumWindows(P p,IntPtr l);
 [DllImport("user32.dll")]static extern bool IsWindowVisible(IntPtr h);
 [DllImport("user32.dll")]static extern int GetClassName(IntPtr h,StringBuilder s,int n);
 [DllImport("user32.dll")]static extern int GetWindowThreadProcessId(IntPtr h,out int pid);
 [DllImport("user32.dll")]static extern bool PostMessage(IntPtr h,uint m,IntPtr w,IntPtr l);
 public static int Windows;
 public static void Watch(){var me=System.Diagnostics.Process.GetCurrentProcess().Id;var t=new Thread(()=>{var last=IntPtr.Zero;while(true){EnumWindows((h,l)=>{int p;GetWindowThreadProcessId(h,out p);var s=new StringBuilder(64);GetClassName(h,s,64);
   if(p==me&&s.ToString()=="#32770"&&IsWindowVisible(h)){if(h!=last){Windows++;last=h;}Thread.Sleep(300);PostMessage(h,0x111,(IntPtr)2,IntPtr.Zero);}return true;},IntPtr.Zero);Thread.Sleep(100);}});t.IsBackground=true;t.Start();}
 [StructLayout(LayoutKind.Sequential,CharSet=CharSet.Unicode)]class Ofn{public int size=Marshal.SizeOf(typeof(Ofn));public IntPtr owner,inst;public string filter;public IntPtr custom;public int maxc;public int idx;public IntPtr file;public int max;public IntPtr title;public int maxt;public string dir;public string cap;public int flags;public short off,ext;public string def;public IntPtr data,hook;public string tmpl;public IntPtr r1;public int r2;public int ex;}
 [DllImport("comdlg32.dll",CharSet=CharSet.Unicode)]static extern bool GetOpenFileNameW([In,Out]Ofn o);
 [DllImport("comdlg32.dll",CharSet=CharSet.Unicode)]static extern bool GetSaveFileNameW([In,Out]Ofn o);
 public static string Old(bool save,string dir){var o=new Ofn();o.filter="Text\0*.txt\0\0";o.file=Marshal.AllocHGlobal(1040);Marshal.WriteInt16(o.file,0);o.max=520;o.dir=dir;o.def="txt";o.flags=0x80000|(save?2:0x1000);return (save?GetSaveFileNameW(o):GetOpenFileNameW(o))?Marshal.PtrToStringUni(o.file):"cancelled";}
}
'@
# A window with controls of the program's own: only COM has those.
Add-Type @'
using System;using System.Runtime.InteropServices;using M=System.Runtime.InteropServices.MarshalAsAttribute;using U=System.Runtime.InteropServices.UnmanagedType;
[ComImport,Guid("43826d1e-e718-42ee-bc55-a1e261c37bfe"),InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]public interface IItem{void BindToHandler();void GetParent();void GetDisplayName(uint how,[M(U.LPWStr)]out string name);}
[ComImport,Guid("42f85136-db7e-439c-85f1-e4075d135fc8"),InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]public interface IDlg{[PreserveSig]int Show(IntPtr w);void SetFileTypes();void SetFileTypeIndex();void GetFileTypeIndex();void Advise(IEvents e,out uint k);void Unadvise();void SetOptions();void GetOptions();void SetDefaultFolder();void SetFolder(IItem i);void GetFolder();void GetCurrentSelection();void SetFileName();void GetFileName();void SetTitle();void SetOkButtonLabel();void SetFileNameLabel();void GetResult(out IItem i);}
[ComImport,Guid("e6fdd21a-163f-4975-9c8c-a69f1ba37034"),InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]public interface ICustom{void EnableOpenDropDown(uint id);void AddMenu(uint id,[M(U.LPWStr)]string s);void AddPushButton(uint id,[M(U.LPWStr)]string s);void AddComboBox(uint id);void AddRadioButtonList(uint id);void AddCheckButton(uint id,[M(U.LPWStr)]string s,[M(U.Bool)]bool on);void AddEditBox(uint id,[M(U.LPWStr)]string s);void AddSeparator(uint id);void AddText(uint id,[M(U.LPWStr)]string s);void SetControlLabel(uint id,[M(U.LPWStr)]string s);void GetControlState(uint id,out int s);void SetControlState(uint id,int s);void GetEditBoxText(uint id,[M(U.LPWStr)]out string s);void SetEditBoxText(uint id,[M(U.LPWStr)]string s);void GetCheckButtonState(uint id,[M(U.Bool)]out bool on);void SetCheckButtonState(uint id,[M(U.Bool)]bool on);void AddControlItem(uint id,uint item,[M(U.LPWStr)]string s);void RemoveControlItem(uint id,uint item);void RemoveAllControlItems(uint id);void GetControlItemState(uint id,uint item,out int s);void SetControlItemState(uint id,uint item,int s);void GetSelectedControlItem(uint id,out uint item);void SetSelectedControlItem(uint id,uint item);void StartVisualGroup(uint id,[M(U.LPWStr)]string s);void EndVisualGroup();void MakeProminent(uint id);}
[ComImport,Guid("973510db-7d7f-452b-8975-74a85828d354"),InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]public interface IEvents{[PreserveSig]int OnFileOk(IntPtr d);[PreserveSig]int OnFolderChanging(IntPtr d,IntPtr i);[PreserveSig]int OnFolderChange(IntPtr d);[PreserveSig]int OnSelectionChange(IntPtr d);[PreserveSig]int OnShareViolation(IntPtr d,IntPtr i,IntPtr r);[PreserveSig]int OnTypeChange(IntPtr d);[PreserveSig]int OnOverwrite(IntPtr d,IntPtr i,IntPtr r);}
[ComImport,Guid("36116642-D713-4b97-9B83-7484A9D00433"),InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]public interface IControlEvents{void OnItemSelected(IntPtr c,uint id,uint item);void OnButtonClicked(IntPtr c,uint id);void OnCheckButtonToggled(IntPtr c,uint id,[M(U.Bool)]bool on);void OnControlActivating(IntPtr c,uint id);}
public class Heard:IEvents,IControlEvents{public string all="";
 public int OnFileOk(IntPtr d){all+="ok";return 0;}public int OnFolderChanging(IntPtr d,IntPtr i){return 0;}public int OnFolderChange(IntPtr d){return 0;}public int OnSelectionChange(IntPtr d){return 0;}public int OnShareViolation(IntPtr d,IntPtr i,IntPtr r){return 0;}public int OnTypeChange(IntPtr d){return 0;}public int OnOverwrite(IntPtr d,IntPtr i,IntPtr r){return 0;}
 public void OnItemSelected(IntPtr c,uint id,uint item){all+="item "+id+"="+item+", ";}public void OnButtonClicked(IntPtr c,uint id){}public void OnCheckButtonToggled(IntPtr c,uint id,bool on){all+="check "+id+"="+on+", ";}public void OnControlActivating(IntPtr c,uint id){}}
public static class Added{
 [DllImport("shell32.dll",CharSet=CharSet.Unicode,PreserveSig=false)]static extern void SHCreateItemFromParsingName(string path,IntPtr bind,ref Guid iid,out IItem item);
 public static string Open(string dir,bool button){var d=(IDlg)Activator.CreateInstance(Type.GetTypeFromCLSID(new Guid("DC1C5A9C-E88A-4dde-A5A1-60F82A20AEF7")));var c=(ICustom)d;
  c.EnableOpenDropDown(1);c.AddControlItem(1,10,"Open");c.AddControlItem(1,11,"Open as a copy");
  c.StartVisualGroup(2,"Encoding:");c.AddComboBox(3);c.AddControlItem(3,30,"ANSI");c.AddControlItem(3,31,"UTF-8");c.SetSelectedControlItem(3,30);c.EndVisualGroup();
  c.AddCheckButton(4,"Read only",false);c.AddEditBox(5,"draft");if(button)c.AddPushButton(6,"Help");
  var heard=new Heard();uint k;d.Advise(heard,out k);var iid=typeof(IItem).GUID;IItem at;SHCreateItemFromParsingName(dir,IntPtr.Zero,ref iid,out at);d.SetFolder(at);
  if(d.Show(IntPtr.Zero)!=0)return "cancelled";
  IItem got;d.GetResult(out got);string path,words;got.GetDisplayName(0x80058000,out path);uint drop,pick;bool on;c.GetSelectedControlItem(1,out drop);c.GetSelectedControlItem(3,out pick);c.GetCheckButtonState(4,out on);c.GetEditBoxText(5,out words);
  return System.IO.Path.GetFileName(path)+" "+drop+" "+pick+" "+on+" "+words+" ["+heard.all+"]";}
}
'@
[Stand]::In("$At\meniscus_dialog.dll")
if (-not $Show) { [Stand]::Watch() }
$p = "$At\play"; $script:bad = 0
function same($what, $is, $want) { if ("$is" -ceq "$want") { say "ok    $what" } else { say "WRONG $what`: '$is', not '$want'"; $script:bad++ } }
function answer($a) { if (-not $Show) { $env:MENISCUS_ANSWER = $a } }
function ask($d, $a) { answer $a; $t = [Diagnostics.Stopwatch]::StartNew(); $r = $d.ShowDialog(); $script:took = $t.ElapsedMilliseconds; $r }
function ours($what) { same "$what, without Windows' window" ([Stand]::Windows) 0; [Stand]::Windows = 0 }
function windows($what) { same "$what, in Windows' own window" ([Stand]::Windows -gt 0) $true; [Stand]::Windows = 0 }

$o = New-Object Windows.Forms.OpenFileDialog; $o.InitialDirectory = $p; $o.Filter = 'Text|*.txt|All|*.*'
same 'open one' "$(ask $o 'one') $($o.FileName) $($o.FilterIndex)" "OK $p\one.txt 1"; say "      after $took ms"
$o.Multiselect = $true; $o.FileName = ''
same 'open two' "$(ask $o '"one.txt" "two.txt"') $($o.FileNames -join '|')" "OK $p\one.txt|$p\two.txt"
$o.Multiselect = $false; $o.FileName = ''
same 'one that is not there' (ask $o 'nothing.txt') 'Cancel'
ours 'opening'
$o.FileName = ''; $o.add_FileOk({ param($s, $e) $script:seen = $s.FileName; $e.Cancel = $true })
same 'the program says no' "$(ask $o 'two.txt') $seen" "Cancel $p\two.txt"
$s = New-Object Windows.Forms.SaveFileDialog; $s.InitialDirectory = $p; $s.Filter = 'Text|*.txt'
same 'save a new one' "$(ask $s 'new one.txt') $($s.FileName)" "OK $p\new one.txt"
$s.FileName = ''; $s.DefaultExt = 'txt'
same 'save a new one, its ending added' "$(ask $s 'new two') $($s.FileName)" "OK $p\new two.txt"
$s.FileName = ''
# The question whether to replace it has nobody to say yes.
same 'save over one, not confirmed' (ask $s 'one.txt') 'Cancel'
same 'save over one, confirmed' "$(ask $s 'one.txt?yes') $($s.FileName)" "OK $p\one.txt"
$s.FileName = ''; $s.OverwritePrompt = $false
same 'save over one, not asked' "$(ask $s 'one.txt') $($s.FileName)" "OK $p\one.txt"
ours 'saving'
answer 'one.txt'; same 'controls of its own, left as they were' ([Added]::Open($p, $false)) 'one.txt 10 30 False draft [ok]'
answer 'one.txt|1=11|3=31|4=1|5=new words'; same 'controls of its own, all changed' ([Added]::Open($p, $false)) 'one.txt 11 31 True new words [item 1=11, item 3=31, check 4=True, ok]'
ours 'controls of its own'
answer 'one.txt'; same 'a button of its own' ([Added]::Open($p, $true)) 'cancelled'; windows 'a button of its own'
answer 'two.txt'; same 'the older call, open' ([Stand]::Old($false, $p)) 'cancelled'; windows 'the older call, open'
answer 'new three'; same 'the older call, save' ([Stand]::Old($true, $p)) 'cancelled'; windows 'the older call, save'
Remove-Item "$At\Meniscus.away" -ErrorAction SilentlyContinue
Rename-Item "$At\Meniscus.exe" 'Meniscus.away'
$o = New-Object Windows.Forms.OpenFileDialog; $o.InitialDirectory = $p
same 'the picker is missing' (ask $o 'one.txt') 'Cancel'; windows 'the picker is missing'
# One that fails in other ways, put in its place: it must end in Windows' window just the same.
if (-not $Show) {
    Remove-Item "$At\fake.exe" -ErrorAction SilentlyContinue
    Add-Type -OutputAssembly "$At\fake.exe" -OutputType ConsoleApplication 'using System;class F{static void Main(){string l;while(!string.IsNullOrEmpty(l=Console.ReadLine())){}var how=Environment.GetEnvironmentVariable("MENISCUS_ANSWER");if(how=="silent")System.Threading.Thread.Sleep(20000);else if(how=="other words")Console.WriteLine("hello");else{Console.WriteLine("here");if(how=="nonsense")Console.WriteLine("nonsense");}}}'
    Copy-Item "$At\fake.exe" "$At\Meniscus.exe" -Force
    foreach ($how in 'silent', 'other words', 'ends without a word', 'nonsense') {
        same "a picker: $how" (ask $o $how) 'Cancel'; windows "a picker: $how"
        if ($how -eq 'silent') { same "      given up after 2 s ($took ms)" ($took -ge 1900 -and $took -lt 8000) $true }
    }
}
Copy-Item "$Built\Meniscus.exe" "$At\Meniscus.exe" -Force
Remove-Item "$At\Meniscus.away"
say "$bad wrong"
