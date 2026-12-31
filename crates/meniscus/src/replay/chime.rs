//! Two soft bells once a clip is saved. The process that films plays them itself: for as long as they sound it listens
//! to the PC without what comes from itself, so that they are in no clip.

use super::heard::RATE;
use std::sync::OnceLock;
use std::time::Duration;
use windows::Win32::Media::Audio::*;
use windows_core::PCWSTR;

/// After this long there is nothing of it left.
pub const LASTS: Duration = Duration::from_millis(1100);

/// The second begins while the first fades.
const BELLS: [(f32, f32); 2] = [(0.0, 880.0), (0.11, 1318.5)];
const LOUD: f32 = 0.13;

/// A sound file of it, in memory.
fn made() -> Vec<u8> {
    let count = (LASTS.as_secs_f32() * 0.8 * RATE as f32) as usize;
    let mut out = Vec::with_capacity(44 + count * 2);
    let bytes = (count * 2) as u32;
    out.extend(b"RIFF");
    out.extend((36 + bytes).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    [1u16, 1].iter().for_each(|v| out.extend(v.to_le_bytes()));
    [RATE, RATE * 2].iter().for_each(|v| out.extend(v.to_le_bytes()));
    [2u16, 16].iter().for_each(|v| out.extend(v.to_le_bytes()));
    out.extend(b"data");
    out.extend(bytes.to_le_bytes());
    for n in 0..count {
        let now = n as f32 / RATE as f32;
        let v: f32 = BELLS.iter().map(|(from, pitch)| {
            let t = now - from;
            if t <= 0.0 { return 0.0 }
            let turn = t * pitch * std::f32::consts::TAU;
            // Struck softly; what is above the note itself is gone first.
            (t / 0.006).min(1.0) * (turn.sin() * (-t * 7.0).exp() + 0.18 * (turn * 2.0).sin() * (-t * 14.0).exp())
        }).sum();
        // It ends in nothing, not in a click.
        let end = ((count - n) as f32 / (0.05 * RATE as f32)).min(1.0);
        out.extend(((v * LOUD * end * 32767.0) as i16).to_le_bytes());
    }
    out
}

pub fn play() {
    if !cfg!(test) {
        rings();
    }
}

fn rings() {
    static SOUND: OnceLock<Vec<u8>> = OnceLock::new();
    let sound = SOUND.get_or_init(made);
    // SAFETY: the bytes are a whole sound file, and stay for good.
    let _ = unsafe { PlaySoundW(PCWSTR(sound.as_ptr().cast()), None, SND_MEMORY | SND_ASYNC | SND_NODEFAULT) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_soft_and_ends_in_silence() {
        let all = made();
        assert_eq!(u32::from_le_bytes(all[4..8].try_into().unwrap()) as usize + 8, all.len());
        let px: Vec<i16> = all[44..].chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect();
        let most = px.iter().map(|v| i32::from(*v).abs()).max().unwrap();
        assert!((2000..9000).contains(&most), "{most}");
        assert!(px[px.len() - 20..].iter().all(|v| v.abs() < 40));
    }

    /// How much of the second bell there is in a sound.
    fn bell(px: &[i16]) -> f64 {
        let (mut a, mut b) = (0.0, 0.0);
        for (n, v) in px.iter().step_by(2).enumerate() {
            let turn = n as f64 / f64::from(RATE) * f64::from(BELLS[1].1) * std::f64::consts::TAU;
            (a, b) = (a + f64::from(*v) * turn.sin(), b + f64::from(*v) * turn.cos());
        }
        (a * a + b * b).sqrt() / (px.len() / 2).max(1) as f64
    }

    /// Plays it, once.
    #[test]
    #[ignore = "is heard"]
    fn no_clip_has_it() {
        use super::super::heard::Ear;
        use windows::Win32::System::Com::*;
        // SAFETY: this thread's own.
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let (all, past) = (Ear::open(None, false).unwrap(), Ear::open(None, true).unwrap());
        let began = super::super::now();
        rings();
        std::thread::sleep(LASTS);
        let (all, past) = (all.take().unwrap().unwrap(), past.take().unwrap());
        let (heard, kept) = (bell(&all.px), past.as_ref().map_or(0.0, |s| bell(&s.px)));
        println!("with it {heard:.1}, past it {kept:.1}; from {} and {:?} ms", (all.at - began) / 10_000, past.as_ref().map(|s| (s.at - began) / 10_000));
        assert!(heard > 1.0 && kept < heard / 20.0);
        // By the same clock. It may begin later: silence is not handed over.
        assert!(past.is_none_or(|s| s.at >= all.at - 1_000_000 && s.at < began + LASTS.as_nanos() as i64 / 100 + 1_000_000));
    }
}
