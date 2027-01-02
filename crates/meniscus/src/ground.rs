//! What the sidebars of our windows stand on: the colours of the wallpaper, run into one another. The dock has the
//! wallpaper and keeps them in a file; the windows are programs of their own and only read that.

use crate::media::melted;
use shelldata::Image;
use std::path::PathBuf;
use std::sync::OnceLock;
use ui::Ui;

/// Pixels across one of them. The file holds the one for the dark and then the one for the light.
const SIDE: u32 = 24;
const ONE: usize = (SIDE * SIDE * 4) as usize;
/// How bright they may be there, so that words on the glass before them are read: white ones and black ones;
/// and how strong its colours are then.
const DARK: ([f32; 2], f32) = ([0.06, 0.2], 1.9);
const LIGHT: ([f32; 2], f32) = ([0.8, 0.9], 1.05);

/// For pictures, which come before any dock has run.
static GIVEN: OnceLock<Vec<u8>> = OnceLock::new();

fn place() -> Option<PathBuf> {
    Some(crate::boot::home()?.join("ground.bin"))
}

fn both(wallpaper: &Image) -> Vec<u8> {
    [DARK, LIGHT].into_iter().flat_map(|(range, strong)| melted(wallpaper, range, strong).bgra).collect()
}

/// Keeps the colours of this wallpaper, and lets our windows know if they are others than before.
pub fn keep(wallpaper: Option<&Image>) {
    let (Some(w), Some(to)) = (wallpaper.filter(|w| w.width > 0 && w.height > 0), place()) else { return };
    let new = both(w);
    if std::fs::read(&to).ok().as_ref() != Some(&new) && crate::config::write_atomic(&to, &new).is_ok() {
        crate::config::tell();
    }
}

pub fn give(wallpaper: &Image) {
    let _ = GIVEN.set(both(wallpaper));
}

/// What there is to stand on now. Nothing: the user wants none, or no dock has run yet.
fn now() -> Option<Vec<u8>> {
    if render::style::look().plain_sides {
        return None;
    }
    GIVEN.get().cloned().or_else(|| std::fs::read(place()?).ok()).filter(|all| all.len() == 2 * ONE)
}

/// Which it is, for who keeps a picture of a window.
pub fn mark() -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut h = DefaultHasher::new();
    now().hash(&mut h);
    h.finish()
}

/// Puts it under the sidebar of this window.
pub fn lay(ui: &Ui) {
    let all = now();
    let own = all.as_deref().map(|all| &all[if ui.dark() { 0..ONE } else { ONE..2 * ONE }]);
    ui.ground.replace(own.and_then(|bgra| ui.board.upload(SIDE, SIDE, bgra).ok()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_neither_too_bright_nor_too_dark() {
        for c in [[0, 0, 0], [255, 255, 255], [0, 255, 255], [255, 0, 0], [128, 128, 128]] {
            let all = both(&Image { width: 300, height: 200, bgra: [c[0], c[1], c[2], 255].repeat(60_000) });
            assert_eq!(all.len(), 2 * ONE);
            for (half, ([least, most], _)) in all.chunks_exact(ONE).zip([DARK, LIGHT]) {
                for px in half.chunks_exact(4) {
                    let y = (0.0722 * f32::from(px[0]) + 0.7152 * f32::from(px[1]) + 0.2126 * f32::from(px[2])) / 255.0;
                    assert!((least - 0.01..=most + 0.01).contains(&y), "{c:?}: {y}");
                }
            }
        }
    }
}
