//! What Windows knows and Meniscus shows: the apps of the taskbar, open windows, icons, the wallpaper, the
//! time. Nothing here runs or is held between two calls. What a function asks another program about may be gone
//! by then: that gives nothing, never an error. Where COM is needed the caller's thread has it up.

pub mod apps;
pub mod bench;
pub mod clock;
pub mod icons;
pub mod photo;
pub mod items;
pub mod log;
pub mod wallpaper;

/// A picture: blue, green, red and alpha, each a byte, from the top row down. The colours are not multiplied by
/// alpha. It is written into files as it is.
#[derive(Clone)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

impl Image {
    /// The bytes with the colours multiplied by alpha, as they are drawn.
    pub fn to_premultiplied_bgra(&self) -> Vec<u8> {
        let mut out = self.bgra.clone();
        for px in out.as_chunks_mut::<4>().0 {
            let a = u32::from(px[3]);
            if a < 255 {
                for c in &mut px[..3] {
                    *c = ((u32::from(*c) * a + 127) / 255) as u8;
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::Image;

    #[test]
    fn colours_times_alpha() {
        let image = Image { width: 3, height: 1, bgra: vec![200, 100, 50, 128, 9, 9, 9, 0, 1, 2, 3, 255] };
        assert_eq!(image.to_premultiplied_bgra(), [100, 50, 25, 128, 0, 0, 0, 0, 1, 2, 3, 255]);
    }
}
