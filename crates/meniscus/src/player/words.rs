//! What a film says of itself in words and numbers.

use windows::Win32::Globalization::{GetLocaleInfoEx, LOCALE_SENGLISHLANGUAGENAME};
use windows::Win32::Media::MediaFoundation::*;
use windows_core::HSTRING;

/// Films and subtitles have three letters where Windows wants two.
const LONG: [(&str, &str); 26] = [
    ("en", "eng"), ("de", "deu ger"), ("fr", "fra fre"), ("es", "spa"), ("it", "ita"), ("pt", "por"), ("nl", "nld dut"), ("pl", "pol"), ("ru", "rus"),
    ("uk", "ukr"), ("ja", "jpn"), ("zh", "zho chi"), ("ko", "kor"), ("tr", "tur"), ("sv", "swe"), ("da", "dan"), ("no", "nor nob"), ("fi", "fin"),
    ("cs", "ces cze"), ("hu", "hun"), ("el", "ell gre"), ("ar", "ara"), ("he", "heb"), ("hi", "hin"), ("ro", "ron rum"), ("vi", "vie"),
];

/// "eng", "en" or "en-US" as "English". None for what says nothing.
pub fn language(tag: &str) -> Option<String> {
    let tag = tag.trim();
    if tag.is_empty() || ["und", "mis", "zxx", "mul"].iter().any(|t| tag.eq_ignore_ascii_case(t)) {
        return None;
    }
    let low = tag.to_ascii_lowercase();
    let tag = LONG.iter().find(|l| l.1.split(' ').any(|t| t == low)).map_or(tag, |l| l.0);
    let mut b = [0u16; 86];
    // SAFETY: a question into a buffer of our own; it says how much it wrote, with a zero at the end.
    let n = unsafe { GetLocaleInfoEx(&HSTRING::from(tag), LOCALE_SENGLISHLANGUAGENAME, Some(&mut b)) };
    let name = String::from_utf16_lossy(&b[..(n - 1).max(0) as usize]);
    // For what it does not know Windows says "Unknown language (...)", or nothing.
    (!name.is_empty() && !name.starts_with("Unknown")).then_some(name)
}

/// How far apart two pictures are, in seconds.
pub fn apart(path: &str) -> Option<f64> {
    // SAFETY: a reader of our own; COM and Media Foundation run on this thread.
    let rate = unsafe {
        let r = MFCreateSourceReaderFromURL(&HSTRING::from(path), None).ok()?;
        r.GetNativeMediaType(MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32, 0).ok()?.GetUINT64(&MF_MT_FRAME_RATE).ok()?
    };
    let (n, of) = ((rate >> 32) as f64, (rate & 0xffff_ffff) as f64);
    (n > 0.0 && of > 0.0).then(|| (of / n).clamp(0.001, 1.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn languages_have_names() {
        assert_eq!(language("en").as_deref(), Some("English"));
        assert_eq!(language("deu").as_deref(), Some("German"));
        assert_eq!(language("GER").as_deref(), Some("German"));
        assert_eq!(language("pt-BR").as_deref(), Some("Portuguese"));
        assert_eq!(language("und"), None);
        assert_eq!(language(" "), None);
        assert_eq!(language("forced"), None);
    }
}
