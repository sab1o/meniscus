//! Run separately on a Windows desktop. Only the picker we spawn can receive input.
#![cfg(windows)]

use std::io::Write;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use windows::Win32::System::Com::*;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows_core::{BSTR, HSTRING, Result, w};

struct Trial(Child);

impl Drop for Trial {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
#[ignore = "Opens temporary Meniscus file pickers on the desktop"]
fn picker_automation() -> Result<()> {
    let folder = std::env::temp_dir().join(format!("meniscus-picker-{}", std::process::id()));
    std::fs::create_dir(&folder).unwrap();
    let file = folder.join("two words - café.txt");
    std::fs::write(&file, "untouched").unwrap();
    let sub = folder.join("subfolder");
    std::fs::create_dir(&sub).unwrap();
    // SAFETY: a fresh test thread, its own COM client and the window identified by title and child PID.
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        let uia: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)?;
        let walker = uia.ControlViewWalker()?;
        for kind in ["open", "folders", "save", "cancel", "list"] {
            let title = format!("Picker test {kind} {}", std::process::id());
            let mut trial = Trial(Command::new(env!("CARGO_BIN_EXE_Meniscus")).arg("--pick").env_remove("MENISCUS_ANSWER")
                .stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap());
            let child = &mut trial.0;
            let types = if kind == "list" { "type\tText files\t*.txt\ntype\tAll files\t*.*\n" } else { "" };
            writeln!(child.stdin.as_mut().unwrap(), "{types}title\t{title}\nkind\t{kind}\nfolder\t{}\nreplaces\nmust\n", folder.display()).unwrap();
            let start = Instant::now();
            let h = loop {
                let mut pid = 0;
                if let Ok(h) = FindWindowW(w!("meniscus.Pick"), &HSTRING::from(&title))
                    && GetWindowThreadProcessId(h, Some(&mut pid)) != 0 && pid == child.id() && IsWindowVisible(h).as_bool() {
                    break h;
                }
                assert!(start.elapsed().as_secs() < 10, "no picker for {kind}");
                std::thread::sleep(Duration::from_millis(40));
            };
            let root = uia.ElementFromHandle(h)?;
            assert_eq!(root.CurrentAutomationId()?.to_string(), "MeniscusPicker");
            let edit = walker.GetFirstChildElement(&root)?;
            let no = walker.GetNextSiblingElement(&edit)?;
            let yes = walker.GetNextSiblingElement(&no)?;
            for (element, id) in [(&edit, "FileName"), (&no, "Cancel"), (&yes, "Accept")] {
                assert_eq!(element.CurrentAutomationId()?.to_string(), id);
                let r = element.CurrentBoundingRectangle()?;
                assert!(r.right > r.left && r.bottom > r.top);
            }
            let value: IUIAutomationValuePattern = edit.GetCurrentPatternAs(UIA_ValuePatternId)?;
            let path = if kind == "folders" { &folder } else { &file };
            if kind == "list" {
                let back = walker.GetNextSiblingElement(&yes)?;
                let forward = walker.GetNextSiblingElement(&back)?;
                let address = walker.GetNextSiblingElement(&forward)?;
                let kinds = walker.GetNextSiblingElement(&address)?;
                let loc: IUIAutomationValuePattern = address.GetCurrentPatternAs(UIA_ValuePatternId)?;
                let filter: IUIAutomationValuePattern = kinds.GetCurrentPatternAs(UIA_ValuePatternId)?;
                assert_eq!(filter.CurrentValue()?.to_string(), "Text files");
                filter.SetValue(&BSTR::from("2"))?;
                assert_eq!(filter.CurrentValue()?.to_string(), "All files");
                assert!(filter.SetValue(&BSTR::from("3")).is_err());
                let item = |prefix: &str| -> Result<IUIAutomationElement> {
                    for _ in 0..80 {
                        let mut node = kinds.clone();
                        while let Ok(next) = walker.GetNextSiblingElement(&node) {
                            if next.CurrentAutomationId()?.to_string().starts_with(prefix) { return Ok(next); }
                            node = next;
                        }
                        std::thread::sleep(Duration::from_millis(40));
                    }
                    panic!("missing item {prefix}");
                };
                let dir = item("Folder:")?;
                dir.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId)?.Invoke()?;
                assert_eq!(loc.CurrentValue()?.to_string(), sub.to_string_lossy());
                back.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId)?.Invoke()?;
                assert_eq!(loc.CurrentValue()?.to_string(), folder.to_string_lossy());
                let row = item("File:")?;
                let selection: IUIAutomationSelectionItemPattern = row.GetCurrentPatternAs(UIA_SelectionItemPatternId)?;
                selection.Select()?;
                assert!(selection.CurrentIsSelected()?.as_bool());
                assert_eq!(value.CurrentValue()?.to_string(), file.file_name().unwrap().to_string_lossy());
            } else {
                value.SetValue(&BSTR::from(path.to_string_lossy().as_ref()))?;
                assert_eq!(value.CurrentValue()?.to_string(), path.to_string_lossy());
            }
            if kind == "cancel" {
                no.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId)?.Invoke()?;
            } else {
                let accept: IUIAutomationInvokePattern = yes.GetCurrentPatternAs(UIA_InvokePatternId)?;
                accept.Invoke()?;
                if kind == "save" {
                    std::thread::sleep(Duration::from_millis(200));
                    assert!(!yes.CurrentIsEnabled()?.as_bool());
                    assert!(accept.Invoke().is_err());
                    assert!(value.SetValue(&BSTR::from("other.txt")).is_err());
                    assert_eq!(std::fs::read_to_string(&file).unwrap(), "untouched");
                    // End the request as if its caller had closed. No file selection should be returned.
                    drop(child.stdin.take());
                } else {
                    writeln!(child.stdin.as_mut().unwrap(), "yes").unwrap();
                }
            }
            while child.try_wait().unwrap().is_none() {
                assert!(start.elapsed().as_secs() < 15, "picker stalled for {kind}");
                std::thread::sleep(Duration::from_millis(40));
            }
            let reply = std::io::read_to_string(child.stdout.take().unwrap()).unwrap();
            assert_eq!(reply.lines().any(|l| l == path.to_string_lossy()), matches!(kind, "open" | "folders" | "list"), "{reply}");
            assert!(reply.lines().any(|l| l == "cancel"));
        }
        drop(walker);
        drop(uia);
        CoUninitialize();
    }
    std::fs::remove_file(&file).unwrap();
    std::fs::remove_dir(sub).unwrap();
    std::fs::remove_dir(folder).unwrap();
    Ok(())
}
