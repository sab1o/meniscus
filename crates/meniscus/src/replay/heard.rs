//! What the PC plays, and the microphone where that is wanted, kept as it is: turning it into what a film holds waits
//! until one is saved.

use super::rice;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::{BLOB, CLSCTX_ALL, CoCreateInstance};
use windows::Win32::System::Variant::VT_BLOB;
use windows_core::{Interface, Result};

pub const RATE: u32 = 48_000;
/// A sound that comes this close after the last one goes on where that ended: Windows' clock trembles a little.
const CLOSE: i64 = 480;

/// A stretch of sound, two channels in turn.
pub struct Sound {
    /// When it began, by [`super::now`].
    pub at: i64,
    pub px: Vec<i16>,
}

impl Sound {
    fn ends(&self) -> i64 {
        self.at + (self.px.len() / 2) as i64 * 10_000_000 / i64::from(RATE)
    }
}

/// As it was heard where that is no larger than packed.
enum Samples {
    Plain(Box<[i16]>),
    Packed(Box<[u8]>),
}

pub struct Laid {
    at: i64,
    pairs: usize,
    px: Samples,
}

impl Laid {
    pub fn new(s: Sound) -> Self {
        let pairs = s.px.len() / 2;
        let px = rice::pack(&s.px).map_or_else(|| Samples::Plain(s.px.into_boxed_slice()), Samples::Packed);
        Self { at: s.at, pairs, px }
    }

    pub fn ends(&self) -> i64 {
        self.at + self.pairs as i64 * 10_000_000 / i64::from(RATE)
    }

}

pub type Sounds = Arc<Mutex<VecDeque<Arc<Laid>>>>;

/// One device that is listened to.
pub struct Ear {
    client: IAudioClient,
    takes: IAudioCaptureClient,
    id: String,
    mic: Option<String>,
}

/// None: what the PC plays. Else the microphone with that name, or Windows' own where it is empty or not there.
fn device(mic: Option<&str>) -> Result<(IMMDevice, String)> {
    // SAFETY: plain queries.
    let one = unsafe {
        let all: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        match mic {
            Some(id) => crate::mic::one(&all, id)?,
            None => all.GetDefaultAudioEndpoint(eRender, eConsole)?,
        }
    };
    let id = crate::mic::id_of(&one)?;
    Ok((one, id))
}

/// What the PC plays but for what this process does.
fn without_us() -> Result<IAudioClient> {
    #[windows_core::implement(IActivateAudioInterfaceCompletionHandler)]
    struct Done(std::sync::mpsc::Sender<()>);
    impl IActivateAudioInterfaceCompletionHandler_Impl for Done_Impl {
        fn ActivateCompleted(&self, _: windows_core::Ref<IActivateAudioInterfaceAsyncOperation>) -> Result<()> {
            let _ = self.0.send(());
            Ok(())
        }
    }
    let mut how = AUDIOCLIENT_ACTIVATION_PARAMS { ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK, ..Default::default() };
    how.Anonymous.ProcessLoopbackParams = AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS { TargetProcessId: std::process::id(), ProcessLoopbackMode: PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE };
    let mut told = std::mem::ManuallyDrop::new(PROPVARIANT::default());
    let (tell, tells) = std::sync::mpsc::channel();
    // SAFETY: the value points at `how`, which is there until Windows is done with it; it is not freed as if it were Windows' own.
    unsafe {
        let v = &mut *told.Anonymous.Anonymous;
        v.vt = VT_BLOB;
        v.Anonymous.blob = BLOB { cbSize: size_of_val(&how) as u32, pBlobData: (&raw mut how).cast() };
        let done: IActivateAudioInterfaceCompletionHandler = Done(tell).into();
        let work = ActivateAudioInterfaceAsync(VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK, &IAudioClient::IID, Some(&*told), &done)?;
        tells.recv_timeout(std::time::Duration::from_secs(2)).map_err(|_| windows_core::Error::empty())?;
        let (mut went, mut got) = (windows_core::HRESULT(0), None);
        work.GetActivateResult(&mut went, &mut got)?;
        went.ok()?;
        got.ok_or_else(windows_core::Error::empty)?.cast()
    }
}

impl Ear {
    /// `alone`: what this process plays is left out.
    pub fn open(mic: Option<&str>, alone: bool) -> Result<Self> {
        let (one, id) = device(mic)?;
        let how = WAVEFORMATEX { wFormatTag: WAVE_FORMAT_PCM as u16, nChannels: 2, nSamplesPerSec: RATE, nAvgBytesPerSec: RATE * 4, nBlockAlign: 4, wBitsPerSample: 16, cbSize: 0 };
        let back = if mic.is_some() { 0 } else { AUDCLNT_STREAMFLAGS_LOOPBACK };
        // SAFETY: a client of our own; the format outlives the call.
        unsafe {
            let client: IAudioClient = if alone { without_us()? } else { one.Activate(CLSCTX_ALL, None)? };
            // Two seconds of room: it is emptied four times a second.
            client.Initialize(AUDCLNT_SHAREMODE_SHARED, back | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, 20_000_000, 0, &how, None)?;
            let takes = client.GetService()?;
            client.Start()?;
            Ok(Self { client, takes, id, mic: mic.map(Into::into) })
        }
    }

    /// Whether another device is the one to listen to now.
    pub fn moved(&self) -> bool {
        device(self.mic.as_deref()).is_ok_and(|(_, id)| id != self.id)
    }

    /// What was heard since the last time.
    pub fn take(&self) -> Result<Option<Sound>> {
        let mut all: Option<Sound> = None;
        // SAFETY: each buffer is read as long as it says, before it is given back.
        unsafe {
            loop {
                if self.takes.GetNextPacketSize()? == 0 {
                    return Ok(all);
                }
                let (mut from, mut n, mut how, mut at) = (std::ptr::null_mut(), 0, 0, 0);
                self.takes.GetBuffer(&mut from, &mut n, &mut how, None, Some(&mut at))?;
                let quiet = how & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || from.is_null();
                // The mixer fills gaps by timestamp. A silent batch needs no PCM allocation.
                if quiet && all.is_none() {
                    self.takes.ReleaseBuffer(n)?;
                    continue;
                }
                let sound = all.get_or_insert_with(|| Sound { at: at as i64, px: Vec::with_capacity((u64::from(RATE) * super::FETCH.as_millis() as u64 / 1000 + 960) as usize * 2) });
                // A gap within one stretch: silence.
                let gap = (at as i64 - sound.ends()) * i64::from(RATE) / 10_000_000;
                if gap > CLOSE {
                    sound.px.resize(sound.px.len() + gap.min(i64::from(RATE)) as usize * 2, 0);
                }
                if quiet {
                    sound.px.resize(sound.px.len() + n as usize * 2, 0);
                } else {
                    sound.px.extend_from_slice(std::slice::from_raw_parts(from.cast::<i16>(), n as usize * 2));
                }
                self.takes.ReleaseBuffer(n)?;
            }
        }
    }
}

impl Drop for Ear {
    fn drop(&mut self) {
        // SAFETY: our own client.
        let _ = unsafe { self.client.Stop() };
    }
}

/// Silence need not be kept.
pub fn silent(s: &Sound) -> bool {
    s.px.iter().all(|v| *v == 0)
}

/// A save decodes only the stretch being mixed from each device, even for a five-minute clip.
#[derive(Default)]
pub struct Mixer {
    tracks: Vec<(Option<usize>, Vec<i16>)>,
    sum: Vec<i32>,
    out: Vec<i16>,
}

impl Mixer {
    pub fn mix(&mut self, all: &[Vec<Arc<Laid>>], from: i64, n: usize) -> &[i16] {
        self.tracks.resize_with(all.len(), Default::default);
        self.sum.clear();
        self.sum.resize(n * 2, 0);
        for (one, (loaded, samples)) in all.iter().zip(&mut self.tracks) {
            let mut goes_on = i64::MIN;
            for (i, s) in one.iter().enumerate() {
                let said = (s.at - from) * i64::from(RATE) / 10_000_000;
                let at = if (said - goes_on.max(-1 << 40)).abs() < CLOSE { goes_on } else { said };
                if at >= n as i64 {
                    break;
                }
                goes_on = at + s.pairs as i64;
                let (a, z) = (at.max(0), goes_on.min(n as i64));
                if a < z {
                    let px = match &s.px {
                        Samples::Plain(raw) => &raw[..],
                        Samples::Packed(bytes) => {
                            if *loaded != Some(i) {
                                rice::unpack(bytes, s.pairs, samples);
                                *loaded = Some(i);
                            }
                            &samples[..]
                        }
                    };
                    let px = &px[(a - at) as usize * 2..(z - at) as usize * 2];
                    for (to, v) in self.sum[a as usize * 2..].iter_mut().zip(px) {
                        *to += i32::from(*v);
                    }
                }
            }
        }
        self.out.clear();
        self.out.extend(self.sum.iter().map(|&v| v.clamp(-32768, 32767) as i16));
        &self.out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sound(at: i64, px: &[i16]) -> Arc<Laid> {
        Arc::new(Laid::new(Sound { at, px: px.to_vec() }))
    }

    fn mix(all: &[Vec<Arc<Laid>>], from: i64, n: usize) -> Vec<i16> {
        Mixer::default().mix(all, from, n).to_vec()
    }

    #[test]
    fn packing_is_lossless_even_at_the_extremes() {
        let mut seed = 1u32;
        for bits in [3, 11, 16] {
            let px: Vec<i16> = (0..24000).map(|_| {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                (seed as i32 >> (32 - bits)) as i16
            }).collect();
            let block = sound(0, &px);
            let bytes = match &block.px {
                Samples::Packed(b) => b.len(),
                Samples::Plain(b) => b.len() * 2,
            };
            println!("{bits} bit noise: 48000 -> {bytes} bytes");
            assert!(bytes <= 48000);
            if bits == 3 { assert!(bytes < 24000); }
            let all = [vec![block]];
            let mut m = Mixer::default();
            for i in 0..5 {
                assert_eq!(m.mix(&all, i * 500000, 2400), &px[i as usize * 4800..][..4800]);
            }
        }
        let px = [i16::MIN, i16::MAX, 0, -1].repeat(6000);
        assert_eq!(mix(&[vec![sound(0, &px)]], 0, 12000), px);
    }

    #[test]
    fn sounds_stand_where_they_were_heard_and_are_mixed() {
        // A thousandth of a second is 48 pairs.
        let ms = 10_000;
        let pc = vec![sound(0, &[1; 96]), sound(ms + 9, &[2; 96]), sound(100 * ms, &[30_000; 4])];
        let mic = vec![sound(ms, &[5; 4]), sound(100 * ms, &[30_000; 4])];
        let out = mix(&[pc, mic], 0, 4801);
        assert_eq!((out[0], out[95]), (1, 1));
        assert_eq!(out[96], 7, "both at once, without a gap where Windows' clock trembles");
        assert_eq!(out[100], 2);
        assert_eq!(out[200], 0, "silence between");
        assert_eq!(out[9600], 32767, "no louder than can be");
        // From the middle of a stretch.
        assert_eq!(mix(&[vec![sound(0, &[3; 96])]], ms / 2, 48)[..50], [[3i16; 48].as_slice(), &[0, 0]].concat()[..]);
    }
}
