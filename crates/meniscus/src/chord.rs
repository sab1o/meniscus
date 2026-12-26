//! A key with those held beside it, as the user picks one: one number, its name, and whether it can be had.

use windows::Win32::UI::Input::KeyboardAndMouse::*;

/// Above the number of the key: what is held.
pub const CTRL: u32 = 1 << 16;
pub const ALT: u32 = 1 << 17;
pub const SHIFT: u32 = 1 << 18;
pub const WIN: u32 = 1 << 19;

pub fn of(key: VIRTUAL_KEY, ctrl: bool, alt: bool, shift: bool, win: bool) -> u32 {
    let held = |on: bool, bit: u32| if on { bit } else { 0 };
    u32::from(key.0) | held(ctrl, CTRL) | held(alt, ALT) | held(shift, SHIFT) | held(win, WIN)
}

fn key(chord: u32) -> VIRTUAL_KEY {
    VIRTUAL_KEY(chord as u16)
}

/// Ctrl, Alt, Shift or the Windows key by itself: more is to come.
pub fn only_held(k: VIRTUAL_KEY) -> bool {
    matches!(k, VK_CONTROL | VK_LCONTROL | VK_RCONTROL | VK_MENU | VK_LMENU | VK_RMENU | VK_SHIFT | VK_LSHIFT | VK_RSHIFT | VK_LWIN | VK_RWIN)
}

/// What can be held, in the order it is written.
pub const HELD: [(u32, &str); 4] = [(WIN, "Win"), (CTRL, "Ctrl"), (ALT, "Alt"), (SHIFT, "Shift")];

/// The key alone, without what is held. None: there is none yet.
pub fn last(chord: u32) -> Option<String> {
    (chord & 0xffff != 0).then(|| name(chord & 0xffff))
}

/// As it is written on a button: `Ctrl+Alt+F10`.
pub fn name(chord: u32) -> String {
    let mut s = String::new();
    for (bit, name) in HELD {
        if chord & bit != 0 {
            s = s + name + "+";
        }
    }
    let k = key(chord);
    s + &match k.0 {
        n @ (0x30..=0x39 | 0x41..=0x5A) => char::from(n as u8).to_string(),
        n @ 0x70..=0x87 => format!("F{}", n - 0x6F),
        n @ 0x60..=0x69 => format!("Num {}", n - 0x60),
        _ => match k {
            VK_PAUSE => "Pause".into(),
            VK_SNAPSHOT => "Print".into(),
            _ => told(k),
        },
    }
}

/// What Windows calls the key on this keyboard.
fn told(k: VIRTUAL_KEY) -> String {
    let far = matches!(k, VK_INSERT | VK_DELETE | VK_HOME | VK_END | VK_PRIOR | VK_NEXT | VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN | VK_DIVIDE | VK_NUMLOCK);
    let mut s = [0u16; 32];
    // SAFETY: plain queries, the second into a buffer of our own.
    let n = unsafe { GetKeyNameTextW(((MapVirtualKeyW(k.0.into(), MAPVK_VK_TO_VSC) << 16) | u32::from(far) << 24) as i32, &mut s) };
    if n > 0 { String::from_utf16_lossy(&s[..n as usize]) } else { format!("Key {}", k.0) }
}

/// Why it cannot be had, in a few words. None: it can.
pub fn refuses(chord: u32) -> Option<&'static str> {
    const TAKEN: &str = "Windows or Meniscus already uses that. Try another.";
    let k = key(chord);
    let held = chord & (CTRL | ALT | SHIFT | WIN);
    if k.0 == 0 || k.0 >= 0xFF || chord >> 20 != 0 || only_held(k) {
        return Some("That key cannot be used.");
    }
    if held & (CTRL | ALT | WIN) == 0 {
        // By itself only what types nothing and moves nothing.
        return match k.0 {
            0x70..=0x87 | 0x13 | 0x91 | 0x2D | 0xA6..=0xAC | 0xB0..=0xB7 => None,
            0x2C | 0xAD..=0xAF => Some(TAKEN),
            _ => Some("You type with that key. Add Ctrl, Alt or Win to it."),
        };
    }
    let is = |all: &[VIRTUAL_KEY]| all.contains(&k);
    let ours = match held {
        WIN => is(&[VK_TAB, VK_S, VK_Q, VK_A, VK_N, VK_X, VK_R, VK_E, VK_D, VK_I, VK_V, VK_T, VK_B, VK_L, VK_OEM_PERIOD, VK_OEM_1, VK_LEFT, VK_RIGHT, VK_UP, VK_DOWN]) || (0x30..=0x39).contains(&k.0),
        CTRL => is(&[VK_C, VK_V, VK_X, VK_Z, VK_A, VK_ESCAPE]),
        ALT => is(&[VK_TAB, VK_F4, VK_ESCAPE]),
        _ if held == WIN | SHIFT => is(&[VK_S]) || (0x30..=0x39).contains(&k.0),
        _ if held == WIN | CTRL => is(&[VK_LEFT, VK_RIGHT, VK_D, VK_F4]),
        _ if held == CTRL | SHIFT => is(&[VK_ESCAPE]),
        _ if held == ALT | SHIFT => is(&[VK_TAB]),
        _ if held == CTRL | ALT => is(&[VK_DELETE, VK_TAB]),
        _ => false,
    };
    ours.then_some(TAKEN)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn any_keys_that_take_nothing_away() {
        for (chord, called) in [
            (of(VK_F10, false, false, false, false), "F10"),
            (of(VK_F10, true, false, false, false), "Ctrl+F10"),
            (of(VK_F10, true, true, false, false), "Ctrl+Alt+F10"),
            (of(VK_G, false, true, false, true), "Win+Alt+G"),
            (of(VK_NUMPAD5, true, false, true, false), "Ctrl+Shift+Num 5"),
            (of(VK_F24, false, false, true, false), "Shift+F24"),
        ] {
            assert_eq!((refuses(chord), name(chord).as_str()), (None, called));
        }
        // What one types with, what is used already, and what is no key at all.
        for chord in [of(VK_G, false, false, false, false), of(VK_G, false, false, true, false), of(VK_V, false, false, false, true), of(VK_TAB, false, true, false, false), of(VK_C, true, false, false, false), of(VK_LCONTROL, true, false, false, false), 0, u32::MAX] {
            assert!(refuses(chord).is_some(), "{}", name(chord));
        }
    }
}
