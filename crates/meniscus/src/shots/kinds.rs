//! The right-click menu of every kind of file, with what Windows and other programs really offer on
//! this PC, from a folder of made-up files.

use ::menu::worker::{self, Job, Reply};
use std::path::Path;
use std::time::{Duration, Instant};
use ui::point;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows_core::{Result, w};

const KINDS: [&str; 24] = [
    "Archive.zip", "Book.pdf", "Code.rs", "Disc.iso", "Font.ttf", "Letter.docx", "Movie.mp4", "Notes.txt", "Page.html", "Photo.png", "Picture.jpg", "Program.exe",
    "Script.ps1", "Settings.ini", "Setup.msi", "Sheet.xlsx", "Slides.pptx", "Song.mp3", "Start.bat", "Table.csv", "Torrent.torrent", "Unknown.zzz", "Web link.url", "No ending",
];

/// Waits for what the menu's thread found.
fn answer(to: HWND) -> Option<(u64, Vec<::menu::model::Entry>)> {
    let end = Instant::now() + Duration::from_secs(6);
    let mut msg = MSG::default();
    while Instant::now() < end {
        // SAFETY: messages of this thread; the reply owns its box.
        unsafe {
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == worker::reply_msg() && msg.hwnd == to {
                    if let Reply::Filled { gn, entries, .. } = *Box::from_raw(msg.lParam.0 as *mut Reply) {
                        return Some((gn, entries));
                    }
                } else {
                    DispatchMessageW(&msg);
                }
            }
        }
        std::thread::sleep(Duration::from_millis(3));
    }
    None
}

pub fn film(dev: &render::Device, dark: bool, folder: &Path) -> Result<()> {
    let at = std::env::temp_dir().join("meniscus-kinds");
    let _ = std::fs::create_dir_all(at.join("A folder"));
    for name in KINDS {
        let _ = std::fs::write(at.join(name), if name.ends_with(".url") { "[InternetShortcut]\r\nURL=https://example.com/\r\n" } else { "made up\r\n" });
    }
    // SAFETY: a window that only takes messages, of this thread.
    let to = unsafe { CreateWindowExW(WINDOW_EX_STYLE::default(), w!("Static"), None, WINDOW_STYLE::default(), 0, 0, 0, 0, Some(HWND_MESSAGE), None, None, None)? };
    let size = (1180, 1240);
    let mut files = crate::files::film_of(dev, size, dark, &at.to_string_lossy())?;
    let run = |files: &mut crate::files::Page, n: usize| -> Result<Option<(u64, String)>> {
        let mut said = None;
        for _ in 0..n {
            files.ready();
            for act in files.frame(super::FRAME)?.1 {
                if let crate::files::Do::Ask(gn, path) | crate::files::Do::Ground(gn, path) = act {
                    said = Some((gn, path));
                }
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        Ok(said)
    };
    run(&mut files, 120)?;
    let mut names: Vec<String> = files.middles().into_iter().map(|m| m.0).collect();
    names.push("empty place".into());
    for name in names {
        // Where it is now: they move when the pane beside them comes and goes.
        let spot = files.middles().into_iter().find(|m| m.0 == name).map_or(point(700.0, 1160.0), |m| m.1);
        files.ui.pointer = ui::touch::Pointer { at: Some(spot), menu: true, ..Default::default() };
        let mut said = run(&mut files, 1)?;
        files.ui.pointer = Default::default();
        said = run(&mut files, 90)?.or(said);
        let file = name.replace([' ', '.'], "-").to_lowercase();
        super::write(&folder.join(format!("k-{file}-1.png")), size, &files.ui.board.read()?)?;
        if let Some((gn, path)) = said {
            worker::send(if name == "empty place" { Job::Ground { gn, path, reply: to.0 as isize } } else { Job::Item { gn, path, reply: to.0 as isize } });
            let began = Instant::now();
            let Some((gn, entries)) = answer(to) else {
                println!("{name}: Windows said nothing in 6 s");
                continue;
            };
            println!("{name}: {} rows from Windows in {} ms", entries.len(), began.elapsed().as_millis());
            if name == "empty place" {
                println!("{}", entries.iter().map(|e| e.label.as_str()).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(", "));
            }
            files.more(gn, entries);
            files.grow();
            run(&mut files, 110)?;
            super::write(&folder.join(format!("k-{file}-2-more.png")), size, &files.ui.board.read()?)?;
        } else {
            println!("{name}: asked for nothing");
        }
        files.put_away();
        run(&mut files, 60)?;
    }
    // Only what was made here.
    for name in KINDS {
        let _ = std::fs::remove_file(at.join(name));
    }
    let _ = std::fs::remove_dir(at.join("A folder"));
    let _ = std::fs::remove_dir(&at);
    Ok(())
}
