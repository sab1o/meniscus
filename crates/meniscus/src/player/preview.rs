//! The small picture above the pointer on the line of the film: the nearest whole picture, read beside the film that
//! plays. The reader is there only while somebody points.

use render::Device;
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::time::Duration;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows_core::{Error, GUID, HSTRING, Result};

/// How large it is at most, in pixels.
const MOST: (u32, u32) = (384, 216);
/// Nobody pointed for so long: the file is let go.
const IDLE: Duration = Duration::from_secs(4);

pub struct Picture {
    pub size: (u32, u32),
    pub bgra: Vec<u8>,
}

pub struct Preview(Sender<f64>);

impl Preview {
    /// `film`: how large it is. `give` is called on the thread of the preview.
    pub fn new(dev: Device, path: String, film: (u32, u32), give: impl Fn(Picture) + Send + 'static) -> Self {
        let (ask, asked) = channel();
        let k = (f64::from(MOST.0) / f64::from(film.0)).min(f64::from(MOST.1) / f64::from(film.1)).min(1.0);
        // Halves of colour are shared by two pixels.
        let size = [film.0, film.1].map(|v| ((f64::from(v) * k) as u32).max(16) / 2 * 2);
        let _ = std::thread::Builder::new().name("preview".into()).spawn(move || {
            // SAFETY: COM and Media Foundation for this thread, balanced below; the reader is gone by then.
            unsafe {
                let com = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
                if MFStartup(MF_VERSION, MFSTARTUP_LITE).is_ok() {
                    super::hevc::ready(dev.card());
                    let mut film: Option<IMFSourceReader> = None;
                    loop {
                        let mut at = match asked.recv_timeout(if film.is_some() { IDLE } else { Duration::MAX }) {
                            Ok(at) => at,
                            Err(RecvTimeoutError::Timeout) => {
                                film = None;
                                continue;
                            }
                            Err(RecvTimeoutError::Disconnected) => break,
                        };
                        // Only where the pointer is now.
                        while let Ok(next) = asked.try_recv() {
                            at = next;
                        }
                        if film.is_none() {
                            film = open(&dev, &path, size).ok();
                        }
                        if let Some(bgra) = film.as_ref().and_then(|f| read(f, at, size).ok()) {
                            give(Picture { size: (size[0], size[1]), bgra });
                        }
                    }
                    drop(film);
                    let _ = MFShutdown();
                }
                if com {
                    CoUninitialize();
                }
            }
        });
        Self(ask)
    }

    pub fn ask(&self, at: f64) {
        let _ = self.0.send(at);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::player::films::{Made, film};

    #[test]
    #[ignore = "a measurement: reads pictures of a film of its own"]
    fn pictures_come_from_anywhere_in_it() {
        // SAFETY: COM of this thread, for as long as the test runs.
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).unwrap() };
        // SAFETY: as above.
        unsafe { MFStartup(MF_VERSION, MFSTARTUP_LITE).unwrap() };
        let dev = Device::new().unwrap();
        for (name, how) in [
            ("1080p60.mp4", Made { size: (1920, 1080), rate: 60, secs: 12, sounds: 2, hevc: false, turned: 0 }),
            ("2160p60.mp4", Made { size: (3840, 2160), rate: 60, secs: 8, sounds: 1, hevc: true, turned: 0 }),
            ("turned.mp4", Made { size: (640, 360), rate: 30, secs: 4, sounds: 1, hevc: false, turned: 90 }),
        ] {
            let path = film(name, &how);
            let size = if how.turned == 0 { [384, 216] } else { [120, 216] };
            let t = std::time::Instant::now();
            let f = open(&dev, &path.to_string_lossy(), size).unwrap();
            println!("{name}: open after {:.0?}", t.elapsed());
            for at in [3.0, 0.5, 2.0] {
                let t = std::time::Instant::now();
                let mut px = read(&f, at, size).unwrap();
                println!("  at {at} after {:.0?}", t.elapsed());
                px.iter_mut().skip(3).step_by(4).for_each(|a| *a = 255);
                assert!(px.chunks(4).any(|c| c[..3].iter().any(|&v| v > 60)), "it is black");
                let out = path.with_extension(format!("{at}.png"));
                std::fs::write(&out, crate::snip::picture::png(&px, size[0], size[1]).unwrap()).unwrap();
            }
        }
    }
}

const FILM: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;

fn open(dev: &Device, path: &str, size: [u32; 2]) -> Result<IMFSourceReader> {
    // SAFETY: objects of our own, used on this thread.
    unsafe {
        let mut how = None;
        MFCreateAttributes(&mut how, 2)?;
        let how = how.ok_or_else(Error::empty)?;
        how.SetUnknown(&MF_SOURCE_READER_D3D_MANAGER, &super::engine::manager(dev.card())?)?;
        how.SetUINT32(&MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, 1)?;
        let film = MFCreateSourceReaderFromURL(&HSTRING::from(path), &how)?;
        film.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
        film.SetStreamSelection(FILM, true)?;
        let out = MFCreateMediaType()?;
        out.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        out.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
        out.SetUINT64(&MF_MT_FRAME_SIZE, u64::from(size[0]) << 32 | u64::from(size[1]))?;
        film.SetCurrentMediaType(FILM, None, &out)?;
        Ok(film)
    }
}

fn read(film: &IMFSourceReader, at: f64, size: [u32; 2]) -> Result<Vec<u8>> {
    // SAFETY: a buffer that is read within the length it tells, while it is locked.
    unsafe {
        film.SetCurrentPosition(&GUID::zeroed(), &PROPVARIANT::from((at.max(0.0) * 1e7) as i64))?;
        // Some of the first answers have no picture with them.
        for _ in 0..40 {
            let (mut flags, mut sample) = (0, None);
            film.ReadSample(FILM, 0, None, Some(&mut flags), None, Some(&mut sample))?;
            if let Some(sample) = sample {
                let held = sample.ConvertToContiguousBuffer()?;
                let (mut from, mut n) = (std::ptr::null_mut(), 0);
                held.Lock(&mut from, None, Some(&mut n))?;
                let whole = size[0] as usize * size[1] as usize * 4;
                let px = (n as usize >= whole).then(|| std::slice::from_raw_parts(from, whole).to_vec());
                held.Unlock()?;
                return px.ok_or_else(Error::empty);
            }
            if flags & (MF_SOURCE_READERF_ENDOFSTREAM.0 | MF_SOURCE_READERF_ERROR.0) as u32 != 0 {
                break;
            }
        }
        Err(Error::empty())
    }
}
