//! Text to be measured off the screen: Windows' own text writer, without a graphics device.

use windows::Win32::Graphics::DirectWrite::*;
use windows_core::{HSTRING, Result, w};

pub struct Text {
    pub factory: IDWriteFactory,
}

pub enum Align {
    Leading,
}

impl Text {
    /// The one all of the process shares. Any thread may ask for it.
    pub fn new() -> Result<Self> {
        // SAFETY: a plain creation call.
        Ok(Self { factory: unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED) }? })
    }

    /// One line, from the top on, that is never broken.
    pub fn format(&self, family: &str, size: f32, weight: DWRITE_FONT_WEIGHT, align: Align) -> Result<IDWriteTextFormat> {
        let align = match align {
            Align::Leading => DWRITE_TEXT_ALIGNMENT_LEADING,
        };
        // SAFETY: the names outlive the call that reads them.
        unsafe {
            let format = self.factory.CreateTextFormat(&HSTRING::from(family), None, weight, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size, w!("en-us"))?;
            format.SetTextAlignment(align)?;
            format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR)?;
            format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            Ok(format)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_format_is_what_was_asked_for() {
        let text = Text::new().unwrap();
        let format = text.format("Segoe UI", 14.0, DWRITE_FONT_WEIGHT_NORMAL, Align::Leading).unwrap();
        let mut size = DWRITE_TEXT_METRICS::default();
        // SAFETY: plain questions; the result is a local.
        unsafe {
            assert_eq!(format.GetFontSize(), 14.0);
            assert_eq!(format.GetWordWrapping(), DWRITE_WORD_WRAPPING_NO_WRAP);
            assert_eq!(format.GetTextAlignment(), DWRITE_TEXT_ALIGNMENT_LEADING);
            text.factory.CreateTextLayout(&['A' as u16], &format, 100.0, 100.0).unwrap().GetMetrics(&mut size).unwrap();
        }
        assert!(size.width > 0.0);
    }
}
