//! Wi-Fi and Bluetooth, on or off. Windows answers in its own time: everything here waits on a
//! thread of its own.

use std::sync::Mutex;
use windows::Devices::Radios::{Radio, RadioKind, RadioState};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

/// Wi-Fi, then Bluetooth. None: this PC has none.
pub type Radios = [Option<bool>; 2];

static NOW: Mutex<Radios> = Mutex::new([None; 2]);
const KINDS: [RadioKind; 2] = [RadioKind::WiFi, RadioKind::Bluetooth];

pub fn now() -> Radios {
    NOW.lock().map_or([None; 2], |n| *n)
}

fn read() -> windows_core::Result<Radios> {
    let mut out = [None; 2];
    for radio in Radio::GetRadiosAsync()?.join()? {
        if let Some(i) = KINDS.iter().position(|k| radio.Kind() == Ok(*k)) {
            let on = radio.State()? == RadioState::On;
            out[i] = Some(on || out[i] == Some(true));
        }
    }
    Ok(out)
}

fn finish(to: isize, msg: u32) {
    if let (Ok(new), Ok(mut now)) = (read(), NOW.lock()) {
        *now = new;
    }
    // SAFETY: a post without pointers to our own window, which may be gone.
    let _ = unsafe { PostMessageW(Some(HWND(to as _)), msg, WPARAM(0), LPARAM(0)) };
}

/// Reads them, then posts `msg`.
pub fn look(hwnd: HWND, msg: u32) {
    let to = hwnd.0 as isize;
    std::thread::spawn(move || finish(to, msg));
}

/// Turns one on or off, then posts `msg`: with how it is, whatever was asked for.
pub fn turn(i: usize, on: bool, hwnd: HWND, msg: u32) {
    let to = hwnd.0 as isize;
    std::thread::spawn(move || {
        let _ = (|| -> windows_core::Result<()> {
            Radio::RequestAccessAsync()?.join()?;
            for radio in Radio::GetRadiosAsync()?.join()? {
                if radio.Kind()? == KINDS[i] {
                    radio.SetStateAsync(if on { RadioState::On } else { RadioState::Off })?.join()?;
                }
            }
            Ok(())
        })();
        finish(to, msg);
    });
}
