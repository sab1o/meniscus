//! The kept seconds as a file any player and any chat shows: the film as the card wrote it, the sound made small.

use super::Block;
use super::heard::{Laid, Mixer, RATE};
use std::path::Path;
use std::sync::Arc;
use windows::Win32::Media::MediaFoundation::*;
use windows_core::{Error, HSTRING, Result};

/// So much sound is written at once, in pairs: a tenth of a second.
const PART: usize = RATE as usize / 10;

pub struct Clip {
    pub kind: IMFMediaType,
    /// From a whole picture on.
    pub film: Vec<Arc<Block>>,
    /// The PC's and the microphone's, whichever there are.
    pub sounds: Vec<Vec<Arc<Laid>>>,
    /// When it ends, by [`super::now`].
    pub until: i64,
}

// SAFETY: a description that nobody changes any more; the rest is plain memory.
unsafe impl Send for Clip {}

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

fn sound(format: &windows_core::GUID) -> Result<IMFMediaType> {
    // SAFETY: plain numbers written into an object of our own.
    unsafe {
        let t = MFCreateMediaType()?;
        t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
        t.SetGUID(&MF_MT_SUBTYPE, format)?;
        t.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, RATE)?;
        t.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
        t.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
        Ok(t)
    }
}

impl Clip {
    /// Written under another name first: a file that is there is whole.
    pub fn save(&self, to: &Path) -> Result<()> {
        let part = to.with_extension("part.mp4");
        let done = self.write(&part).and_then(|()| std::fs::rename(&part, to).map_err(Error::from));
        if done.is_err() {
            let _ = std::fs::remove_file(&part);
        }
        done
    }

    fn write(&self, to: &Path) -> Result<()> {
        let from = self.film.first().ok_or_else(Error::empty)?.frames[0].0;
        // SAFETY: objects of our own, used on this thread.
        unsafe {
            let mut how = None;
            MFCreateAttributes(&mut how, 1)?;
            let how = how.ok_or_else(Error::empty)?;
            how.SetUINT32(&MF_SINK_WRITER_DISABLE_THROTTLING, 1)?;
            let file = MFCreateSinkWriterFromURL(&HSTRING::from(to), None, &how)?;
            let film = file.AddStream(&self.kind)?;
            file.SetInputMediaType(film, &self.kind, None)?;
            let heard = if self.sounds.iter().any(|s| !s.is_empty()) {
                let small = sound(&MFAudioFormat_AAC)?;
                small.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, 24_000)?;
                let n = file.AddStream(&small)?;
                let whole = sound(&MFAudioFormat_PCM)?;
                whole.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 4)?;
                whole.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, RATE * 4)?;
                file.SetInputMediaType(n, &whole, None)?;
                Some(n)
            } else {
                None
            };
            let mut mixer = Mixer::default();
            file.BeginWriting()?;
            let long = (self.until - from).max(1);
            let pairs = |t: i64| t * i64::from(RATE) / 10_000_000;
            let time = |n: i64| n * 10_000_000 / i64::from(RATE);
            let mut said = 0i64;
            let mut say = |up_to: i64| -> Result<()> {
                let Some(stream) = heard else { return Ok(()) };
                while said < pairs(up_to) {
                    let n = PART.min((pairs(long) - said).max(1) as usize);
                    let px = mixer.mix(&self.sounds, from + time(said), n);
                    let bytes = std::slice::from_raw_parts(px.as_ptr().cast::<u8>(), px.len() * 2);
                    file.WriteSample(stream, &sample(bytes, time(said), time(n as i64))?)?;
                    said += n as i64;
                }
                Ok(())
            };
            let mut packets = self.film.iter().flat_map(|b| b.packets()).peekable();
            while let Some((at, whole, bytes)) = packets.next() {
                let next = packets.peek().map_or(self.until, |p| p.0);
                let s = sample(bytes, at - from, (next - at).max(1))?;
                if whole {
                    s.SetUINT32(&MFSampleExtension_CleanPoint, 1)?;
                }
                file.WriteSample(film, &s)?;
                say(next - from)?;
            }
            file.Finalize()
        }
    }
}
