//! The calls of `Shell_NotifyIcon` as they reach the taskbar's window, and the icons they add up to.
//! Nothing here asks Windows anything.

pub const SIGNATURE: u32 = 0x3475_3423;

pub const NIM_ADD: u32 = 0;
pub const NIM_MODIFY: u32 = 1;
pub const NIM_DELETE: u32 = 2;
const NIM_SETFOCUS: u32 = 3;
const NIM_SETVERSION: u32 = 4;

const NIF_MESSAGE: u32 = 0x01;
const NIF_ICON: u32 = 0x02;
pub const NIF_TIP: u32 = 0x04;
const NIF_STATE: u32 = 0x08;
const NIF_GUID: u32 = 0x20;
const NIF_SHOWTIP: u32 = 0x80;

const NIS_HIDDEN: u32 = 0x01;
const NIS_SHAREDICON: u32 = 0x02;

/// The signature and the number of the call stand before the structure.
const HEAD: usize = 8;
const TIP_UNITS: usize = 128;
/// The whole structure when its handles take 8 bytes.
const WIDE_SIZE: usize = 976;

/// Where the fields of `NOTIFYICONDATAW` lie.
struct Layout {
    handle: usize,
    window: usize,
    id: usize,
    flags: usize,
    callback: usize,
    icon: usize,
    tip: usize,
    state: usize,
    mask: usize,
    version: usize,
    guid: usize,
}

const NARROW: Layout = Layout { handle: 4, window: 4, id: 8, flags: 12, callback: 16, icon: 20, tip: 24, state: 280, mask: 284, version: 800, guid: 936 };
const WIDE: Layout = Layout { handle: 8, window: 8, id: 16, flags: 20, callback: 24, icon: 32, tip: 40, state: 296, mask: 300, version: 816, guid: 952 };

/// One call of a program.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Notify {
    pub msg: u32,
    pub hwnd: isize,
    pub uid: u32,
    pub guid: Option<[u8; 16]>,
    /// Which of the fields below count.
    pub flags: u32,
    pub callback: u32,
    pub hicon: isize,
    pub tip: String,
    pub state: u32,
    pub mask: u32,
    pub version: u32,
}

fn bytes<const N: usize>(data: &[u8], at: usize) -> Option<[u8; N]> {
    data.get(at..at + N)?.try_into().ok()
}

fn number(data: &[u8], at: usize) -> Option<u32> {
    bytes(data, at).map(u32::from_le_bytes)
}

fn handle(data: &[u8], at: usize, size: usize) -> Option<isize> {
    match size {
        8 => bytes(data, at).map(|b| i64::from_le_bytes(b) as isize),
        // Handles of 4 bytes are widened with their sign.
        _ => bytes(data, at).map(|b| i32::from_le_bytes(b) as isize),
    }
}

fn text(data: &[u8], at: usize, units: usize) -> String {
    let field = data.get(at..).unwrap_or_default();
    let units = field.chunks_exact(2).take(units).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&u| u != 0);
    char::decode_utf16(units).map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER)).collect()
}

/// Reads the block a program's shell32 sent. Any program can send anything: what is no such call gives None.
pub fn parse(data: &[u8]) -> Option<Notify> {
    if number(data, 0)? != SIGNATURE {
        return None;
    }
    let msg = number(data, 4)?;
    let body = &data[HEAD..];
    let wide = body.len() == WIDE_SIZE && number(body, 0) == Some(WIDE_SIZE as u32);
    let l = if wide { &WIDE } else { &NARROW };
    let flags = number(body, l.flags)?;
    let later = |at| number(body, at).unwrap_or(0);
    Some(Notify {
        msg,
        hwnd: handle(body, l.window, l.handle)?,
        uid: number(body, l.id)?,
        guid: bytes(body, l.guid).filter(|_| flags & NIF_GUID != 0),
        flags,
        callback: later(l.callback),
        hicon: handle(body, l.icon, l.handle).unwrap_or(0),
        tip: text(body, l.tip, TIP_UNITS),
        state: later(l.state),
        mask: later(l.mask),
        version: later(l.version),
    })
}

/// An icon beside the clock.
#[derive(Clone, Debug, PartialEq)]
pub struct Icon {
    /// The window that hears of clicks, with this message.
    pub hwnd: isize,
    pub uid: u32,
    pub guid: Option<[u8; 16]>,
    pub callback: u32,
    pub hicon: isize,
    pub tip: String,
    pub hidden: bool,
    pub shared: bool,
    pub show_tip: bool,
    /// Which way its program wants to be told.
    pub version: u32,
    pub promoted: bool,
}

impl Icon {
    fn is(&self, n: &Notify) -> bool {
        match (self.guid, n.guid) {
            (None, None) => (self.hwnd, self.uid) == (n.hwnd, n.uid),
            (mine, asked) => mine == asked,
        }
    }

    fn take(&mut self, n: &Notify) {
        let given = |flag| n.flags & flag != 0;
        if n.guid.is_some() {
            // The program was started again: same GUID, another window.
            (self.hwnd, self.uid) = (n.hwnd, n.uid);
        }
        if given(NIF_MESSAGE) {
            self.callback = n.callback;
        }
        if given(NIF_ICON) {
            self.hicon = n.hicon;
        }
        if given(NIF_TIP) {
            self.tip.clone_from(&n.tip);
        }
        if given(NIF_STATE) {
            for (bit, on) in [(NIS_HIDDEN, &mut self.hidden), (NIS_SHAREDICON, &mut self.shared)] {
                if n.mask & bit != 0 {
                    *on = n.state & bit != 0;
                }
            }
        }
        self.show_tip = given(NIF_SHOWTIP);
    }

    /// What its window is posted for this event at a point of the screen: wParam and lParam of each message.
    pub(crate) fn messages(&self, event: Event, x: i32, y: i32) -> Vec<(usize, isize)> {
        let (first, second) = match event {
            Event::LeftDown => (WM_LBUTTONDOWN, None),
            Event::LeftUp => (WM_LBUTTONUP, Some(NIN_SELECT)),
            Event::RightDown => (WM_RBUTTONDOWN, None),
            Event::RightUp => (WM_RBUTTONUP, Some(WM_CONTEXTMENU)),
        };
        let told = |msg: u32| {
            if self.version < 4 {
                return (self.uid as usize, msg as isize);
            }
            let low = |v: u32| v & 0xFFFF;
            let at = low(y as u32) << 16 | low(x as u32);
            (at as usize, (low(self.uid) << 16 | msg) as i32 as isize)
        };
        std::iter::once(first).chain(second.filter(|_| self.version >= 3)).map(told).collect()
    }
}

const WM_CONTEXTMENU: u32 = 0x007B;
const WM_LBUTTONDOWN: u32 = 0x0201;
const WM_LBUTTONUP: u32 = 0x0202;
const WM_RBUTTONDOWN: u32 = 0x0204;
const WM_RBUTTONUP: u32 = 0x0205;
const NIN_SELECT: u32 = 0x0400;

/// What the user did with an icon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    LeftDown,
    LeftUp,
    RightDown,
    RightUp,
}

/// What a call did. The numbers are places in `Tray::icons`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    Added(usize),
    Modified(usize),
    Removed,
    /// Fine, but nothing looks different.
    Accepted,
    Failed,
}

/// The icons in the order they came.
#[derive(Clone, Debug, Default)]
pub struct Tray {
    pub icons: Vec<Icon>,
}

impl Tray {
    /// The icon a call is about.
    pub fn find(&self, n: &Notify) -> Option<usize> {
        self.icons.iter().position(|i| i.is(n))
    }

    pub fn apply(&mut self, n: &Notify, promoted: bool) -> Change {
        match (n.msg, self.find(n)) {
            (NIM_ADD, None) => {
                let mut icon = Icon {
                    hwnd: n.hwnd,
                    uid: n.uid,
                    guid: n.guid,
                    callback: 0,
                    hicon: 0,
                    tip: String::new(),
                    hidden: false,
                    shared: false,
                    show_tip: false,
                    version: 0,
                    promoted,
                };
                icon.take(n);
                self.icons.push(icon);
                Change::Added(self.icons.len() - 1)
            }
            (NIM_MODIFY, Some(i)) => {
                self.icons[i].take(n);
                Change::Modified(i)
            }
            (NIM_DELETE, Some(i)) => {
                self.icons.remove(i);
                Change::Removed
            }
            (NIM_SETVERSION, Some(i)) => {
                self.icons[i].version = n.version;
                Change::Accepted
            }
            (NIM_SETFOCUS, Some(_)) => Change::Accepted,
            _ => Change::Failed,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Block(Vec<u8>);

    impl Block {
        fn new(body: usize, msg: u32) -> Self {
            Self(vec![0; HEAD + body]).put(0, &SIGNATURE.to_le_bytes()).put(4, &msg.to_le_bytes())
        }

        fn put(mut self, at: usize, what: &[u8]) -> Self {
            self.0[at..at + what.len()].copy_from_slice(what);
            self
        }

        fn field(self, at: usize, v: u32) -> Self {
            self.put(HEAD + at, &v.to_le_bytes())
        }

        fn words(self, at: usize, s: &str) -> Self {
            let units: Vec<u8> = s.encode_utf16().flat_map(u16::to_le_bytes).collect();
            self.put(HEAD + at, &units)
        }
    }

    fn new_windows() -> Vec<u8> {
        let b = Block::new(1476, NIM_ADD).field(0, 956).field(4, 0x201F8).field(8, 7).field(12, 0x07);
        b.field(16, 0x8123).field(20, 0xFFF0_0010).words(24, "Größe 😀").field(800, 4).0
    }

    #[test]
    fn a_call_with_short_handles_is_read() {
        let n = parse(&new_windows()).unwrap();
        assert_eq!((n.msg, n.hwnd, n.uid, n.flags, n.callback), (NIM_ADD, 0x201F8, 7, 7, 0x8123));
        assert_eq!((n.hicon, n.tip.as_str(), n.version, n.guid), (0xFFF0_0010u32 as i32 as isize, "Größe 😀", 4, None));
        assert!(n.hicon < 0);
    }

    #[test]
    fn what_is_no_call_gives_nothing() {
        let good = new_windows();
        assert!(parse(&good[..4]).is_none() && parse(&[]).is_none() && parse(b"nothing").is_none());
        let mut other = good.clone();
        other[0] ^= 1;
        assert!(parse(&other).is_none());
        for n in 0..good.len() {
            // Window, id and flags end at 16 of the structure.
            assert_eq!(parse(&good[..n]).is_some(), n >= HEAD + 16, "{n}");
        }
    }

    #[test]
    fn a_text_ends_with_its_field_and_may_be_broken() {
        let full = Block::new(956, NIM_ADD).words(24, &"x".repeat(128)).field(280, 0x0041_0041).0;
        assert_eq!(parse(&full).unwrap().tip, "x".repeat(128));
        let broken = Block::new(956, NIM_ADD).put(HEAD + 24, &[0x00, 0xD8, 0x41, 0x00]).0;
        assert_eq!(parse(&broken).unwrap().tip, "\u{FFFD}A");
    }

    #[test]
    fn long_handles_only_with_the_right_size() {
        let guid: [u8; 16] = std::array::from_fn(|i| i as u8 + 1);
        let block = |size| {
            let b = Block::new(976, NIM_MODIFY).field(0, size).put(HEAD + 8, &0x1_0000_0002u64.to_le_bytes());
            b.field(16, 9).field(20, NIF_TIP | NIF_GUID).words(40, "tip").put(HEAD + 952, &guid).0
        };
        let n = parse(&block(976)).unwrap();
        assert_eq!((n.hwnd, n.uid, n.tip.as_str(), n.guid), (0x1_0000_0002, 9, "tip", Some(guid)));
        let n = parse(&block(956)).unwrap();
        assert_eq!((n.hwnd, n.uid, n.flags), (0, 2, 1));
    }

    fn call(msg: u32) -> Notify {
        Notify { msg, hwnd: 100, uid: 5, ..Default::default() }
    }

    #[test]
    fn an_icon_lives_from_add_to_delete() {
        let mut t = Tray::default();
        assert_eq!(t.apply(&call(NIM_MODIFY), false), Change::Failed);
        assert_eq!(t.apply(&call(NIM_ADD), true), Change::Added(0));
        assert_eq!(t.apply(&Notify { flags: NIF_TIP, tip: "no".into(), ..call(NIM_ADD) }, false), Change::Failed);
        assert_eq!((t.icons.len(), t.icons[0].tip.as_str(), t.icons[0].promoted), (1, "", true));

        for (state, mask, hidden) in [(1, 1, true), (0, 1, false), (1, 0, false)] {
            assert_eq!(t.apply(&Notify { flags: NIF_STATE, state, mask, ..call(NIM_MODIFY) }, false), Change::Modified(0));
            assert_eq!(t.icons[0].hidden, hidden);
        }
        assert_eq!(t.apply(&Notify { version: 4, ..call(NIM_SETVERSION) }, false), Change::Accepted);
        assert_eq!(t.icons[0].version, 4);
        assert_eq!(t.apply(&call(NIM_SETFOCUS), false), Change::Accepted);
        assert_eq!(t.apply(&call(77), false), Change::Failed);
        assert_eq!(t.apply(&call(NIM_DELETE), false), Change::Removed);
        assert_eq!(t.apply(&call(NIM_DELETE), false), Change::Failed);
    }

    #[test]
    fn only_what_is_flagged_is_taken() {
        let mut t = Tray::default();
        let all = Notify { flags: NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP, callback: 1, hicon: 2, tip: "a".into(), ..call(NIM_ADD) };
        t.apply(&all, false);
        t.apply(&Notify { flags: NIF_ICON, callback: 8, hicon: 9, tip: "b".into(), ..call(NIM_MODIFY) }, false);
        let i = &t.icons[0];
        assert_eq!((i.callback, i.hicon, i.tip.as_str(), i.show_tip), (1, 9, "a", false));
    }

    #[test]
    fn a_guid_stays_the_same_icon_with_another_window() {
        let mut t = Tray::default();
        let mine = |msg, hwnd| Notify { hwnd, guid: Some([3; 16]), ..call(msg) };
        t.apply(&mine(NIM_ADD, 100), false);
        assert_eq!(t.apply(&mine(NIM_MODIFY, 200), false), Change::Modified(0));
        assert_eq!(t.icons[0].hwnd, 200);
        assert_eq!(t.apply(&Notify { hwnd: 200, ..call(NIM_MODIFY) }, false), Change::Failed);
        // Nor does a call with a GUID find an icon without.
        t.apply(&call(NIM_ADD), false);
        assert_eq!(t.apply(&Notify { guid: Some([4; 16]), ..call(NIM_DELETE) }, false), Change::Failed);
    }

    #[test]
    fn each_version_is_told_in_its_way() {
        let icon = |version| {
            let mut t = Tray::default();
            t.apply(&call(NIM_ADD), false);
            t.icons[0].version = version;
            t.icons.remove(0)
        };
        assert_eq!(icon(0).messages(Event::LeftUp, 1, 2), [(5, 0x0202)]);
        assert_eq!(icon(3).messages(Event::RightUp, 1, 2), [(5, 0x0205), (5, 0x007B)]);
        assert_eq!(icon(4).messages(Event::RightDown, 0, 0).len(), 1);
        let at = 1100 + 770 * 65536;
        assert_eq!(icon(4).messages(Event::LeftUp, 1100, 770), [(at, 0x0202 + 5 * 65536), (at, 0x0400 + 5 * 65536)]);
        assert_eq!(icon(4).messages(Event::LeftDown, -5, 0)[0].0 & 0xFFFF, 0xFFFB);
    }
}
