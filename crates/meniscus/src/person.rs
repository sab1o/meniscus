//! The user as Windows knows them: the picture of their account.

use shelldata::Image;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HLOCAL, LocalFree};
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows::Win32::Security::{GetTokenInformation, PSID, TOKEN_QUERY, TOKEN_USER, TokenUser};
use windows::Win32::System::Com::*;
use windows::Win32::System::Registry::HKEY_LOCAL_MACHINE;
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows_core::{HSTRING, PWSTR};

/// The number Windows gives this account.
pub fn me() -> Option<String> {
    // SAFETY: a token of ours, closed again; the text is copied and given back.
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).ok()?;
        let mut room = [0u64; 32];
        let mut len = 0;
        let got = GetTokenInformation(token, TokenUser, Some(room.as_mut_ptr().cast()), size_of_val(&room) as u32, &mut len);
        let _ = CloseHandle(token);
        got.ok()?;
        said((*room.as_ptr().cast::<TOKEN_USER>()).User.Sid)
    }
}

/// The number of an account in letters, as Windows calls its folders by it.
pub fn said(sid: PSID) -> Option<String> {
    let mut words = PWSTR::null();
    // SAFETY: an account that outlives the call; the text is copied and given back.
    unsafe {
        ConvertSidToStringSidW(sid, &mut words).ok()?;
        let said = words.to_string().ok();
        LocalFree(Some(HLOCAL(words.0.cast())));
        said
    }
}

/// The picture, and the file it was read from: a new picture is a new file.
static FACE: Mutex<Option<(String, Arc<Image>)>> = Mutex::new(None);
static LOOKS: AtomicBool = AtomicBool::new(false);

/// The same again, for a picture that was changed since. Nothing before the first `look`.
pub fn look_again() {
    if LOOKS.load(Relaxed) {
        look();
    }
}

/// Reads the picture on a thread of its own.
pub fn look() {
    LOOKS.store(true, Relaxed);
    std::thread::spawn(|| {
        // SAFETY: COM of this thread, balanced below.
        let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
        let had = FACE.lock().ok().and_then(|f| f.as_ref().map(|f| f.0.clone()));
        let face = me().and_then(|me| {
            let key = format!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\AccountPicture\Users\{me}");
            let path = ["Image96", "Image192", "Image208", "Image240", "Image448", "Image64"].iter().find_map(|n| crate::files::beyond::text(HKEY_LOCAL_MACHINE, &key, n))?;
            if had.as_ref() == Some(&path) {
                return None;
            }
            Some((path.clone(), Arc::new(picture(&path).ok()?)))
        });
        if let (Some(face), Ok(mut to)) = (face, FACE.lock()) {
            *to = Some(face);
        }
        if com {
            // SAFETY: as above.
            unsafe { CoUninitialize() };
        }
    });
}

/// The picture, for every window that shows it, unless it is the one from the file `had`.
pub fn face(had: &str) -> Option<(String, Arc<Image>)> {
    FACE.try_lock().ok()?.as_ref().filter(|f| f.0 != had).cloned()
}

fn picture(path: &str) -> windows_core::Result<Image> {
    small_picture(path, 8192)
}

pub fn small_picture(path: &str, max: u32) -> windows_core::Result<Image> {
    // SAFETY: WIC of this thread; the pixels go to a buffer of their size.
    unsafe {
        let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let frame = wic.CreateDecoderFromFilename(&HSTRING::from(path), None, windows::Win32::Foundation::GENERIC_READ, WICDecodeMetadataCacheOnDemand)?.GetFrame(0)?;
        let pixels = wic.CreateFormatConverter()?;
        pixels.Initialize(&frame, &GUID_WICPixelFormat32bppBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
        let (mut w, mut h) = (0, 0);
        pixels.GetSize(&mut w, &mut h)?;
        if w == 0 || h == 0 || w > max || h > max { return Err(windows_core::Error::empty()); }
        let mut bgra = vec![0u8; (w * h * 4) as usize];
        pixels.CopyPixels(std::ptr::null(), w * 4, &mut bgra)?;
        Ok(Image { width: w, height: h, bgra })
    }
}

#[cfg(test)]
mod tests {
    /// Two docks, one on each screen: both get it.
    #[test]
    fn every_window_gets_the_picture() {
        let image = super::Image { width: 1, height: 1, bgra: vec![0; 4] };
        *super::FACE.lock().unwrap() = Some(("a".into(), super::Arc::new(image)));
        assert!(super::face("").is_some() && super::face("").is_some() && super::face("a").is_none());
    }

    #[test]
    fn this_account_has_a_number() {
        assert!(super::me().unwrap().starts_with("S-1-"));
    }
}
