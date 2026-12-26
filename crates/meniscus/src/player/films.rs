//! Films made for the tests, with nothing of the user in them.

use std::path::{Path, PathBuf};
use windows::Win32::Media::MediaFoundation::*;
use windows_core::{Error, HSTRING, Result};

pub struct Made {
    pub size: (u32, u32),
    pub rate: u32,
    pub secs: u32,
    /// How many sounds it has.
    pub sounds: u32,
    pub hevc: bool,
    /// Turned by so many degrees when it is seen.
    pub turned: u32,
}

/// In the target folder; made once.
pub fn film(name: &str, how: &Made) -> PathBuf {
    let dir = std::env::current_exe().unwrap().parent().unwrap().join("films");
    std::fs::create_dir_all(&dir).unwrap();
    let to = dir.join(name);
    if !to.is_file() {
        let part = to.with_extension("part.mp4");
        make(&part, how).unwrap();
        std::fs::rename(&part, &to).unwrap();
    }
    to
}

fn sample(bytes: &[u8], at: i64, long: i64) -> Result<IMFSample> {
    // SAFETY: a buffer of our own, written within the length it was made with.
    unsafe {
        let held = MFCreateMemoryBuffer(bytes.len() as u32)?;
        let mut to = std::ptr::null_mut();
        held.Lock(&mut to, None, None)?;
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), to, bytes.len());
        held.Unlock()?;
        held.SetCurrentLength(bytes.len() as u32)?;
        let s = MFCreateSample()?;
        s.AddBuffer(&held)?;
        s.SetSampleTime(at)?;
        s.SetSampleDuration(long)?;
        Ok(s)
    }
}

/// The brightness of the square at the top left says which second it is, and a bar runs across.
fn draw(px: &mut [u8], (w, h): (usize, usize), n: usize, rate: usize) {
    let bar = n * 8 % w;
    let shade = 20 + (n / rate * 20 % 220) as u8;
    for y in 0..h {
        for x in 0..w {
            let c = if x < h / 4 && y < h / 4 {
                [shade; 3]
            } else if (bar..bar + 24).contains(&x) {
                [90, 200, 250]
            } else {
                // NV12 needs no more detail than this.
                [(120 + y * 90 / h) as u8, (50 + x * 80 / w) as u8, (40 + (x + y) * 70 / (w + h)) as u8]
            };
            px[(y * w + x) * 4..][..3].copy_from_slice(&c);
        }
    }
}

fn make(to: &Path, how: &Made) -> Result<()> {
    let ((w, h), rate) = (how.size, how.rate);
    // SAFETY: objects of our own, used on this thread; COM runs on it.
    unsafe {
        MFStartup(MF_VERSION, MFSTARTUP_LITE)?;
        let mut a = None;
        MFCreateAttributes(&mut a, 2)?;
        let a = a.ok_or_else(Error::empty)?;
        a.SetUINT32(&MF_SINK_WRITER_DISABLE_THROTTLING, 1)?;
        a.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1)?;
        let file = MFCreateSinkWriterFromURL(&HSTRING::from(to), None, &a)?;
        let kind = |sub: &windows_core::GUID| -> Result<IMFMediaType> {
            let t = MFCreateMediaType()?;
            t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            t.SetGUID(&MF_MT_SUBTYPE, sub)?;
            t.SetUINT64(&MF_MT_FRAME_SIZE, u64::from(w) << 32 | u64::from(h))?;
            t.SetUINT64(&MF_MT_FRAME_RATE, u64::from(rate) << 32 | 1)?;
            t.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, 1 << 32 | 1)?;
            t.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
            Ok(t)
        };
        let out = kind(if how.hevc { &MFVideoFormat_HEVC } else { &MFVideoFormat_H264 })?;
        out.SetUINT32(&MF_MT_AVG_BITRATE, w * h * 4)?;
        if how.turned > 0 {
            out.SetUINT32(&MF_MT_VIDEO_ROTATION, how.turned)?;
        }
        let v = file.AddStream(&out)?;
        let takes = kind(&MFVideoFormat_RGB32)?;
        takes.SetUINT32(&MF_MT_DEFAULT_STRIDE, w * 4)?;
        file.SetInputMediaType(v, &takes, None)?;
        let mut heard = Vec::new();
        for _ in 0..how.sounds {
            let sound = |sub: &windows_core::GUID, per: u32| -> Result<IMFMediaType> {
                let t = MFCreateMediaType()?;
                t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
                t.SetGUID(&MF_MT_SUBTYPE, sub)?;
                t.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, 48_000)?;
                t.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
                t.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
                t.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, per)?;
                Ok(t)
            };
            let n = file.AddStream(&sound(&MFAudioFormat_AAC, 24_000)?)?;
            let pcm = sound(&MFAudioFormat_PCM, 192_000)?;
            pcm.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 4)?;
            file.SetInputMediaType(n, &pcm, None)?;
            heard.push(n);
        }
        file.BeginWriting()?;
        let mut px = vec![255u8; (w * h * 4) as usize];
        let one = 10_000_000 / i64::from(rate);
        for n in 0..rate * how.secs {
            draw(&mut px, (w as usize, h as usize), n as usize, rate as usize);
            file.WriteSample(v, &sample(&px, i64::from(n) * 10_000_000 / i64::from(rate), one)?)?;
            if n % rate == 0 {
                // A second of near silence.
                let quiet: Vec<u8> = (0..48_000i32).flat_map(|i| [((i / 60 % 2) * 6) as i16; 2]).flat_map(i16::to_le_bytes).collect();
                for &s in &heard {
                    file.WriteSample(s, &sample(&quiet, i64::from(n / rate) * 10_000_000, 10_000_000)?)?;
                }
            }
        }
        file.Finalize()
    }
}
