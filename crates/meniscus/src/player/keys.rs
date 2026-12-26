//! What the keys do to a film.

use windows::Win32::UI::Input::KeyboardAndMouse::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Key {
    Toggle,
    /// So many seconds on or back.
    By(f64),
    Step(bool),
    Louder(f32),
    Mute,
    Full,
    Escape,
    /// The next speed, or the one before.
    Faster(bool),
    First,
    Last,
    /// Another film of the folder.
    Go(isize),
    /// Subtitles on or off.
    Words,
    Copy,
    Delete,
    Close,
}

pub fn key(k: VIRTUAL_KEY, ctrl: bool, shift: bool) -> Option<Key> {
    Some(match k {
        VK_W if ctrl => Key::Close,
        VK_C if ctrl && shift => Key::Copy,
        VK_LEFT if ctrl => Key::Go(-1),
        VK_RIGHT if ctrl => Key::Go(1),
        _ if ctrl => return None,
        VK_PRIOR => Key::Go(-1),
        VK_NEXT => Key::Go(1),
        VK_SPACE | VK_K => Key::Toggle,
        VK_LEFT => Key::By(if shift { -1.0 } else { -5.0 }),
        VK_RIGHT => Key::By(if shift { 1.0 } else { 5.0 }),
        VK_J => Key::By(-10.0),
        VK_L => Key::By(10.0),
        VK_OEM_COMMA => Key::Step(false),
        VK_OEM_PERIOD => Key::Step(true),
        VK_UP => Key::Louder(0.05),
        VK_DOWN => Key::Louder(-0.05),
        VK_M => Key::Mute,
        VK_F | VK_F11 => Key::Full,
        VK_ESCAPE => Key::Escape,
        VK_OEM_4 => Key::Faster(false),
        VK_OEM_6 => Key::Faster(true),
        VK_HOME => Key::First,
        VK_END => Key::Last,
        VK_C => Key::Words,
        VK_DELETE => Key::Delete,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_do_what_other_players_do() {
        let plain = |k| key(k, false, false);
        assert_eq!(plain(VK_SPACE), Some(Key::Toggle));
        assert_eq!(plain(VK_K), Some(Key::Toggle));
        assert_eq!((plain(VK_LEFT), plain(VK_RIGHT)), (Some(Key::By(-5.0)), Some(Key::By(5.0))));
        assert_eq!((key(VK_LEFT, false, true), key(VK_RIGHT, false, true)), (Some(Key::By(-1.0)), Some(Key::By(1.0))));
        assert_eq!((key(VK_LEFT, true, false), key(VK_RIGHT, true, false)), (Some(Key::Go(-1)), Some(Key::Go(1))));
        assert_eq!((plain(VK_PRIOR), plain(VK_NEXT)), (Some(Key::Go(-1)), Some(Key::Go(1))));
        assert_eq!((plain(VK_J), plain(VK_L)), (Some(Key::By(-10.0)), Some(Key::By(10.0))));
        assert_eq!((plain(VK_OEM_COMMA), plain(VK_OEM_PERIOD)), (Some(Key::Step(false)), Some(Key::Step(true))));
        assert_eq!((plain(VK_OEM_4), plain(VK_OEM_6)), (Some(Key::Faster(false)), Some(Key::Faster(true))));
        assert_eq!((plain(VK_F), plain(VK_F11), plain(VK_ESCAPE)), (Some(Key::Full), Some(Key::Full), Some(Key::Escape)));
        assert_eq!((plain(VK_HOME), plain(VK_END), plain(VK_M)), (Some(Key::First), Some(Key::Last), Some(Key::Mute)));
        assert_eq!(key(VK_K, true, false), None, "a shortcut of something else");
        assert_eq!(plain(VK_Q), None);
    }
}
