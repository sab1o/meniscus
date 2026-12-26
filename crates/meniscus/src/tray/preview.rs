//! Preview only. Explorer owns the live buttons. Registry snapshots supply artwork,
//! never membership or click targets. The replacement shell uses its own HICONs.
use super::sharp;
use std::sync::Mutex;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::{Com::*, Registry::*, Variant::VARIANT};
use windows::Win32::UI::{Accessibility::*, WindowsAndMessaging::*};
use windows_core::{Interface, PCWSTR, PWSTR, Result, w};

pub const READY: u32 = WM_APP + 19;

fn png(wic: &IWICImagingFactory, data: &[u8]) -> Result<shelldata::Image> {
    // SAFETY: stream and decoder are dropped before the input buffer.
    unsafe {
        let stream = wic.CreateStream()?;
        stream.InitializeFromMemory(data)?;
        let frame = wic.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?.GetFrame(0)?;
        let pixels = wic.CreateFormatConverter()?;
        pixels.Initialize(&frame, &GUID_WICPixelFormat32bppBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
        let (mut width, mut height) = (0, 0);
        pixels.GetSize(&mut width, &mut height)?;
        if width == 0 || height == 0 || width > 1024 || height > 1024 {
            return Err(windows_core::Error::from_hresult(windows::Win32::Foundation::E_INVALIDARG));
        }
        let mut bgra = vec![0; (width * height * 4) as usize];
        pixels.CopyPixels(std::ptr::null(), width * 4, &mut bgra)?;
        Ok(shelldata::Image { width, height, bgra })
    }
}

fn normalized(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

struct SnapshotEntry {
    data: Vec<u8>,
    /// The program, or what of Windows registered it.
    file: Option<String>,
}

fn resolve_path(path: &str) -> Option<String> {
    if path.is_empty() {
        return None;
    }
    if !path.starts_with('{') {
        return Some(path.to_string());
    }
    let (guid, rest) = path.split_once('\\')?;
    // SAFETY: parses a registry string GUID and frees the returned known-folder path buffer.
    unsafe {
        let id = CLSIDFromString(&windows_core::HSTRING::from(guid)).ok()?;
        let base = windows::Win32::UI::Shell::SHGetKnownFolderPath(&id, windows::Win32::UI::Shell::KF_FLAG_DEFAULT, None).ok()?;
        let text = base.to_string().ok();
        CoTaskMemFree(Some(base.0.cast()));
        text.map(|b| format!(r"{b}\{rest}"))
    }
}

fn put_entry(out: &mut std::collections::HashMap<String, SnapshotEntry>, key: String, entry: SnapshotEntry) {
    if let Some(existing) = out.get(&key)
        && existing.file.is_some()
        && entry.file.is_none()
    {
        return;
    }
    out.insert(key, entry);
}

fn pictures() -> std::collections::HashMap<String, SnapshotEntry> {
    let mut out = std::collections::HashMap::new();
    // SAFETY: read-only, bounded value buffers. No registry path is ever executed.
    unsafe {
        let mut root = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, w!(r"Control Panel\NotifyIconSettings"), Some(0), KEY_READ, &mut root).is_err() {
            return out;
        }
        for i in 0..4096 {
            let mut key = [0u16; 128];
            let mut len = key.len() as u32;
            if RegEnumKeyExW(root, i, Some(PWSTR(key.as_mut_ptr())), &mut len, None, None, None, None).is_err() {
                break;
            }
            let sub = PCWSTR(key.as_ptr());
            let string = |name| {
                let mut buf = [0u16; 1024];
                let mut size = std::mem::size_of_val(&buf) as u32;
                if RegGetValueW(root, sub, name, RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr().cast()), Some(&mut size)).is_err() {
                    return String::new();
                }
                String::from_utf16_lossy(&buf[..(size as usize / 2).saturating_sub(1)])
            };
            let mut size = 0;
            if RegGetValueW(root, sub, w!("IconSnapshot"), RRF_RT_REG_BINARY, None, None, Some(&mut size)).is_err() || size > 524288 {
                continue;
            }
            let mut data = vec![0u8; size as usize];
            if RegGetValueW(root, sub, w!("IconSnapshot"), RRF_RT_REG_BINARY, None, Some(data.as_mut_ptr().cast()), Some(&mut size)).is_err() {
                continue;
            }
            let tip = normalized(&string(w!("InitialTooltip")));
            let path = string(w!("ExecutablePath"));
            let guid = string(w!("IconGuid"));
            let stem = normalized(&std::path::Path::new(&path).file_stem().unwrap_or_default().to_string_lossy());
            let file = resolve_path(&path).filter(|p| std::path::Path::new(p).is_file());
            if !tip.is_empty() {
                put_entry(&mut out, tip, SnapshotEntry { data: data.clone(), file: file.clone() });
            }
            if guid.eq_ignore_ascii_case("{6DA68F06-00F1-4E6E-8158-7F1FFD4F9DB9}") {
                put_entry(&mut out, "bluetoothdevices".into(), SnapshotEntry { data: data.clone(), file: file.clone() });
            }
            if !stem.is_empty() {
                put_entry(&mut out, stem, SnapshotEntry { data, file });
            }
        }
        let _ = RegCloseKey(root);
    }
    out
}

fn artwork<'a>(images: &'a std::collections::HashMap<String, SnapshotEntry>, name: &str) -> Option<&'a SnapshotEntry> {
    let key = normalized(name);
    let initials: String = name.split_whitespace().filter_map(|s| s.chars().next()).flat_map(char::to_lowercase).collect();
    let first = normalized(name.split_whitespace().next().unwrap_or(""));
    images
        .get(&key)
        .or_else(|| images.get(&first))
        .or_else(|| images.get(&initials))
        .or_else(|| images.iter().filter(|(k, _)| k.len() >= 4 && key.ends_with(k.as_str())).max_by_key(|(k, _)| k.len()).map(|(_, v)| v))
        .or_else(|| images.get("securityhealthsystray").filter(|_| key.starts_with("windowssecurity")))
        .or_else(|| images.get(&format!("{first}64")))
        .or_else(|| images.get(&format!("{first}32")))
}

#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    tip: String,
    duplicate: usize,
    bar: bool,
}

fn buttons() -> Result<Vec<(Target, IUIAutomationElement)>> {
    let mut out = Vec::new();
    // SAFETY: UI Automation is used off the drawing thread. The child XAML host exposes
    // the buttons even when the overflow window is hidden.
    unsafe {
        let uia: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)?;
        let condition = uia.CreatePropertyCondition(UIA_AutomationIdPropertyId, &VARIANT::from("NotifyItemIcon"))?;
        for (bar, class) in [(false, w!("TopLevelWindowForOverflowXamlIsland")), (true, w!("Shell_TrayWnd"))] {
            let Ok(hwnd) = FindWindowW(class, None) else { continue };
            let root = if bar { hwnd } else { GetWindow(hwnd, GW_CHILD).unwrap_or(hwnd) };
            let Ok(element) = uia.ElementFromHandle(root) else { continue };
            let Ok(found) = element.FindAll(TreeScope_Descendants, &condition) else { continue };
            for i in 0..found.Length()? {
                let Ok(button) = found.GetElement(i) else { continue };
                let Ok(name) = button.CurrentName() else { continue };
                let tip = name.to_string();
                let duplicate = out.iter().filter(|(t, _): &&(Target, _)| t.tip == tip && t.bar == bar).count();
                out.push((Target { tip, duplicate, bar }, button));
            }
        }
    }
    Ok(out)
}

type Snapshot = Vec<(Target, String, Option<shelldata::Image>)>;
pub(super) static RESULT: Mutex<Option<Snapshot>> = Mutex::new(None);
static BUSY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// What is shown first: the snapshot, or what an earlier look found for it.
struct Job {
    at: usize,
    snapshot: Option<shelldata::Image>,
    file: Option<std::path::PathBuf>,
}

/// The icon of the running program by this name, for an entry without any picture.
fn running(name: &str, all: &[crate::ending::Proc]) -> Option<shelldata::Image> {
    let name = normalized(name);
    let is = |p: &&crate::ending::Proc| {
        let stem = normalized(&std::path::Path::new(&p.path).file_stem().unwrap_or_default().to_string_lossy());
        [normalized(&p.name), stem].iter().any(|k| k.len() >= 3 && name.starts_with(k.as_str()))
    };
    main(Some(std::path::Path::new(&all.iter().find(is)?.path)))
}

fn read() -> (Snapshot, Vec<Job>) {
    let images = pictures();
    // SAFETY: the calling thread initialized COM.
    let wic: Option<IWICImagingFactory> = unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok() };
    let mut jobs = Vec::new();
    let list = buttons()
        .unwrap_or_default()
        .into_iter()
        .enumerate()
        .map(|(at, (target, _))| {
            let name = target.tip.trim().lines().next().unwrap_or("Tray app").to_string();
            let entry = artwork(&images, &name);
            let snapshot = entry.and_then(|e| wic.as_ref().and_then(|wic| png(wic, &e.data).ok()));
            let file = entry.and_then(|e| e.file.clone()).map(std::path::PathBuf::from);
            let mut image = snapshot.clone();
            match snapshot.as_ref().map(|s| (s.width >= sharp::ENOUGH, sharp::known(s, file.as_deref()))) {
                Some((true, _)) => {}
                Some((false, Some(found))) if let Some(sharp) = found.as_ref().map(|f| f.image.clone()).or_else(|| main(file.as_deref())) => image = Some(sharp),
                _ => jobs.push(Job { at, snapshot, file }),
            }
            (target, name, image)
        })
        .collect();
    (list, jobs)
}

/// The program's own icon, where its small picture is found nowhere in large. Not for the parts of
/// Windows, whose icon says nothing, but for its task manager.
fn main(file: Option<&std::path::Path>) -> Option<shelldata::Image> {
    let path = file?.to_string_lossy().to_lowercase();
    let windows = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into()).to_lowercase();
    if path.starts_with(&windows) && !path.ends_with("taskmgr.exe") {
        return None;
    }
    shelldata::icons::icon_for_path(&path, 64).map(crate::art::trimmed)
}

/// Looks for the sharp pictures. True where one was found.
fn sharpen(list: &mut Snapshot, jobs: &[Job]) -> bool {
    let mut programs = None;
    let mut any = false;
    for job in jobs {
        let Some((_, name, image)) = list.get_mut(job.at) else { continue };
        let found = match &job.snapshot {
            Some(s) => sharp::find(s, job.file.as_deref()).map(|f| f.image).or_else(|| main(job.file.as_deref())),
            None => None,
        };
        // A program that moved with an update, or that Windows kept no picture of.
        let found = found.or_else(|| running(name, programs.get_or_insert_with(crate::ending::processes)));
        if found.is_some() {
            *image = found;
            any = true;
        }
    }
    any
}
pub fn request(hwnd: HWND, action: Option<(Target, bool)>) {
    use std::sync::atomic::Ordering;
    if action.is_none() && BUSY.swap(true, Ordering::AcqRel) {
        return;
    }
    let dest = hwnd.0 as isize;
    // SAFETY: COM objects never leave this worker. Only owned pixels and strings are shared.
    std::thread::spawn(move || unsafe {
        let ok = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
        if let Some((target, right)) = action {
            if ok && let Some((_, b)) = buttons().unwrap_or_default().into_iter().find(|(k, _)| k == &target) {
                if right {
                    let _ = b.cast::<IUIAutomationElement3>().and_then(|e| e.ShowContextMenu());
                } else if let Ok(invoke) = b.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId) {
                    let _ = invoke.Invoke();
                }
            }
        } else {
            let (mut list, jobs) = if ok { read() } else { Default::default() };
            let show = |list: Snapshot| {
                if let Ok(mut result) = RESULT.lock() {
                    *result = Some(list);
                }
                let _ = PostMessageW(Some(HWND(dest as _)), READY, WPARAM(0), LPARAM(0));
            };
            // What is there at once, then the sharp pictures as they are found.
            show(list.clone());
            if sharpen(&mut list, &jobs) {
                show(list);
            }
            BUSY.store(false, Ordering::Release);
        }
        if ok {
            CoUninitialize();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every small picture Windows keeps of this PC's tray icons, and below it what is shown in its
    /// place, as raw pixels for
    /// `ffmpeg -f rawvideo -pix_fmt bgra -s <the size it prints>`.
    #[test]
    #[ignore = "reads this PC; TRAY_SHEET=<file>"]
    fn sheet() {
        const CELL: usize = 30;
        const EACH: usize = 20;
        // SAFETY: COM of the test's thread.
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        // SAFETY: as above.
        let wic: IWICImagingFactory = unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }.unwrap();
        let mut all: Vec<_> = pictures().into_iter().filter_map(|(k, e)| Some((k, png(&wic, &e.data).ok()?, e.file.map(std::path::PathBuf::from)))).collect();
        all.sort_by(|a, b| a.0.cmp(&b.0));
        let (width, height) = (CELL * EACH, all.len().div_ceil(EACH) * CELL * 2);
        let mut out = vec![0x28u8; width * height * 4];
        for (n, (name, small, file)) in all.iter().enumerate() {
            let found = sharp::find(small, file.as_deref()).map(|f| f.image);
            let how = if small.width >= sharp::ENOUGH { "is large" } else if found.is_some() { "found" } else if main(file.as_deref()).is_some() { "own icon" } else { "NONE" };
            println!("{n:3} {how:9} {:3} {name} {}", small.width, file.as_ref().map_or(String::new(), |f| f.file_name().unwrap().to_string_lossy().into_owned()));
            let shown = found.or_else(|| main(file.as_deref()).filter(|_| small.width < sharp::ENOUGH)).unwrap_or_else(|| small.clone());
            for (row, picture) in [small, &shown].into_iter().enumerate() {
                let p = sharp::fit(picture, 26);
                let (left, top) = (n % EACH * CELL + 2, (n / EACH * 2 + row) * CELL + 2);
                for (i, c) in p.bgra.chunks_exact(4).enumerate() {
                    let (x, y) = (left + i % p.width as usize, top + i / p.width as usize);
                    if x < width && y < height {
                        for k in 0..3 {
                            let at = (y * width + x) * 4 + k;
                            out[at] = ((u32::from(c[k]) * u32::from(c[3]) + u32::from(out[at]) * (255 - u32::from(c[3]))) / 255) as u8;
                        }
                    }
                }
            }
        }
        println!("{width}x{height}");
        std::fs::write(std::env::var("TRAY_SHEET").unwrap(), out).unwrap();
    }
}
