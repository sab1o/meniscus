//! Which of the languages is spoken where nobody chose one. The setup has this file too.

use windows::Win32::Globalization::{GetUserPreferredUILanguages, MUI_LANGUAGE_NAME};

include!("languages.rs");

/// The language of ours for one of Windows, such as `de-AT`.
pub fn like(windows: &str) -> Option<usize> {
    let low = windows.to_lowercase();
    let first = low.split('-').next().unwrap_or_default();
    let code = match first {
        "zh" if ["hant", "tw", "hk", "mo"].iter().any(|p| low.split('-').any(|l| l == *p)) => "zh-Hant",
        "zh" => "zh-Hans",
        "pt" if low == "pt-br" || low == "pt" => "pt-BR",
        "pt" => "pt-PT",
        "no" | "nn" => "nb",
        "tl" => "fil",
        "iw" => "he",
        other => other,
    };
    LANGUAGES.iter().position(|l| l.0 == code)
}

/// The languages Windows shows itself in, the most wanted first.
pub fn windows_languages() -> Vec<String> {
    let (mut n, mut long, mut names) = (0, 0, Vec::new());
    // SAFETY: first asks how long the list is, then fills that much.
    unsafe {
        if GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut n, None, &mut long).is_err() {
            return Vec::new();
        }
        names.resize(long as usize, 0u16);
        if GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut n, Some(windows_core::PWSTR(names.as_mut_ptr())), &mut long).is_err() {
            return Vec::new();
        }
    }
    names.split(|c| *c == 0).filter(|s| !s.is_empty()).map(String::from_utf16_lossy).collect()
}
