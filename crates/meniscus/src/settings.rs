//! The settings: a plain page with a sidebar, as UIKit's gallery has it. Glass is kept for what
//! floats over the page. Every row changes something at once, in every window of ours.

mod dock;
mod find;

use crate::config::{self, Config};
use crate::field::{Field, held};
use crate::mic::Mic;
use crate::tidy;
use crate::update::{self, Found};
use find::Spot;
use render::glass::recipe::{Glass, Variant};
use render::glass::spring::{Feel, Kind};
use render::style::{self, Document, Theme};
use render::{Device, Surface};
use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;
use std::time::{Duration, Instant};
use ui::controls::{bar, button, button_if, segmented, switch};
use ui::ink::{Ink, faded};
use ui::list::{List, choice};
use ui::popup::Popup;
use ui::{Icon, Rect, Side, Ui, Weight, apart, edge, id, point, side};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::*;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::{SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows_core::{HSTRING, Result, w};

/// The colours glass can be tinted with: the dark and the light one it is made for, and those of what stands out.
const TINTS: [[u8; 3]; 8] = [[14, 18, 28], [248, 250, 255], [0, 122, 255], [142, 82, 222], [255, 55, 95], [255, 141, 40], [52, 199, 89], [0, 195, 208]];

const SIDE: f32 = 264.0;
const ITEM: f32 = 40.0;
/// A section of the page, under the tab that is open.
const SUB: f32 = 32.0;
const ROW: f32 = 52.0;
const NAV: f32 = 44.0;
/// The blinking of the caret.
const CARET: usize = 1;
/// "Sure?" goes back to "Reset".
const UNSURE: usize = 2;
/// Nothing moved for a while.
const QUIET: usize = 3;
/// To the window: what was asked about updates is answered.
const ANSWER: u32 = WM_APP + 10;
/// To itself: a microphone came or went.
const HEARS: u32 = WM_APP + 11;
/// To itself: what Windows does unasked was changed, or not.
const TIDIED: u32 = WM_APP + 12;
/// How long a button stays "Sure?".
const SURE: Duration = Duration::from_secs(3);
/// The microphone that is taken where none was chosen.
const USUAL: &str = "Same as Windows";
/// In the menu of the settings, languages are counted from here, microphones from 0.
const TONGUES: usize = 1000;

/// What a row is found by beside its name: its choices, and all of it in the language in use.
fn in_both(name: &str, choices: &str) -> String {
    if ui::say::now() == 0 { choices.into() } else { format!("{choices} {}", ui::say::say(name)) }
}
const MIN: (f32, f32) = (760.0, 520.0);
const WM_MOUSELEAVE: u32 = 0x02A3;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tab {
    General,
    Look,
    Dock,
    Controls,
    Launcher,
    Windows,
    Desktop,
    Toasts,
    Clipboard,
    Snip,
    Replay,
    Files,
    Notepad,
    Tasks,
    Tidy,
    About,
}

/// Title of its group, icon, name.
const TABS: [(&str, Icon, &str, Tab); 16] = [
    ("", Icon::Gear, "General", Tab::General),
    ("", Icon::Sun, "Appearance", Tab::Look),
    ("Desktop", Icon::Dock, "Dock", Tab::Dock),
    ("", Icon::Recent, "Control Center", Tab::Controls),
    ("", Icon::Windows, "Start menu", Tab::Launcher),
    ("", Icon::Windowed, "Multitasking", Tab::Windows),
    ("", Icon::Grid, "Desktop icons", Tab::Desktop),
    ("", Icon::Bell, "Notifications", Tab::Toasts),
    ("Tools", Icon::Clipboard, "Clipboard", Tab::Clipboard),
    ("", Icon::Marquee, "Screenshots", Tab::Snip),
    ("", Icon::Video, "Instant Replay", Tab::Replay),
    ("Apps", Icon::Folder, "Files", Tab::Files),
    ("", Icon::Pen, "Notepad", Tab::Notepad),
    ("", Icon::List, "Task Manager", Tab::Tasks),
    ("More", Icon::Eraser, "Clean up Windows", Tab::Tidy),
    ("", Icon::Heart, "About", Tab::About),
];

pub(crate) const ADVANCED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced";

pub(crate) fn number(path: &str, name: &str) -> Option<u32> {
    let (mut v, mut len) = (0u32, 4u32);
    let out = Some((&raw mut v).cast());
    // SAFETY: reads one DWORD into a local.
    let r = unsafe { RegGetValueW(HKEY_CURRENT_USER, &HSTRING::from(path), &HSTRING::from(name), RRF_RT_REG_DWORD, None, out, Some(&mut len)) };
    r.is_ok().then_some(v)
}

/// Where Windows keeps it too, so its own Explorer follows.
const CLIPBOARD: &str = r"Software\Microsoft\Clipboard";

fn put(path: &str, name: &str, v: u32) {
    // SAFETY: writes one DWORD from a local, then tells the open folders without pointers.
    unsafe {
        let _ = RegSetKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(path), &HSTRING::from(name), REG_DWORD.0, Some((&raw const v).cast()), 4);
        SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None);
        let _ = SendMessageTimeoutW(HWND_BROADCAST, WM_SETTINGCHANGE, WPARAM(0), LPARAM(0), SMTO_ABORTIFHUNG, 200, None);
    }
}

pub struct Settings {
    pub ui: Ui,
    pub tab: Tab,
    config: Config,
    look: style::Look,
    /// The glass was changed and is not in the file yet.
    unsaved: bool,
    scroll: f32,
    /// What the page would need, and what it has.
    tall: f32,
    maximized: bool,
    pc: Pc,
    /// The list a row opened: the microphones. 0 is Windows' own choice.
    menu: Popup<usize>,
    /// What is sought in a long one.
    sought: Rc<RefCell<Field>>,
    search: Field,
    /// The user is typing there.
    asks: bool,
    /// All there is to find, and what was found for these words.
    spots: Vec<Spot>,
    found: (String, Vec<Spot>),
    /// The row to go to, which then glows for a moment.
    goal: Option<(String, String)>,
    /// The page whose reset was asked for, and when.
    sure: Option<(Tab, Instant)>,
    /// The sections of each page as they were last drawn, and how far the page is scrolled where each begins.
    parts: [Vec<(String, f32, f32)>; TABS.len()],
    /// The section that was clicked: the one to be in until the wheel is turned, even where the page ends before it
    /// can stand at the top.
    chosen: Option<usize>,
    /// The page is on its way there, slower than the wheel moves it.
    leaps: bool,
    side_scroll: f32,
    /// The sections of the page stand under its tab: only once they are asked for.
    pub unfolded: bool,
    /// The tab and the section the sidebar last came to show.
    shown: Option<(Tab, usize)>,
}

/// What Windows does unasked, and what is to change about it once that is applied.
#[derive(Default)]
struct Tidy {
    /// Whether it does each thing, None for what this PC does not have. Empty until the page is shown.
    is: Vec<Option<bool>>,
    wants: [Option<bool>; tidy::ALL.len()],
    /// To be done by the window, being done, and whether the last time did not work.
    go: Option<Vec<(usize, bool)>>,
    busy: bool,
    failed: bool,
}

impl Tidy {
    fn read(&mut self) {
        self.is = tidy::ALL.iter().map(|t| t.here().then(|| t.on())).collect();
    }

    fn changes(&self) -> Vec<(usize, bool)> {
        self.wants.iter().enumerate().filter_map(|(i, w)| w.filter(|w| self.is.get(i).copied().flatten().is_some_and(|is| is != *w)).map(|w| (i, w))).collect()
    }
}

/// How this PC is set, besides our own settings.
struct Pc {
    starts: bool,
    /// Whether Windows animates the windows of every app.
    apps_move: bool,
    /// The dock in small, over the page that sets it.
    small: dock::Small,
    /// It runs on a battery at times.
    battery: bool,
    demo: bool,
    /// The screen Instant Replay films, looked up once its page is shown.
    films: Option<crate::replay::Screen>,
    tidy: Tidy,
    /// Kinds of files Windows still opens with another program, for each of our switches.
    guarded: [Vec<&'static str>; 2],
    /// Why Files could not be made the window to open and save, if it was just tried.
    refused: &'static str,
    /// Whether "Reset" on General is waiting for its second click, and whether it was clicked.
    sure_all: bool,
    clicked_all: bool,
    /// The next keys are the ones that save a replay, and why the last ones could not be.
    catching: bool,
    no_keys: &'static str,
    /// What of a shortcut is held down now, or the last one, where it cannot be had.
    pressed: u32,
    /// It was taken just now, or refused.
    settled: Option<bool>,
    /// The microphones there are, once they were looked for, and whether Windows keeps them from us.
    mics: Option<Vec<Mic>>,
    mic_blocked: bool,
    /// The list of them is asked for, from here.
    mics_from: Option<Rect>,
    /// The row of the language, once it was clicked.
    tongues_from: Option<Rect>,
    /// Whether this Meniscus updates at all, what is known of a newer one, and what was just asked for:
    /// true to have it installed.
    updates: bool,
    found: Found,
    asks: Option<bool>,
    /// Until that is answered its button rests.
    waits: bool,
}

impl Pc {
    /// Looks for the microphones again.
    fn listen(&mut self) {
        if self.demo {
            self.mics.get_or_insert_default();
            return;
        }
        (self.mics, self.mic_blocked) = (Some(crate::mic::all()), crate::mic::blocked());
    }
}

/// What the window has to do.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Do {
    Min,
    Max,
    Close,
}

/// What a run over a page is for.
enum How<'a> {
    Draw,
    /// Only to know what is there.
    Note(Vec<Spot>),
    /// Of all pages what was found.
    Found(&'a [Spot]),
}

/// How far under a tab its so many-th section stands. Those that come or go with a switch take less room.
fn under_tab(parts: &[(String, f32, f32)], n: usize) -> f32 {
    parts.iter().take(n).map(|p| SUB * p.2).sum()
}

/// Rows, notes and cards that a switch brings or takes.
struct Fold {
    id: ui::Id,
    /// How many notes came before it.
    notes: usize,
    /// How much of it is there.
    dim: f32,
    /// Where it begins, once it is more than rows of the card that was open: from there on it unrolls as one.
    from: Option<f32>,
    /// What was covered before.
    covered: Option<Rect>,
}

/// The rows of one card after the other.
struct Form<'a> {
    ui: &'a Ui,
    x: f32,
    w: f32,
    y: f32,
    first: bool,
    how: How<'a>,
    tab: Tab,
    card: String,
    /// The row that is looked for, and where it is.
    goal: Option<&'a (String, String)>,
    met: Option<f32>,
    /// A row whose page is asked for.
    go: Option<(Tab, String, String)>,
    /// The top and the height of the card being filled, while it grows or draws in.
    end: Option<(f32, f32)>,
    /// What comes or goes with a switch, the outer ones first, and the row to be dimmed.
    folds: Vec<Fold>,
    veil: Option<(Rect, f32)>,
    /// How wide what is chosen beside the next name is.
    beside: f32,
    /// How many notes the card has so far.
    notes: usize,
    /// The titles of its cards, where they stand, and how much of them is there.
    parts: Vec<(String, f32, f32)>,
    /// The card that glows for a moment, by its place among them.
    glows: Option<usize>,
}

impl<'a> Form<'a> {
    fn new(ui: &'a Ui, (x, y, w): (f32, f32, f32), tab: Tab, how: How<'a>) -> Self {
        Self { ui, x, w, y, first: true, how, tab, card: String::new(), goal: None, met: None, go: None, end: None, folds: Vec::new(), veil: None, beside: 0.0, notes: 0, parts: Vec::new(), glows: None }
    }

    /// The whole page is drawn, with what is more than rows.
    fn whole(&self) -> bool {
        matches!(self.how, How::Draw)
    }

    fn id(&self, name: &str) -> ui::Id {
        id(("set", self.tab as u8, name))
    }

    /// What a switch brings or takes: whether it is drawn. Rows of the card that is open fade while it makes room or
    /// closes up; all that follows unrolls, or rolls up, as one. [`Form::full`] ends it, where this was true.
    fn out(&mut self, name: &str, on: bool) -> bool {
        let dim = match self.how {
            How::Draw => self.ui.spring(id(("out", self.tab as u8, name)), 0, if on { 1.0 } else { 0.0 }, 0.3, 1.0).clamp(0.0, 1.0),
            How::Note(_) => 1.0,
            How::Found(_) => f32::from(u8::from(on)),
        };
        if dim <= 0.002 {
            return false;
        }
        let covered = self.ui.covered.get();
        if dim < 0.996 {
            // On its way nothing of it is clicked: something else may lie there already.
            self.ui.covered.set(Some(self.ui.board.bounds()));
        }
        self.folds.push(Fold { id: self.id(name), notes: std::mem::take(&mut self.notes), dim, from: None, covered });
        true
    }

    fn full(&mut self) {
        if self.folds.last().is_some_and(|f| f.from.is_some()) {
            self.close();
        }
        let Some(fold) = self.folds.pop() else { return };
        self.ui.covered.set(fold.covered);
        self.notes = fold.notes;
        let Some(from) = fold.from.filter(|_| fold.dim < 0.996) else { return };
        // The page over what is not there yet, and over all of it as far as it is still dim.
        let (tall, page) = (self.y - from, |top: f32, h: f32, a: f32| self.ui.paint.plate(Rect::new(self.x - 20.0, top, self.w + 40.0, h), 0.0, faded(self.ui.ink.page, a)));
        page(from, tall * fold.dim, 1.0 - fold.dim);
        page(from + tall * fold.dim, tall * (1.0 - fold.dim) + 4.0, 1.0);
        self.y = from + tall * fold.dim;
    }

    /// How much is there of what comes next.
    fn there(&self) -> f32 {
        self.folds.iter().map(|f| f.dim).product()
    }

    /// The same for a row: what unrolls is dimmed as one.
    fn dim(&self) -> f32 {
        self.folds.iter().filter(|f| f.from.is_none()).map(|f| f.dim).product()
    }

    fn unveil(&mut self) {
        if let Some((r, a)) = self.veil.take() {
            // The colour of the card as it shows on the page, so that the veil cannot be seen itself.
            let [red, green, blue, there] = self.ui.ink.card;
            let shows = ui::ink::mixed(self.ui.ink.page, [red, green, blue, 1.0], there);
            self.ui.paint.plate(r, 0.0, faded(shows, a));
        }
    }

    /// The card is full: what follows stands under it, however high it is at this moment.
    fn close(&mut self) {
        self.unveil();
        if let Some((top, h)) = self.end.take() {
            self.y = top + h;
        }
        for f in &mut self.folds {
            f.from.get_or_insert(self.y);
        }
    }

    fn card(&mut self, title: &str, rows: usize) {
        self.close();
        self.card = title.into();
        self.notes = 0;
        let (title, rows) = match self.how {
            How::Draw => (title.to_string(), rows),
            How::Note(_) => return,
            How::Found(all) => (format!("{}  \u{203a}  {title}", self.tab.name()), all.iter().filter(|s| s.tab == self.tab && s.card == title).count()),
        };
        if rows == 0 {
            return;
        }
        self.y += if self.first { 0.0 } else { 26.0 };
        self.first = false;
        let glow = if self.whole() && self.glows == Some(self.parts.len()) && !title.is_empty() { self.ui.spring(id("part"), 0, 0.0, 0.7, 1.0).clamp(0.0, 1.0) } else { 0.0 };
        if !title.is_empty() {
            self.parts.push((title.clone(), self.y, self.there()));
            let ink = ui::ink::mixed(self.ui.ink.second, self.ui.ink.accent, glow);
            self.ui.paint.text(Rect::new(self.x + 20.0, self.y, self.w - 40.0, 22.0), &title, 17.0, Weight::Bold, Side::Left, ink);
            self.y += 30.0;
        }
        // Its height goes to what its rows need.
        let high = ROW * rows as f32;
        let high = if matches!(self.how, How::Draw) { self.ui.spring(id(("card", self.tab as u8, &self.card)), 0, high, 0.3, 1.0) } else { high };
        ui::controls::tile(&self.ui, Rect::new(self.x, self.y, self.w, high), 26.0_f32.min(high / 2.0), self.ui.ink.card, 1.0);
        if glow > 0.01 {
            self.ui.paint.plate(Rect::new(self.x, self.y, self.w, high), 26.0_f32.min(high / 2.0), faded(self.ui.ink.accent, 0.3 * glow));
        }
        self.end = matches!(self.how, How::Draw).then_some((self.y, high));
        for i in (1..rows).filter(|i| ROW * (*i as f32) < high - 8.0) {
            self.ui.paint.hairline(self.x + 20.0, self.x + self.w - 20.0, self.y + ROW * i as f32, self.ui.ink.line);
        }
    }

    /// None where the row is not drawn. `choices`: what else it is found by.
    fn row(&mut self, name: &str, choices: &str) -> Option<Rect> {
        self.row_that_says(name, choices, name)
    }

    /// A row that says something else than what it is called.
    fn row_that_says(&mut self, name: &str, choices: &str, says: &str) -> Option<Rect> {
        self.unveil();
        // Not yet, or no longer, room for it.
        if self.end.is_some_and(|(top, h)| self.y + ROW * 0.7 > top + h) {
            self.y += ROW;
            return None;
        }
        let (tab, card) = (self.tab, &self.card);
        match &mut self.how {
            How::Draw => {}
            How::Note(all) => {
                all.push(Spot { tab, page: tab.name(), card: card.clone(), name: name.into(), choices: in_both(name, choices), note: String::new() });
                return None;
            }
            How::Found(all) => {
                if !all.iter().any(|s| s.tab == tab && s.card == *card && s.name == name) {
                    return None;
                }
            }
        }
        let r = Rect::new(self.x + 20.0, self.y, self.w - 40.0, ROW);
        if self.goal.is_some_and(|g| g.0 == *card && g.1 == name) {
            self.met = Some(r.y);
        }
        let glow = self.ui.spring(id("goal"), 0, 0.0, 0.9, 1.0);
        if self.goal.is_some_and(|g| g.0 == *card && g.1 == name) && glow > 0.01 {
            self.ui.paint.plate(Rect::new(self.x + 6.0, r.y + 4.0, self.w - 12.0, ROW - 8.0), 21.0, faded(self.ui.ink.accent, 0.4 * glow.min(1.0)));
        }
        let long = self.ui.paint.width(says, 17.0, Weight::Regular);
        let room = r.w - self.beside - self.after();
        let size = if self.beside > 0.0 && long > room { 17.0 * room / long } else { 17.0 };
        self.ui.paint.text(r, says, size, Weight::Regular, Side::Left, self.ui.ink.text);
        if !self.whole() {
            // Its name leads to its page.
            let a = Rect { w: self.ui.paint.width(says, size, Weight::Regular) + 34.0, ..r };
            let t = self.ui.touch(self.id(name).with(9usize), a);
            self.ui.paint.icon(point(a.right() - 14.0 + 3.0 * t.wash, a.center().y), Icon::Right, 12.0, if t.hover { self.ui.ink.accent } else { self.ui.ink.third }, 0.0);
            self.ui.hint(&t, "Show on its page", a);
            if t.clicked {
                self.go = Some((self.tab, self.card.clone(), name.into()));
            }
        }
        let dim = self.dim();
        self.veil = (dim < 0.996).then(|| (Rect::new(self.x + 6.0, r.y + 2.0, self.w - 12.0, ROW - 4.0), 1.0 - dim));
        self.y += ROW;
        Some(r)
    }

    fn note(&mut self, s: &str) {
        self.close();
        match &mut self.how {
            How::Draw => {}
            How::Note(all) => {
                let (tab, card) = (self.tab, &self.card);
                all.iter_mut().filter(|a| a.tab == tab && a.card == *card).for_each(|a| a.note += s);
                return;
            }
            How::Found(_) => return,
        }
        let r = Rect::new(self.x + 20.0, self.y + 9.0, self.w - 40.0, 60.0);
        let high = self.ui.paint.lines(r, s, 13.0, Weight::Regular, self.ui.ink.second);
        // Other words may need another line.
        self.y += 9.0 + self.ui.length(id(("note", self.tab as u8, &self.card, self.folds.last().map(|f| f.id), self.notes)), 0, high, 0.3, 1.0);
        self.notes += 1;
    }

    /// A row that does something. True when its button was clicked.
    fn button(&mut self, name: &str, does: &str) -> bool {
        let Some(r) = self.row(name, does) else { return false };
        let wide = self.ui.paint.width(does, 15.0, Weight::Bold) + 36.0;
        button(self.ui, self.id(name), Rect::new(r.right() - wide, r.center().y - 16.0, wide, 32.0), does, false)
    }

    /// A row with a shortcut, each key a cap of its own. While it is `picked` the caps come as the keys go down, and
    /// an open one waits for the last. `settled`: taken just now, or refused. True when it was clicked.
    fn keys(&mut self, name: &str, chord: u32, picked: bool, wrong: bool, settled: Option<bool>) -> bool {
        let Some(r) = self.row(name, "keys hotkey") else { return false };
        const GAP: f32 = 6.0;
        let (ui, key) = (self.ui, self.id(name));
        // Part 1: taken, a wash of colour that fades. 2: refused, it shakes.
        if let Some(taken) = settled {
            ui.put(key, if taken { 1 } else { 2 }, 1.0);
        }
        let (glow, shake) = (ui.spring(key, 1, 0.0, 0.7, 1.0).clamp(0.0, 1.0), ui.spring(key, 2, 0.0, 0.5, 1.0).clamp(0.0, 1.0));
        let open = ui.spring(key, 3, if picked { 1.0 } else { 0.0 }, 0.25, 1.0).clamp(0.0, 1.0);
        let red = ui.spring(key, 4, if wrong { 1.0 } else { 0.0 }, 0.2, 1.0).clamp(0.0, 1.0);
        let wide = |s: &str| (ui.paint.width(s, 15.0, Weight::Bold) + 28.0).max(44.0);
        let last = crate::chord::last(chord);
        let waits = last.is_none();
        let says = last.unwrap_or_else(|| if chord == 0 { "Press keys".into() } else { "\u{2026}".into() });
        // From the right: the key, then what is held with it. Each makes room as it comes.
        let mut right = r.right() + (shake * 18.0).sin() * 7.0 * shake;
        let w = ui.spring(key, 5, wide(&says), 0.25, 0.85);
        let mut caps = vec![(Rect::new(right - w, r.center().y - 16.0, w, 32.0), says, 1.0, waits)];
        right -= w;
        for (i, (bit, says)) in crate::chord::HELD.into_iter().enumerate().rev() {
            let there = ui.spring(key, 10 + i as u8, if chord & bit != 0 { 1.0 } else { 0.0 }, 0.22, 0.72);
            if there > 0.01 {
                let w = wide(says);
                // It widens with its room, and lies on no other.
                caps.push((Rect::new(right - (w + GAP) * there, r.center().y - 16.0, w * there, 32.0), says.into(), there, false));
                right -= (w + GAP) * there;
            }
        }
        let touch = ui.touch(key, Rect::new(right, r.center().y - 16.0, r.right() - right, 32.0));
        for (at, says, there, waits) in caps {
            // A cap pops up out of its middle, and gives under the pointer. Its word waits until it fits.
            let (seen, fits) = (there.clamp(0.0, 1.0), ((there - 0.6) / 0.4).clamp(0.0, 1.0));
            let at = Rect::around(at.center(), at.w, at.h * (0.6 + 0.4 * there)).grown(touch.flex() * 1.5);
            let round = at.h.min(at.w) / 2.0;
            let ink = ui::ink::mixed(ui.ink.accent, ui.ink.warn, red);
            if !waits {
                ui.paint.plate(at, round, faded(ui.ink.fill, seen));
                ui.paint.plate(at, round, faded(ink, seen * (0.3 * open).max(0.8 * glow)));
            }
            ui.paint.plate(at, round, faded(ui.ink.hover, touch.wash * seen));
            ui.paint.ring(at, round, 1.5, faded(ink, seen * open));
            // Another word comes in softly.
            let new = ui.spring_from(key.with(&says), 0, 0.0, 1.0, 0.2, 1.0).clamp(0.0, 1.0);
            ui.paint.text(at, &says, 15.0, Weight::Bold, Side::Middle, faded(if waits { ui.ink.second } else { ui.ink.text }, fits * new));
        }
        touch.clicked
    }

    /// A row that shows what is chosen of a list. Where it stands, once it was clicked.
    fn fold(&mut self, name: &str, says: &str) -> Option<Rect> {
        let r = self.row(name, "")?;
        let wide = (self.ui.paint.width(says, 15.0, Weight::Medium) + 50.0).clamp(120.0, r.w * 0.6);
        let at = Rect::new(r.right() - wide, r.center().y - 16.0, wide, 32.0);
        ui::controls::fold(self.ui, self.id(name), at, says).then_some(at)
    }

    /// A row that says what is wrong, and a button that helps. True when that was clicked.
    fn warns(&mut self, name: &str, does: &str) -> bool {
        if matches!(self.how, How::Note(_)) {
            return false;
        }
        let Some(r) = self.row("", does) else { return false };
        self.ui.paint.text(r, name, 17.0, Weight::Regular, Side::Left, self.ui.ink.warn);
        let wide = self.ui.paint.width(does, 15.0, Weight::Bold) + 36.0;
        !does.is_empty() && button(self.ui, self.id(name), Rect::new(r.right() - wide, r.center().y - 16.0, wide, 32.0), does, false)
    }

    /// The same with what came of it for a name, and a button that rests while it `can` do nothing. `wants`: it is
    /// the thing to do.
    fn button_that_says(&mut self, name: &str, says: &str, does: &str, wants: bool, can: bool) -> bool {
        let Some(r) = self.row_that_says(name, does, says) else { return false };
        let wide = self.ui.paint.width(does, 15.0, Weight::Bold) + 36.0;
        let r = Rect::new(r.right() - wide, r.center().y - 16.0, wide, 32.0);
        if wants || !can { button_if(self.ui, self.id(name), r, does, can) } else { button(self.ui, self.id(name), r, does, false) }
    }

    /// True when it was flipped.
    fn switch(&mut self, name: &str, on: &mut bool) -> bool {
        let Some(r) = self.row(name, "") else { return false };
        // Beside a name that leads somewhere only the switch itself counts.
        let area = if self.whole() { r.grown_x(20.0) } else { Rect::new(r.right() - 80.0, r.y, 100.0, r.h) };
        let flipped = switch(self.ui, self.id(name), point(r.right() - 31.5, r.center().y), *on, area);
        *on ^= flipped;
        flipped
    }

    /// The room between a name and what is chosen beside it.
    fn after(&self) -> f32 {
        if self.whole() { 22.0 } else { 40.0 }
    }

    fn choice(&mut self, name: &str, items: &[&str], at: &mut usize) -> bool {
        let (n, word) = (items.len() as f32, items.iter().map(|i| self.ui.paint.width(i, 15.0, Weight::Bold)).fold(0.0, f32::max));
        // Beside a long name its places are closer together. The name is smaller only where that is not enough.
        let free = self.w - 40.0 - self.ui.paint.width(name, 17.0, Weight::Regular) - self.after();
        let wide = free.min(n * (word + 30.0).max(92.0)).max(n * (word + 14.0)).min((self.w - 40.0) * 0.8);
        self.beside = wide;
        let row = self.row(name, &items.join(" "));
        self.beside = 0.0;
        let Some(r) = row else { return false };
        let picked = segmented(self.ui, self.id(name), Rect::new(r.right() - wide, r.center().y - 16.0, wide, 32.0), items, *at);
        *at = picked.unwrap_or(*at);
        picked.is_some()
    }

    /// One of several, each in a row of its own. True when it was picked. The search does not know them:
    /// who looks for "startup" wants what starts with the PC, not where a window opens.
    fn pick(&mut self, name: &str, on: bool) -> bool {
        if matches!(self.how, How::Note(_)) {
            return false;
        }
        let Some(r) = self.row(name, "") else { return false };
        let area = if self.whole() { r.grown_x(20.0) } else { Rect::new(r.right() - 80.0, r.y, 100.0, r.h) };
        let key = self.id(name);
        let t = self.ui.touch(key, area);
        let there = self.ui.spring(key, 5, if on { 1.0 } else { 0.0 }, 0.2, 1.0).clamp(0.0, 1.0);
        self.ui.paint.icon(point(r.right() - 12.0, r.center().y), Icon::Check, 16.0, faded(self.ui.ink.accent, there), 0.0);
        // The row lights up. A tick stands only where something is chosen.
        let lit = if self.whole() { Rect::new(self.x + 6.0, r.y + 4.0, self.w - 12.0, ROW - 8.0) } else { Rect::new(area.x, r.y + 4.0, r.right() + 14.0 - area.x, ROW - 8.0) };
        self.ui.paint.plate(lit, 21.0, faded(self.ui.ink.hover, t.wash));
        t.clicked
    }

    /// Any amount between two ends, `at` from 0 to 1, with what it comes to beside the slider. `usual`: what it is
    /// at first, which is marked.
    fn amount(&mut self, name: &str, says: &str, at: f32, usual: f32) -> Option<f32> {
        let r = self.row(name, "")?;
        let bar = Rect::new(r.right() - 190.0, r.center().y - 16.0, 190.0, 32.0);
        self.ui.paint.text(Rect::new(bar.x - 134.0, r.y, 120.0, r.h), says, 17.0, Weight::Regular, Side::Right, self.ui.ink.second);
        ui::controls::slider(self.ui, self.id(name), bar, at, Some(usual))
    }

    /// A whole number between two ends. `usual`: what it is at first, and `says` what it comes to.
    fn steps(&mut self, name: &str, at: &mut u8, (least, most): (u8, u8), usual: u8, says: impl Fn(u8) -> String) {
        let of = |v: u8| f32::from(v - least) / f32::from(most - least);
        if let Some(v) = self.amount(name, &says(*at), of(*at), of(usual)) {
            *at = least + (v * f32::from(most - least)).round() as u8;
        }
    }

    /// All there is to choose about the glass.
    fn glass(&mut self, glass: &mut Glass) {
        self.card("Glass", 7);
        let mut at = glass.variant as usize;
        if self.choice("Variant", &["Regular", &ui::say::with("Clear", "glass"), "Tinted"], &mut at) {
            *glass = glass.turned(Variant::ALL[at]);
        }
        let usual = Glass::of(glass.variant);
        let [frost, refraction, dispersion, bezel, amount] = Glass::ENDS;
        self.steps("Frost", &mut glass.frost, frost, usual.frost, |v| format!("{:.1}", f32::from(v) / 2.0));
        self.steps("Refraction", &mut glass.refraction, refraction, usual.refraction, |v| format!("{:.2}", f32::from(v) / 50.0));
        self.steps("Dispersion", &mut glass.dispersion, dispersion, usual.dispersion, |v| format!("{:.2}", f32::from(v) / 50.0));
        self.steps("Bezel", &mut glass.bezel, bezel, usual.bezel, |v| v.to_string());
        let mut tint = TINTS.iter().position(|t| *t == glass.tint).unwrap_or(TINTS.len());
        self.dots("Tint", &TINTS.map(|[r, g, b]| ui::ink::rgb(r, g, b)), &mut tint);
        glass.tint = TINTS.get(tint).copied().unwrap_or(glass.tint);
        self.steps("Tint amount", &mut glass.amount, amount, usual.amount, |v| format!("{:.2}", f32::from(v) / 100.0));
        self.note("Frost blurs what is behind the glass, refraction bends it at the edge, and dispersion splits its colors in a droplet you hold.");
    }

    /// How everything moves.
    fn feel(&mut self, feel: &mut Feel) {
        let mut at = feel.kind as usize;
        if self.choice("Feel", &["Snappy", "Smooth", "Bouncy"], &mut at) {
            *feel = Feel::of(Kind::ALL[at]);
        }
        self.steps("Elasticity", &mut feel.elasticity, (0, Feel::MOST), Feel::of(feel.kind).elasticity, |v| format!("{:.2}", f32::from(v) / 20.0));
    }

    /// What stands out is in this colour.
    fn colours(&mut self, name: &str, at: &mut usize) {
        let dark = self.ui.dark();
        self.dots(name, &ui::ink::ACCENTS.map(|(_, night, day)| if dark { night } else { day }), at);
    }

    /// One dot for each colour.
    fn dots(&mut self, name: &str, all: &[ui::ink::Rgba], at: &mut usize) {
        let Some(r) = self.row(name, "") else { return };
        let (ui, me) = (self.ui, self.id(name));
        for (i, &colour) in all.iter().enumerate() {
            let c = point(r.right() - 14.0 - 34.0 * (all.len() - 1 - i) as f32, r.center().y);
            let key = me.with(i);
            let t = ui.touch(key, Rect::around(c, 34.0, 40.0));
            let on = ui.spring(key, 5, if *at == i { 1.0 } else { 0.0 }, 0.26, 0.8);
            let around = ui.give(key, &t, Rect::around(c, 26.0, 26.0));
            let dot = around.grown(-1.0 - 4.0 * on);
            ui.paint.plate(dot, dot.h / 2.0, colour);
            // One that is like the card shows by its edge.
            ui.paint.ring(dot, dot.h / 2.0, 1.0, faded(ui.ink.text, 0.16));
            ui.shine(key.with("shine"), dot, dot.h / 2.0);
            ui.paint.ring(around, around.h / 2.0, 2.0, faded(colour, on));
            if t.clicked {
                *at = i;
            }
        }
    }

    /// What something costs: the figure, and how much that is of the most it can be, where a slider of the rows above
    /// would stand. Both run to what is new.
    fn cost(&mut self, name: &str, now: f32, most: f32, says: impl Fn(f32) -> String) {
        let Some(r) = self.row(name, "cost performance") else { return };
        let (ui, key) = (self.ui, self.id(name));
        let v = ui.spring(key, 0, now, 0.4, 1.0);
        let part = (v / most.max(0.01)).clamp(0.0, 1.0);
        let line = Rect::new(r.right() - 190.0, r.center().y - 3.0, 190.0, 6.0);
        ui.paint.text(Rect::new(line.x - 134.0, r.y, 120.0, r.h), &says(v), 17.0, Weight::Regular, Side::Right, ui.ink.second);
        // Green while it is little, orange towards the most.
        let ink = ui::ink::mixed(ui.ink.green, ui.ink.warn, ((part - 0.5) * 2.5).clamp(0.0, 1.0));
        ui::controls::gauge(ui, line, 0.0, part, ink, 1.0);
    }

    fn fact(&mut self, name: &str, value: &str) {
        let Some(r) = self.row(name, value) else { return };
        self.ui.paint.text(r, value, 17.0, Weight::Regular, Side::Right, self.ui.ink.second);
    }
}

trait Wider {
    fn grown_x(self, by: f32) -> Rect;
}

impl Wider for Rect {
    fn grown_x(self, by: f32) -> Rect {
        Rect::new(self.x - by, self.y, self.w + 2.0 * by, self.h)
    }
}

impl Settings {
    /// For test pictures: a page with other settings than those it comes with. Nothing is saved.
    pub fn shows(&mut self, how: impl FnOnce(&mut Config)) {
        how(&mut self.config);
    }

    /// For test pictures: a PC with these microphones.
    /// For pictures: a shortcut is being picked, with this much of it held; or it is all there.
    pub fn picks(&mut self, held: u32, whole: bool) {
        if !self.pc.catching {
            (self.pc.catching, self.pc.no_keys) = (true, "");
        }
        if whole { self.caught(held) } else { self.holds(held, true) }
    }

    pub fn hears(&mut self, names: &[&str], blocked: bool) {
        self.pc.mics = Some(names.iter().map(|n| Mic { id: n.to_string(), name: n.to_string() }).collect());
        self.pc.mic_blocked = blocked;
    }

    pub fn shows_update(&mut self, found: Found, waits: bool) {
        (self.pc.found, self.pc.waits) = (found, waits);
    }

    pub fn new(dev: &Device, size: (u32, u32), scale: f32, dark: bool, demo: bool) -> Result<Self> {
        let mut ui = Ui::new(dev, size, scale, dark)?;
        ui.ink = Ink::page(dark);
        crate::ground::lay(&ui);
        let look = if demo { Default::default() } else { style::look() };
        let config = if demo { Config::default() } else { Config::load() };
        Ok(Self {
            unsaved: false,
            ui,
            tab: Tab::General,
            config,
            look,
            scroll: 0.0,
            tall: 0.0,
            maximized: false,
            pc: Pc {
                starts: !demo && crate::stay::starts(),
                apps_move: crate::appear::windows_does(),
                small: Default::default(),
                battery: demo || crate::window::battery().is_some(),
                demo,
                guarded: if demo { Default::default() } else { guarded() },
                refused: "",
                sure_all: false,
                clicked_all: false,
                catching: false,
                no_keys: "",
                pressed: 0,
                settled: None,
                mics: None,
                films: None,
                tidy: Tidy::default(),
                mic_blocked: false,
                mics_from: None,
                tongues_from: None,
                updates: demo || update::there(),
                found: if demo { Found::Unknown } else { Found::before() },
                asks: None,
                waits: false,
            },
            menu: Popup::default(),
            sought: Rc::default(),
            search: Field::default(),
            asks: false,
            spots: Vec::new(),
            found: Default::default(),
            goal: None,
            sure: None,
            parts: Default::default(),
            chosen: None,
            leaps: false,
            side_scroll: 0.0,
            unfolded: false,
            shown: None,
        })
    }

    /// How much longer a button says "Sure?".
    fn unsure_in(&self) -> Option<Duration> {
        self.sure.filter(|s| s.0 == self.tab).and_then(|s| SURE.checked_sub(s.1.elapsed()))
    }

    pub fn wheel(&mut self, notches: f32) {
        if self.menu.wheel(notches) {
            return;
        }
        if self.ui.pointer.at.is_some_and(|p| p.x < side::beside(&self.ui, SIDE)) {
            self.side_scroll -= notches * 90.0;
            return;
        }
        self.scroll -= notches * 90.0;
        (self.chosen, self.leaps) = (None, false);
    }

    /// The section the page is in. The line that decides goes from the top of the window to its end as the page does,
    /// so that the last ones have their turn too.
    fn section(&self, high: f32) -> usize {
        let parts = &self.parts[self.tab as usize];
        let most = (self.tall - high).max(0.0);
        let through = if most > 0.0 { (self.scroll / most).clamp(0.0, 1.0) } else { 0.0 };
        let line = self.scroll + 30.0 + through * (high - NAV - 78.0);
        self.chosen.filter(|n| *n < parts.len()).unwrap_or_else(|| parts.iter().rposition(|p| p.1 <= line).unwrap_or(0))
    }

    /// Goes to a section of this page, which then glows for a moment.
    fn go_to(&mut self, n: usize) {
        // What stands above the first one, as the picture of the dock, belongs to it.
        self.scroll = if n == 0 { 0.0 } else { self.parts[self.tab as usize][n].1 };
        (self.chosen, self.leaps) = (Some(n), true);
        self.ui.put(id("part"), 0, 3.0);
        self.ui.go_on(true);
    }

    /// One frame. True while another one is needed, and what the window has to do.
    pub fn frame(&mut self, dt: f32) -> Result<(bool, Option<Do>)> {
        self.ui.mirror(ui::say::from_the_right());
        self.ui.advance(dt);
        self.menu.step(&mut self.ui, &|_| None);
        self.ui.begin();
        let whole = self.ui.board.bounds();
        let ink = self.ui.ink;
        self.ui.paint.plate(whole, 0.0, ink.page);
        if self.tab == Tab::Replay && self.pc.mics.is_none() {
            self.pc.listen();
        }
        side::step(&self.ui);
        let side = side::beside(&self.ui, SIDE);
        let header = Rect::new(side, 0.0, whole.w - side, NAV + 28.0);
        self.ui.covered.set(Some(if self.menu.is_open() { whole } else { header }));
        self.page(Rect::new(side, 0.0, whole.w - side, whole.h));
        self.ui.covered.set(self.menu.is_open().then_some(whole));
        self.sidebar(Rect::new(0.0, 0.0, SIDE, whole.h));
        let r = Rect::new(whole.right() - 16.0 - 132.0, 18.0, 132.0, 44.0);
        let icons = [Icon::Min, if self.maximized { Icon::Restore } else { Icon::Max }, Icon::Close];
        let act = bar(&self.ui, "window", r, &icons).map(|i| match i {
            Icon::Min => Do::Min,
            Icon::Close => Do::Close,
            _ => Do::Max,
        });
        self.ui.covered.set(None);
        self.choose();
        self.ui.show_hint();
        Ok((self.ui.end()?, act))
    }

    fn mic_rows(&self) -> List<'static, usize> {
        let (now, all) = (&self.config.replay_ear, self.pc.mics.as_deref().unwrap_or_default());
        let usual = choice(USUAL, !all.iter().any(|m| m.id == *now), 0);
        List::default().and(std::iter::once(usual).chain(all.iter().enumerate().map(|(i, m)| choice(m.name.clone(), m.id == *now, i + 1))))
    }

    /// One came or went: also a list that is open shows it.
    fn mics_changed(&mut self) {
        self.pc.listen();
        self.menu.set(self.mic_rows());
    }

    /// The list of microphones: opened by its row, and what was picked in it.
    fn choose(&mut self) {
        if let Some(from) = self.pc.mics_from.take() {
            self.pc.listen();
            self.menu.open(&self.ui, from, self.mic_rows(), 260.0);
        }
        if let Some(from) = self.pc.tongues_from.take() {
            let now = self.look.language as usize;
            // By their names, as one looks for them.
            let mut all: Vec<_> = style::LANGUAGES.iter().enumerate().map(|(i, l)| (l, i + 1)).collect();
            all.sort_by_key(|(l, _)| l.1.to_lowercase());
            // Who cannot read its own name finds it by the English one.
            let rows = all.into_iter().map(|(l, i)| choice(l.1, i == now, TONGUES + i).also(crate::player::words::language(l.0).unwrap_or_default()));
            let usual = List::default().and([choice(USUAL, now == 0, TONGUES)]);
            *self.sought.borrow_mut() = Field::default();
            let sought = self.sought.clone();
            let says = move |ui: &Ui, key, find: &ui::controls::Finder| {
                let mut field = sought.borrow_mut();
                if find.stop {
                    *field = Field::default();
                }
                field.seek(ui, key, find, 14.0, !ui.asleep.get(), "Search");
            };
            self.menu.open_long(&self.ui, from, usual, List::default().and(rows), TONGUES + now, Rc::new(says));
        }
        let Some(n) = self.menu.draw(&self.ui, &|_| None) else { return };
        self.menu.close();
        if let Some(n) = n.checked_sub(TONGUES) {
            self.look.language = n as u8;
            // The search knows the names in the language in use.
            self.spots.clear();
            if !self.pc.demo {
                let _ = Document::edit(|l| l.language = n as u8);
                style::refresh();
                config::tell();
            }
            return;
        }
        self.config.replay_ear = n.checked_sub(1).and_then(|i| self.pc.mics.as_ref()?.get(i)).map(|m| m.id.clone()).unwrap_or_default();
        if !self.pc.demo {
            // Over what the file holds now, as every other change.
            let _ = Config { replay_ear: self.config.replay_ear.clone(), ..Config::load() }.save();
            config::tell();
        }
        self.ui.go_on(true);
    }

    /// Whether the pointer at this height drags the window: beside the buttons, over nothing else.
    fn handle(&self, x: f32, y: f32) -> bool {
        let b = side::button(&self.ui, SIDE, 40.0);
        let on_it = x >= b.x && x < b.right() && y >= b.y && y < b.bottom();
        !on_it && !self.menu.is_open() && y < NAV + 28.0 && x < self.ui.board.bounds().w - 156.0
    }

    fn sidebar(&mut self, r: Rect) {
        let ui = &self.ui;
        let field = Rect::new(r.x + 14.0, NAV + 26.0, r.w - 28.0, 40.0);
        let (top, end) = (field.bottom() + 14.0, r.h - 16.0);
        let now = TABS.iter().position(|t| t.3 == self.tab).unwrap_or(0);
        let looks = !self.found.0.is_empty();
        let section = self.section(r.h);
        // The sections of a page stand under its tab while it is open; a single one needs no name.
        let needs = |i: usize| if i == now && !looks && self.unfolded { under_tab(&self.parts[i], usize::MAX) + 6.0 * self.parts[i].first().map_or(0.0, |p| p.2) } else { 0.0 };
        // Where the tabs come to stand, for the list to show the one that is open.
        let titled = |i: usize| if TABS[i].0.is_empty() { 0.0 } else { 26.0 + if i == 0 { 0.0 } else { 12.0 } };
        let start = top;
        let place = start + (0..=now).map(titled).sum::<f32>() + ITEM * now as f32;
        let tall = start + (0..TABS.len()).map(|i| titled(i) + ITEM + needs(i)).sum::<f32>();
        if self.shown != Some((self.tab, section)) && !looks {
            let (from, to) = if self.shown.is_some_and(|s| s.0 == self.tab) && needs(now) > 0.0 {
                let y = place + ITEM + under_tab(&self.parts[now], section);
                (if section == 0 { place } else { y }, y + SUB)
            } else {
                (place, place + ITEM + needs(now))
            };
            self.side_scroll = self.side_scroll.max(to - end).min(from - top);
            self.shown = Some((self.tab, section));
        }
        self.side_scroll = self.side_scroll.clamp(0.0, (tall - end).max(0.0));
        let off = ui.length(id("side"), 0, self.side_scroll, 0.24, 1.0);
        let mut y = start - off;
        let spots: Vec<(Rect, f32)> = (0..TABS.len())
            .map(|i| {
                if titled(i) > 0.0 {
                    y += titled(i);
                }
                let a = Rect::new(r.x + 14.0, y, r.w - 28.0, ITEM);
                let open = ui.length(id(("subs", i)), 0, needs(i), 0.3, 1.0).max(0.0);
                y += ITEM + open;
                (a, open)
            })
            .collect();
        // What has gone under the search takes no clicks.
        let free = |a: Rect| {
            let y = a.y.max(field.bottom() + 4.0);
            Rect { y, h: (a.bottom() - y).max(0.0), ..a }
        };
        // The selection glides from row to row, and with them where they move.
        let (mut go, mut to, mut folds, mut stops) = (None, None, false, false);
        let list = Rect::new(r.x, field.bottom() + 4.0, r.w, (r.h - side::GAP - 2.0 - field.bottom() - 4.0).max(0.0));
        let rows = || {
            let at = ui.spring(id("side-pick"), 0, now as f32, 0.34, 0.82).clamp(0.0, TABS.len() as f32 - 1.0);
            let (above, below) = (spots[at.floor() as usize].0, spots[at.ceil() as usize].0);
            let on = ui.spring(id("side-pick"), 1, if looks { 0.0 } else { 1.0 }, 0.2, 1.0);
            // Two of them next to each other must not run together.
            side::chosen(ui, apart(Rect { y: above.y + (below.y - above.y) * at.fract(), ..above }), on);
            let plate = side::plate(ui, off);
            for (i, ((_, icon, name, tab), (a, open))) in TABS.iter().zip(&spots).enumerate() {
                if titled(i) > 0.0 {
                    side::title(ui, Rect::new(a.x + 12.0, a.y - 24.0, a.w - 24.0, 20.0), TABS[i].0);
                }
                // The arrow that brings its sections out, where it has any.
                let has = ui.spring(id(("side-more", i)), 1, if i == now && !looks { self.parts[i].first().map_or(0.0, |p| p.2) } else { 0.0 }, 0.2, 1.0).clamp(0.0, 1.0);
                let arrow = Rect::new(a.right() - 44.0, a.y, 44.0, a.h);
                if has > 0.01 {
                    let t = ui.touch(id(("side-more", i)), if has > 0.5 { free(arrow) } else { Rect::default() });
                    let out = ui.spring(id(("side-more", i)), 2, if self.unfolded { 1.0 } else { 0.0 }, 0.24, 1.0).clamp(0.0, 1.0);
                    let ink = faded(ui::ink::mixed(ui.ink.second, ui.ink.text, t.wash), has);
                    let at = point(a.right() - 24.0, a.center().y);
                    ui.paint.icon(at, Icon::Right, 12.0, faded(ink, 1.0 - out), 0.0);
                    ui.paint.icon(at, Icon::Down, 12.0, faded(ink, out), 0.0);
                    folds |= t.clicked;
                }
                let touch = ui.touch(id(("side", i)), free(if has > 0.5 { Rect { w: a.w - 44.0, ..*a } } else { *a }));
                let here = i == now && on > 0.5;
                if touch.hover && !here {
                    plate.on(apart(*a));
                }
                ui.paint.icon(point(a.x + 24.0, a.center().y), *icon, 19.0 - touch.flex(), side::ink(ui, id(("side", i)), here), touch.t);
                ui.paint.text(Rect::new(a.x + 46.0, a.y, a.w - 54.0, a.h), name, 15.0, if here { Weight::Bold } else { Weight::Medium }, Side::Left, ui.ink.text);
                if touch.clicked {
                    go = Some(*tab);
                }
                if *open < 1.0 {
                    continue;
                }
                // They come out from under the tab one after the other, along a line that shows where the page is.
                let under = a.bottom() + 2.0;
                let there = |y: f32| ((*open - (y - under)) / 12.0).clamp(0.0, 1.0);
                let line = Rect::new(a.x + 23.0, under + 5.0, 2.0, (*open - 14.0).max(0.0));
                ui.paint.plate(line, 1.0, ui.ink.fill);
                let mark = ui.length(id(("sub-mark", i)), 0, if i == now { under_tab(&self.parts[i], section) } else { ui.spring_now(id(("sub-mark", i)), 0) }, 0.3, 0.86);
                let bar = under + mark + 7.0;
                ui.paint.plate(Rect::new(line.x - 0.5, bar, 3.0, SUB - 14.0), 1.5, faded(ui.ink.accent, there(bar + SUB - 14.0) * self.parts[i].first().map_or(0.0, |p| p.2)));
                for (j, (name, _, part)) in self.parts[i].iter().enumerate() {
                    let s = Rect::new(a.x + 34.0, under + under_tab(&self.parts[i], j), a.w - 34.0, SUB);
                    let there = there(s.y + SUB * 0.8 * part) * part;
                    if there <= 0.0 {
                        break;
                    }
                    let key = id(("sub", i, j));
                    let touch = ui.touch(key, if i == now { free(s) } else { Rect::new(s.x, s.y, 0.0, 0.0) });
                    let lit = ui.spring(key, 5, if i == now && j == section { 1.0 } else { 0.0 }, 0.2, 1.0).clamp(0.0, 1.0);
                    if touch.hover && there > 0.5 {
                        plate.on(apart(s));
                    }
                    let ink = ui::ink::mixed(ui.ink.second, ui.ink.text, lit.max(touch.wash));
                    ui.paint.text(Rect::new(a.x + 46.0, s.y, s.right() - a.x - 54.0, SUB), name, 15.0, Weight::Regular, Side::Left, faded(ink, there));
                    if touch.clicked {
                        to = Some(j);
                    }
                }
            }
        };
        side::draw(ui, r.w, 40.0, "Settings", || {
            // The head stays; what scrolls dissolves under it.
            ui.paint.dissolved(list, off, tall - end - off, rows);
            let find = ui::controls::finder(ui, id("find"), field, looks || self.asks, false);
            let field = find.field;
            self.search.seek(ui, id("find"), &find, 16.0, self.asks, "Search");
            if !looks && ui.pointer.pressed {
                self.asks = ui.over(field);
            }
            stops = find.stop;
        });
        if stops {
            self.stop();
        }
        if folds {
            (self.unfolded, self.shown) = (!self.unfolded, None);
            self.ui.go_on(true);
        }
        if let Some(n) = to {
            self.go_to(n);
        } else if let Some(tab) = go {
            // The tab that is open leads back to the top of its page.
            self.leaps = tab == self.tab && !looks;
            let leaps = self.leaps;
            self.stop();
            (self.tab, self.goal, self.leaps) = (tab, None, leaps);
            self.ui.go_on(true);
        }
    }

    fn page(&mut self, r: Rect) {
        let most = (self.tall - r.h).max(0.0);
        self.scroll = self.scroll.clamp(0.0, most);
        let off = self.ui.length(id("page"), 0, self.scroll, if self.leaps { 0.42 } else { 0.24 }, 1.0);
        self.leaps &= (off - self.scroll).abs() > 0.5;
        let w = (r.w - 48.0).min(720.0);
        let x = r.x + (r.w - w) / 2.0;
        let (before, looked) = (self.config.clone(), self.look);
        let mut c = self.config.clone();
        let mut look = self.look;
        let ui = &self.ui;
        let found = !self.found.0.is_empty();
        let mut f = Form::new(ui, (x, NAV + 48.0 - off, w), self.tab, if found { How::Found(&self.found.1) } else { How::Draw });
        f.goal = self.goal.as_ref();
        f.glows = self.chosen;
        if found {
            // The page of the best one first.
            let mut seen = HashSet::new();
            for s in self.found.1.iter().filter(|s| seen.insert(s.page)) {
                f.tab = s.tab;
                s.tab.rows(&mut self.pc, &mut f, &mut c, &mut look);
            }
            if self.found.1.is_empty() {
                ui.paint.text(Rect::new(x, r.h * 0.36, w, 30.0), "Nothing found", 21.0, Weight::Bold, Side::Middle, ui.ink.text);
                ui.paint.text(Rect::new(x, r.h * 0.36 + 34.0, w, 24.0), "Try another word, like taskbar, dark or folder.", 15.0, Weight::Regular, Side::Middle, ui.ink.second);
            }
        } else {
            self.pc.sure_all = self.sure.is_some_and(|(t, at)| t == Tab::General && at.elapsed() < SURE);
            self.pc.clicked_all = false;
            self.tab.rows(&mut self.pc, &mut f, &mut c, &mut look);
            if self.pc.clicked_all {
                self.sure = (!self.pc.sure_all).then(|| (Tab::General, Instant::now()));
                ui.go_on(true);
            }
            // These hold no settings of their own.
            if !matches!(self.tab, Tab::General | Tab::Tidy | Tab::About) {
                f.card("", 1);
                let sure = self.sure.is_some_and(|(t, at)| t == self.tab && at.elapsed() < SURE);
                if f.button("Reset this page", if sure { "Sure?" } else { "Reset" }) {
                    self.sure = (!sure).then(|| (self.tab, Instant::now()));
                    if sure {
                        self.tab.back(&mut c, &mut look);
                    }
                    ui.go_on(true);
                }
            }
        }
        f.close();
        if !found {
            self.parts[self.tab as usize] = std::mem::take(&mut f.parts).into_iter().map(|(name, y, there)| (name, y + off - (NAV + 48.0), there)).collect();
            // The first one stands there only beside others: it comes and goes with them.
            if let [first, rest @ ..] = &mut self.parts[self.tab as usize][..] {
                first.2 = rest.iter().map(|p| p.2).fold(0.0, f32::max);
            }
        }
        let (go, met) = (f.go.take(), f.met);
        let title = if found { "Search" } else { self.tab.name() };
        self.tall = f.y + off + 32.0;
        // A page that comes, and what a search finds, comes up out of the ground.
        let come = ui.spring_from(id(("page-in", self.tab as u8, found)), 0, 0.0, 1.0, 0.22, 1.0).clamp(0.0, 1.0);
        if come < 0.996 {
            ui.paint.plate(r, 0.0, faded(ui.ink.page, 1.0 - come));
        }
        // The title stays; what scrolls dissolves under it.
        edge::above(ui, Rect::new(r.x, 0.0, r.w, 118.0), 34.0, off);
        edge::below(ui, Rect::new(r.x, r.h - 76.0, r.w, 76.0), 0.0, self.tall - r.h - off);
        ui.paint.text(Rect::new(r.x + 160.0, NAV - 18.0, r.w - 320.0, 30.0), title, 17.0, Weight::Bold, Side::Middle, ui.ink.text);
        if c != before {
            self.config = c;
            if !self.pc.demo {
                // How its lists look, Task Manager keeps by itself and tells nobody.
                let kept = Config::load();
                macro_rules! keep {
                    ($($field:ident),*) => {{ $(self.config.$field = kept.$field;)* }};
                }
                keep!(tasks_columns, tasks_widths, tasks_mini, tasks_proc_cols, tasks_proc_order, tasks_proc_widths, tasks_service_cols);
                let _ = self.config.save();
                config::tell();
            }
        }
        if let Some(y) = met.filter(|_| self.ui.spring_now(id("goal"), 0) > 1.5) {
            // Into the middle; afterwards the wheel is free again.
            self.scroll = y + off - r.h * 0.4;
        }
        if let Some(to) = go {
            self.show(to);
        }
        // In the hand the glass changes everywhere at once, and is saved when it is let go.
        if (look.glass, look.feel) != (looked.glass, looked.feel) && !self.pc.demo {
            render::glass::spring::choose(look.feel);
            render::glass::recipe::choose(look.glass);
            config::tell_glass(look.glass);
            self.unsaved = true;
        }
        self.look = look;
        let settled = self.unsaved && !self.ui.pointer.down;
        if look != (style::Look { glass: look.glass, feel: look.feel, ..looked }) || settled {
            self.unsaved = false;
            if !self.pc.demo {
                if let Some(p) = config::path() { crate::preferences::before_change(&p); }
                let _ = Document::edit(|l| *l = look);
                style::refresh();
                config::tell();
            }
        }
    }

    /// Goes to a row on its page.
    fn show(&mut self, (tab, card, name): (Tab, String, String)) {
        self.stop();
        (self.tab, self.scroll) = (tab, 0.0);
        self.goal = Some((card, name));
        self.ui.put(id("goal"), 0, 1.6);
        self.ui.go_on(true);
    }

    /// No search anymore.
    fn stop(&mut self) {
        self.search.say("");
        self.asks = false;
        self.scroll = 0.0;
        (self.chosen, self.leaps) = (None, false);
        self.found = Default::default();
    }

    /// Letters: whatever is typed is looked for.
    pub fn typed(&mut self, c: char) {
        if self.menu.seeks() {
            self.sought.borrow_mut().typed(c);
            return self.seek();
        }
        if c.is_control() && !self.asks {
            return;
        }
        self.asks = true;
        self.search.typed(c);
        self.look_for();
    }

    /// What is typed in the field of the open menu.
    fn seek(&mut self) {
        let words = self.sought.borrow().words();
        self.menu.sought(&self.ui, &words);
    }

    fn look_for(&mut self) {
        let words = self.search.words();
        if words.trim() == self.found.0 {
            return;
        }
        if self.spots.is_empty() {
            self.spots = spots(&self.ui, self.pc.battery, self.pc.updates);
        }
        self.scroll = 0.0;
        self.found = (words.trim().into(), find::find(&words, &self.spots));
    }

    /// To the best of what was found.
    pub fn enter(&mut self) {
        if let Some(s) = self.found.1.first().cloned() {
            self.show((s.tab, s.card, s.name));
        }
    }

    /// True when it was meant for the search.
    fn key(&mut self, k: VIRTUAL_KEY) -> bool {
        if self.menu.seeks() && !matches!(k, VK_UP | VK_DOWN | VK_RETURN) && (k != VK_ESCAPE || !self.sought.borrow().words().is_empty()) {
            if k == VK_ESCAPE {
                *self.sought.borrow_mut() = Field::default();
            } else {
                self.sought.borrow_mut().key(k, crate::field::ctrl(), held(VK_SHIFT));
            }
            self.seek();
            return true;
        }
        if self.menu.key(&self.ui, k, &|_| None) {
            return true;
        }
        match k {
            VK_ESCAPE if self.asks || !self.found.0.is_empty() => self.stop(),
            VK_RETURN if self.asks => self.enter(),
            VK_F if crate::field::ctrl() => self.asks = true,
            VK_TAB if !self.asks => {
                let i = TABS.iter().position(|t| t.3 == self.tab).unwrap_or(0);
                let step = if held(VK_SHIFT) { TABS.len() - 1 } else { 1 };
                (self.tab, self.scroll) = (TABS[(i + step) % TABS.len()].3, 0.0);
                self.chosen = None;
                self.ui.go_on(true);
            }
            _ if self.asks => {
                let took = self.search.key(k, crate::field::ctrl(), held(VK_SHIFT));
                self.look_for();
                return took;
            }
            _ => return false,
        }
        true
    }

    /// The keys that were pressed while a shortcut is picked.
    fn caught(&mut self, chord: u32) {
        if !self.pc.catching {
            return;
        }
        self.pc.no_keys = "";
        if chord != u32::from(VK_ESCAPE.0) {
            if let Some(why) = crate::chord::refuses(chord) {
                (self.pc.no_keys, self.pc.pressed, self.pc.settled) = (why, chord, Some(false));
                return;
            }
            // Over what the file holds now, as every other change.
            self.config.replay_keys = chord;
            self.pc.settled = Some(true);
            if !self.pc.demo {
                let _ = Config { replay_keys: chord, ..Config::load() }.save();
                config::tell();
            }
        }
        (self.pc.catching, self.pc.pressed) = (false, 0);
    }

    /// Ctrl, Alt, Shift or Win went down or up while a shortcut is picked. What was refused stays to be seen until
    /// something new is pressed.
    fn holds(&mut self, held: u32, down: bool) {
        if down || self.pc.no_keys.is_empty() {
            (self.pc.pressed, self.pc.no_keys) = (held, "");
        }
    }

    /// Reads again what another window of ours changed.
    fn reload(&mut self) {
        (self.config, self.look) = (Config::load(), style::look());
        self.pc.guarded = guarded();
        self.pc.films = None;
    }
}

/// All rows of all pages.
fn spots(ui: &Ui, battery: bool, updates: bool) -> Vec<Spot> {
    let mut f = Form::new(ui, (0.0, 0.0, 0.0), Tab::Look, How::Note(Vec::new()));
    let mut pc = Pc { small: Default::default(), starts: false, apps_move: false, battery, demo: true, films: Some(crate::replay::Screen { size: (1920, 1080), rate: 165 }), tidy: Tidy::default(), guarded: Default::default(), refused: "", sure_all: false, clicked_all: false, catching: false, no_keys: "", pressed: 0, settled: None, mics: None, mic_blocked: false, mics_from: None, tongues_from: None, updates, found: Found::Unknown, asks: None, waits: false };
    for t in &TABS {
        f.tab = t.3;
        // With the dock hiding, so that the rows about that are there to be found.
        t.3.rows(&mut pc, &mut f, &mut Config { hides: true, ..Config::default() }, &mut Default::default());
    }
    if let How::Note(all) = f.how { all } else { Vec::new() }
}

impl Tab {
    fn name(self) -> &'static str {
        TABS.iter().find(|t| t.3 == self).map_or("", |t| t.2)
    }

    /// Puts what this page holds back to how it came. What the user gathered stays, and what Windows
    /// keeps itself is not touched.
    fn back(self, c: &mut Config, look: &mut style::Look) {
        let d = Config::default();
        macro_rules! back {
            ($($field:ident),*) => {{ $(c.$field = d.$field;)* }};
        }
        match self {
            Tab::Look => {
                back!(accent, shape, shared, compact, pack, replacements);
                *look = style::Look { language: look.language, ..Default::default() };
            }
            Tab::Dock => back!(edge, left, joined, apart, everywhere, hides, hide_after, reveal, speed, size, shrink, closes, lift, names, peek, dock_bin),
            Tab::Controls => back!(seconds, date, corner, panel),
            Tab::Launcher => back!(extent, columns, app_icons, app_names, launcher_main, start_all, pin_rows, last, most_used, find_files, find_pages, answers, actions, web, learn, web_enter, run_box, person, foot),
            Tab::Windows => back!(previews, titles, switcher_main, here, minimized, split, gutter),
            Tab::Desktop => back!(icons, arrange, show_icons, lock_bin),
            Tab::Toasts => back!(toasts, toast_stay, usb_cards),
            Tab::Clipboard => back!(paste, plain, lines, pictures, emoji),
            Tab::Snip => back!(snip, print, shots),
            Tab::Replay => back!(replay, replay_seconds, replay_keys, replay_lines, replay_rate, replay_bits, replay_small, replay_chime, replay_sound, replay_mic, replay_ear),
            Tab::Files => back!(list, rows, folders_first, single, facts, weigh, pane, enter, viewer, player, recents, dates, thousand, side, first, resume),
            Tab::Notepad => back!(wrap, letters),
            Tab::Tasks => back!(tasks, tasks_options),
            Tab::General | Tab::Tidy | Tab::About => {}
        }
    }

    fn rows(self, pc: &mut Pc, f: &mut Form, c: &mut Config, look: &mut style::Look) {
        match self {
            Tab::General => {
                f.card("System", 2);
                let says = look.language.checked_sub(1).map_or(USUAL, |n| style::LANGUAGES[n as usize].1);
                if let Some(at) = f.fold("Language", says) {
                    pc.tongues_from = Some(at);
                }
                let mut starts = pc.starts;
                if f.switch("Start when you sign in", &mut starts) && !pc.demo {
                    let _ = crate::stay::start_with_windows(starts);
                    pc.starts = crate::stay::starts();
                }
                f.note("It starts again by itself after a crash. If that does not help, Windows' taskbar comes back.");
                // The search knows these from their own pages.
                if f.whole() && !matches!(f.how, How::Note(_)) {
                    takes_over(pc, f, c);
                }
                f.card("Settings backups", 3);
                if f.button("Export settings", "Save as") && !pc.demo { crate::preferences::ask("export", ""); }
                if f.button("Import settings", "Choose") && !pc.demo { crate::preferences::ask("import", ""); }
                if f.button("Automatic backups", "Open") && !pc.demo { crate::preferences::show(); }
                f.note("A backup is made on every day you change something. The last seven stay.");
                f.card("Start over", 1);
                if f.button("All settings", if pc.sure_all { "Sure?" } else { "Reset" }) {
                    pc.clicked_all = true;
                    if pc.sure_all {
                        let kept = Config {
                            pins: c.pins.clone(),
                            recent: c.recent.clone(),
                            kept: c.kept.clone(),
                            stacks: c.stacks.clone(),
                            dropped: c.dropped.clone(),
                            order: c.order.clone(),
                            placed: c.placed.clone(),
                            places: c.places.clone(),
                            ours: c.ours,
                            ours_text: c.ours_text,
                            dialogs: c.dialogs,
                            boxes: c.boxes,
                            ..Config::default()
                        };
                        (*c, *look) = (kept, Default::default());
                    }
                }
            }
            Tab::Look => {
                f.card("Theme", 4);
                let mut at = Theme::ALL.iter().position(|t| *t == look.theme).unwrap_or(2);
                if f.choice("Mode", &["Light", "Dark", "System"], &mut at) {
                    look.theme = Theme::ALL[at];
                }
                f.colours("Accent color", &mut c.accent);
                let mut colours = !look.plain_sides;
                if f.switch("Wallpaper colors in sidebars", &mut colours) {
                    look.plain_sides = !colours;
                }
                f.switch("Smaller controls everywhere", &mut c.compact);
                f.note("System follows the light or dark mode of this PC.");
                f.glass(&mut look.glass);
                f.card("Motion", 6);
                let mut moves = !look.reduce_motion;
                if f.switch("Animations in Meniscus", &mut moves) {
                    look.reduce_motion = !moves;
                }
                f.feel(&mut look.feel);
                let mut pace = usize::from(look.quick);
                if f.choice("Animation speed", &["Regular", "Faster"], &mut pace) {
                    look.quick = pace == 1;
                }
                let mut act = !look.calm_icons;
                if f.switch("Icons move when you point at them", &mut act) {
                    look.calm_icons = !act;
                }
                let mut apps = pc.apps_move;
                if f.switch("Window animations in all apps", &mut apps) && !pc.demo {
                    crate::appear::have_windows(apps);
                    pc.apps_move = crate::appear::windows_does();
                }
                f.note("The last switch changes how Windows animates all apps when you open, close or minimize a window.");
                f.card("Icons", 3);
                if f.button("Dock icon pack", "Choose") && !pc.demo { crate::preferences::ask("pack", ""); }
                if f.button("Custom dock icons", "Reset") { c.pack.clear(); c.replacements.clear(); }
                f.switch("Same shape for all apps", &mut c.shape);
                f.note("A pack is a folder of PNG or ICO files named after the apps. For a single one, right-click it in the dock.");
            }
            Tab::Dock => {
                if f.whole() {
                    // The dock itself is not mirrored.
                    let r = Rect::new(f.x, f.y, f.w, dock::tall(f.ui, c));
                    f.ui.paint.upright(r, || pc.small.draw(f.ui, r, c, pc.demo));
                    f.y += r.h + 26.0;
                }
                // Not shown while the dock stays, yet the search knows of them.
                let stays = c.hides || !f.whole();
                let along = crate::dock::lies(c.edge) || !f.whole();
                f.card("Position", if along { 4 } else { 2 });
                const EDGES: [usize; 4] = [0, crate::dock::TOP, 1, 2];
                let mut at = EDGES.iter().position(|e| *e == c.edge).unwrap_or(0);
                if f.choice("Screen edge", &["Bottom", "Top", "Left", "Right"], &mut at) {
                    c.edge = EDGES[at];
                }
                if along {
                    let mut at = usize::from(!c.left);
                    if f.choice("Alignment", &["Left", "Middle"], &mut at) {
                        c.left = at == 0;
                    }
                    f.switch("Start button together with the apps", &mut c.joined);
                    f.switch("Time and status in the right corner", &mut c.apart);
                }
                let mut only = !c.everywhere;
                if f.switch("Only on the main screen", &mut only) {
                    c.everywhere = !only;
                }
                f.card("Hiding", if stays { 4 } else { 1 });
                f.switch("Hide when not in use", &mut c.hides);
                if f.out("hides", stays) {
                    f.choice("Hide after", &["At once", "1 s", "2 s", "5 s"], &mut c.hide_after);
                    f.choice("Show again", &["At once", "After a moment", "Slower"], &mut c.reveal);
                    f.choice("Sliding speed", &["Slow", "Normal", "Fast"], &mut c.speed);
                    f.note("Move the pointer to that edge of the screen and it comes back.");
                    f.full();
                }
                f.card("Size", 1);
                f.choice("Icons", &["Small", "Medium", "Large"], &mut c.size);
                f.card("Apps", 4);
                f.switch("Glass rises under the pointer", &mut c.lift);
                f.switch("Names above the apps", &mut c.names);
                f.switch("Previews of open windows", &mut c.peek);
                f.switch("Recycle Bin in the dock", &mut c.dock_bin);
                f.note("Hold Shift and drag one app onto another to group them.");
                f.card("Clicks", 2);
                f.switch("Clicking the app in front minimizes it", &mut c.shrink);
                let mut at = usize::from(c.closes);
                if f.choice("Middle mouse button", &["New window", "Close"], &mut at) {
                    c.closes = at == 1;
                }
            }
            Tab::Controls => {
                let along = crate::dock::lies(c.edge) || !f.whole();
                f.card("Clock", if along { 2 } else { 1 });
                if along {
                    f.switch("Seconds in the time", &mut c.seconds);
                }
                f.switch("Date below the time", &mut c.date);
                // As they stand there.
                let row = config::CORNER_ROW.iter().filter(|i| pc.battery || **i != config::BATTERY);
                f.card("Beside the clock", row.clone().count());
                for i in row {
                    f.switch(config::CORNER[*i], &mut c.corner[*i]);
                }
                f.note("Turn everything off and the corner goes away. Windows + A still opens what is behind it. Keyboard language appears only when you have more than one keyboard layout.");
                f.card("Control Center", config::PANEL.len());
                // As they stand in the panel: the brightness, kept last, below the loudness.
                for i in [0, 1, 2, 3, 4, 9, 5, 6, 7, 8] {
                    f.switch(config::PANEL[i], &mut c.panel[i]);
                }
                f.note("What you see when you click the clock. The date is always shown. The appearance buttons switch between light and dark.");
            }
            Tab::Launcher => {
                f.card("Layout", 5);
                f.choice("Size", &["Compact", "Regular", "Large"], &mut c.extent);
                let mut at = c.columns.clamp(5, 7) - 5;
                if f.choice("Apps in a row", &["5", "6", "7"], &mut at) {
                    c.columns = at + 5;
                }
                f.choice("App icons", &["Small", "Regular", "Large"], &mut c.app_icons);
                f.switch("App names", &mut c.app_names);
                f.switch("Only on the main screen", &mut c.launcher_main);
                f.card("Home", 4);
                let mut at = usize::from(c.start_all);
                if f.choice("Opens on", &["Home", "All apps"], &mut at) {
                    c.start_all = at == 1;
                }
                let mut at = c.pin_rows.clamp(2, 4) - 2;
                if f.choice("Rows of pinned apps", &["2", "3", "4"], &mut at) {
                    c.pin_rows = at + 2;
                }
                f.switch("Apps you opened last", &mut c.last);
                let mut at = usize::from(c.most_used);
                if f.choice("Order of all apps", &["A to Z", "Most used"], &mut at) {
                    c.most_used = at == 1;
                }
                f.note("A small screen shows fewer rows.");
                f.card("Search results", 6);
                f.switch("Files", &mut c.find_files);
                f.switch("Windows settings", &mut c.find_pages);
                f.switch("Answers to sums, units and currencies", &mut c.answers);
                f.switch("Actions", &mut c.actions);
                f.choice("Web search", &["Off", "Google", "Bing", "DuckDuckGo"], &mut c.web);
                f.switch("Enter searches the web if nothing is found", &mut c.web_enter);
                f.note("Apps are always found. Actions are things like connect VPN, Wi-Fi off, dark mode or restart. What you type goes to the web only when you pick that row. Currency rates come from exchangerate-api.com once a day, when you ask for one.");
                f.card("Search history", 2);
                f.switch("Learn from what I pick", &mut c.learn);
                if f.button("Forget what it learned", "Forget") && !pc.demo {
                    crate::learned::forget();
                }
                f.note("What you pick for a word comes first the next time you type it. It stays on this PC.");
                f.card("Run box", 2);
                f.switch("Use Meniscus for Win+R", &mut c.run_box);
                if f.button("Clear run history", "Clear") && !pc.demo {
                    crate::runline::History::default().save();
                }
                f.note("Off opens Windows\u{2019} own Run box instead. History is kept on this PC.");
                f.card("Bottom bar", 5);
                f.switch("Your name", &mut c.person);
                for (name, on) in ["Settings button", "Sleep button", "Restart button", "Shut down button"].into_iter().zip(&mut c.foot) {
                    f.switch(name, on);
                }
            }
            Tab::Windows => {
                f.card("Alt+Tab", 5);
                f.choice("Size", &["Small", "Medium", "Large"], &mut c.previews);
                f.switch("Titles under the windows", &mut c.titles);
                f.switch("Only on the main screen", &mut c.switcher_main);
                f.switch("Only windows on this screen", &mut c.here);
                f.switch("Include minimized windows", &mut c.minimized);
                f.note("Hold Alt and press Tab. A quick tap goes straight to the last window.");
                f.card("Window snapping", 2);
                // Kept from a quarter to three quarters, as 0 to 100.
                let mut at = [8, 33, 67, 92].iter().filter(|v| c.split >= **v).count();
                if f.choice("Width of the left window", &["25%", "33%", "50%", "67%", "75%"], &mut at) {
                    c.split = [0, 17, 50, 83, 100][at];
                }
                f.choice("Space between windows", &["None", "4", "8", "16"], &mut c.gutter);
                f.note("Right-click a running app in the dock and choose Snap window.");
            }
            Tab::Desktop => {
                f.card("Icons", 4);
                f.switch("Show desktop icons", &mut c.show_icons);
                f.choice("Size", &["Small", "Medium", "Large"], &mut c.icons);
                f.switch("Align to a grid", &mut c.arrange);
                f.switch("Keep the Recycle Bin at the top left", &mut c.lock_bin);
            }
            Tab::Snip => {
                f.card("Snipping tool", if c.snip { 2 } else { 1 });
                f.switch("Use Meniscus for Win+Shift+S", &mut c.snip);
                if f.out("snip", c.snip) {
                    f.switch("Print Screen opens it too", &mut c.print);
                    f.note("The screen freezes when you press the keys. Then pick a part of it, a window, all of it, or text to copy.");
                    f.card("After a screenshot", 1);
                    f.switch("Keep in Pictures > Screenshots", &mut c.shots);
                    f.note("Every screenshot is copied. It also stays in the corner for a few seconds: click it to edit it, or drag it into another app.");
                    f.full();
                }
                if f.out("no snip", !c.snip) {
                    f.note("The Windows snipping tool opens instead.");
                    f.full();
                }
            }
            Tab::Replay => {
                f.card("Instant Replay", 1);
                f.switch("Record in the background", &mut c.replay);
                f.note("Replays stay in memory until you press your shortcut. Videos > Replays groups clips by app or game. Desktop clips stay in Replays.");
                if f.out("replay", c.replay) {
                    f.card("Clip", 2);
                    if f.keys("Shortcut", if pc.catching { pc.pressed } else { c.replay_keys }, pc.catching, !pc.no_keys.is_empty(), pc.settled.take()) {
                        (pc.catching, pc.no_keys, pc.pressed) = (!pc.catching, "", 0);
                    }
                    if let Some(x) = f.amount("Length", &crate::replay::said(c.replay_seconds), crate::replay::spot(c.replay_seconds), crate::replay::spot(Config::default().replay_seconds)) {
                        c.replay_seconds = crate::replay::at_spot(x);
                    }
                    f.note(if pc.no_keys.is_empty() { "Click it, then press the keys you want. Esc cancels." } else { pc.no_keys });
                    let screen = *pc.films.get_or_insert_with(crate::replay::Screen::main);
                    let (sizes, rates) = (screen.sizes(), screen.rates());
                    f.card("Video", 6);
                    let mut at = screen.size_at(c.replay_lines);
                    if f.choice("Resolution", &sizes.iter().map(String::as_str).collect::<Vec<_>>(), &mut at) {
                        c.replay_lines = screen.size_kept(at);
                    }
                    let mut at = c.replay_rate.min(rates.len() - 1);
                    if f.choice("Frames per second", &rates.iter().map(String::as_str).collect::<Vec<_>>(), &mut at) {
                        c.replay_rate = at;
                    }
                    if let Some(x) = f.amount("Quality", &format!("{} Mbit/s", c.replay_bits), crate::replay::bits_spot(c.replay_bits), crate::replay::bits_spot(Config::default().replay_bits)) {
                        c.replay_bits = crate::replay::bits_at(x);
                    }
                    let mut at = usize::from(c.replay_small);
                    if f.choice("Codec", &["H.264", "HEVC"], &mut at) {
                        c.replay_small = at == 1;
                    }
                    f.cost("Graphics card", crate::replay::effort(c, &screen), screen.most(), |v| format!("{v:.0} %"));
                    f.cost("Memory", crate::replay::holds(c) as f32, crate::replay::most_held() as f32, |v| format!("{:.0} MB", (v / 5.0).round() * 5.0));
                    f.note("HEVC looks better at the same size, H.264 plays in more places. The bars are estimates for a moving screen, measured on an RTX 5070.");
                    let (none, blocked) = (pc.mics.as_ref().is_some_and(Vec::is_empty) && !pc.demo, pc.mic_blocked);
                    let all = matches!(f.how, How::Note(_));
                    let (picks, wrong) = (c.replay_mic && !none || all, c.replay_mic && (none || blocked));
                    f.card("Sound", 3 + usize::from(picks) + usize::from(wrong));
                    f.switch("Chime when a clip is saved", &mut c.replay_chime);
                    f.switch("PC sound", &mut c.replay_sound);
                    if f.switch("My microphone", &mut c.replay_mic) {
                        // Plugged in or allowed meanwhile.
                        pc.mics = None;
                    }
                    if f.out("mic", picks) {
                        let name = pc.mics.iter().flatten().find(|m| m.id == c.replay_ear).map_or(USUAL, |m| &m.name).to_string();
                        if let Some(at) = f.fold("Microphone", &name) {
                            pc.mics_from = Some(at);
                        }
                        f.full();
                    }
                    if f.out("no mic", wrong) {
                        if none {
                            f.warns("No microphone is connected", "");
                        } else if f.warns("Windows blocks the microphone", "Allow\u{2026}") && !pc.demo {
                            let _ = start::sources::shell_execute(crate::mic::PAGE, None, None);
                        }
                        f.note(if none { "Plug one in and it is used by itself." } else { "Your clips have no voice until you turn on microphone access, and access for desktop apps, in Windows. Only Windows can change that." });
                        f.full();
                    }
                    f.full();
                }
            }
            Tab::Toasts => {
                f.card("New notifications", if c.toasts { 2 } else { 1 });
                f.switch("Show notifications in Meniscus", &mut c.toasts);
                if f.out("toasts", c.toasts) {
                    f.choice("Show them for", &crate::toast::TIMES, &mut c.toast_stay);
                    f.note("They wait while the pointer is on them. Click one to open it, or flick it to the right to dismiss it. Calls and reminders stay until you answer. Do Not Disturb and full-screen games keep them quiet.");
                    f.full();
                }
                if f.out("no toasts", !c.toasts) {
                    f.note("Windows shows notifications instead.");
                    f.full();
                }
                f.card("Removable storage", 1);
                f.switch("USB stick notifications", &mut c.usb_cards);
                f.note("Shows a quiet card with Open and Eject when a removable drive connects.");
            }
            Tab::Clipboard => {
                f.card("History", 1);
                let mut on = pc.demo || number(CLIPBOARD, "EnableClipboardHistory") == Some(1);
                if f.switch("Remember what you copy", &mut on) && !pc.demo {
                    put(CLIPBOARD, "EnableClipboardHistory", u32::from(on));
                }
                f.note("Open it with Win and V. Windows keeps the last 25 things, and forgets them when the PC restarts.");
                f.card("Pasting", if c.paste { 2 } else { 1 });
                f.switch("Paste what you pick right away", &mut c.paste);
                if f.out("paste", c.paste) {
                    f.switch("Paste as plain text", &mut c.plain);
                    f.note("Plain text takes on the look of where you paste it: no fonts, colors or links come along.");
                    f.full();
                }
                if f.out("no paste", !c.paste) {
                    f.note("It is only copied and you paste it yourself.");
                    f.full();
                }
                f.card("In the list", 2);
                f.choice("Lines of text", &["1 line", "3 lines", "5 lines"], &mut c.lines);
                f.switch("Pictures", &mut c.pictures);
                f.card("Emoji", 1);
                f.switch("Use Meniscus for Win+.", &mut c.emoji);
            }
            Tab::Files => {
                default_switch(pc, f, &mut c.ours, crate::defaults::Side::Files);
                f.card("Open and Save", 1);
                if f.switch("Use Files in Open and Save windows", &mut c.dialogs) && !pc.demo {
                    pc.refused = "";
                    if !c.dialogs {
                        crate::dialogs::off();
                    } else if let Err(why) = crate::dialogs::on() {
                        (c.dialogs, pc.refused) = (false, why);
                    }
                }
                f.note(if pc.refused.is_empty() { "Apps that add their own options to the window keep Windows\u{2019} one." } else { pc.refused });
                let changed = pc.demo || crate::files::views::any();
                f.card("View", 6 + usize::from(changed));
                let mut at = usize::from(!c.list);
                if f.choice("Show files as", &["Details", "Tiles"], &mut at) {
                    c.list = at == 0;
                }
                f.choice("Row height", &["Compact", "Regular", "Roomy"], &mut c.rows);
                f.switch("Folders before files", &mut c.folders_first);
                f.switch("Size and date under tiles", &mut c.facts);
                f.switch("Folder sizes", &mut c.weigh);
                f.switch("Preview pane", &mut c.pane);
                if changed && f.button("Folders with their own view", "Reset all") && !pc.demo {
                    crate::files::views::forget();
                    config::tell();
                }
                f.note("Switch a folder to details or tiles, or sort it, and only that folder stays that way. Sizes of folders are counted in the background while you look at them.");
                f.card("Opening files", 4);
                f.switch("Open with one click", &mut c.single);
                f.switch("Open archives like folders", &mut c.enter);
                f.switch("Open pictures in Meniscus", &mut c.viewer);
                f.switch("Open videos in Meniscus", &mut c.player);
                f.card("Dates and sizes", 2);
                f.choice("Dates", &["Short", "Windows", "Universal"], &mut c.dates);
                let mut at = usize::from(c.thousand);
                if f.choice("Sizes", &["1 KB = 1024", "1 KB = 1000"], &mut at) {
                    c.thousand = at == 1;
                }
                f.note("Short says how long ago for a week. Universal is as 2026-11-05 13:45.");
                f.card("Sidebar", config::SIDE.len() + 1);
                for k in config::SIDE_ROW {
                    f.switch(config::SIDE[k], &mut c.side[k]);
                }
                if f.switch("Remember recent files", &mut c.recents) && !c.recents && !pc.demo {
                    crate::opened::forget();
                }
                f.note("Cloud folders are those of OneDrive, Dropbox and others on this PC. Your pinned folders always show: drag a folder in to add it, right-click one to take it out.");
                f.card("Tabs", 2);
                // Without Home there is no starting there.
                if c.side[0] {
                    f.choice("New tabs open", &["Home", "Desktop", "Downloads", "Documents"], &mut c.first);
                } else {
                    c.first = c.first.max(1);
                    let mut at = c.first - 1;
                    f.choice("New tabs open", &["Desktop", "Downloads", "Documents"], &mut at);
                    c.first = at + 1;
                }
                f.switch("Reopen the last folders", &mut c.resume);
                f.card("Shared with Windows", 2);
                let mut endings = pc.demo || number(ADVANCED, "HideFileExt") == Some(0);
                if f.switch("Show file extensions", &mut endings) && !pc.demo {
                    put(ADVANCED, "HideFileExt", u32::from(!endings));
                }
                let mut hidden = !pc.demo && number(ADVANCED, "Hidden") == Some(1);
                if f.switch("Show hidden files", &mut hidden) && !pc.demo {
                    put(ADVANCED, "Hidden", if hidden { 1 } else { 2 });
                }
                f.note("These two are Windows' own settings, so its File Explorer follows them too.");
            }
            Tab::Notepad => {
                default_switch(pc, f, &mut c.ours_text, crate::defaults::Side::Notepad);
                f.card("Text", 2);
                let mut size = usize::from(c.letters > 14) + usize::from(c.letters > 17);
                if f.choice("Text size", &["Small", "Medium", "Large"], &mut size) {
                    c.letters = [13, 15, 19][size];
                }
                f.switch("Wrap long lines", &mut c.wrap);
                f.note("What you have not saved is still there when you open Notepad again.");
            }
            Tab::Tasks => {
                f.card("Default app", 1);
                f.switch("Use Meniscus Task Manager", &mut c.tasks);
                if f.out("tasks", c.tasks) {
                    f.note("Opens with Ctrl+Shift+Esc. Windows\u{2019} own is still there with Ctrl+Alt+Delete.");
                    let o = &mut c.tasks_options;
                    f.card("Window", 2);
                    f.switch("Always on top", &mut o.top);
                    f.switch("Processor meter in the tray", &mut o.tray);
                    f.note("The meter shows while Task Manager is open.");
                    f.card("Readings", 1);
                    f.choice("Update speed", &crate::tasks::SPEEDS.map(|s| s.0), &mut o.speed);
                    f.note("High reads twice a second, Normal once, and Low every four seconds.");
                    f.card("Opens on", crate::tasks::TABS.len());
                    for (i, page) in crate::tasks::TABS.iter().enumerate() {
                        if f.pick(page.1, o.start == i) {
                            o.start = i;
                        }
                    }
                    f.full();
                }
                if f.out("no tasks", !c.tasks) {
                    f.note("Ctrl+Shift+Esc opens Windows\u{2019} own Task Manager.");
                    f.full();
                }
            }
            Tab::Tidy => windows_extras(pc, f),
            Tab::About => {
                f.card("Meniscus", 1);
                f.fact("Version", env!("CARGO_PKG_VERSION"));
                if pc.updates {
                    updates(pc, f, c);
                }
            }
        }
    }
}

/// The parts of Meniscus that stand in for one of Windows, each to be had or not.
fn takes_over(pc: &mut Pc, f: &mut Form, c: &mut Config) {
    use crate::defaults::{self, Side};
    f.card("Meniscus instead of Windows", 9);
    for (name, side) in [("Files for folders and archives", Side::Files), ("Notepad for text files", Side::Notepad)] {
        let on = match side {
            Side::Files => &mut c.ours,
            Side::Notepad => &mut c.ours_text,
        };
        if f.switch(name, on) && !pc.demo {
            if *on { defaults::on(side) } else { defaults::off(side) }
            pc.guarded = guarded();
        }
    }
    if f.switch("Files in Open and Save windows", &mut c.dialogs) && !pc.demo {
        pc.refused = "";
        if !c.dialogs {
            crate::dialogs::off();
        } else if let Err(why) = crate::dialogs::on() {
            (c.dialogs, pc.refused) = (false, why);
        }
    }
    f.switch("Messages and questions of other apps", &mut c.boxes);
    f.switch("Task Manager with Ctrl+Shift+Esc", &mut c.tasks);
    f.switch("Screenshots with Win+Shift+S", &mut c.snip);
    f.switch("Notifications", &mut c.toasts);
    f.switch("Run with Win+R", &mut c.run_box);
    f.switch("Emoji with Win and the period key", &mut c.emoji);
    f.note(if pc.refused.is_empty() { "What is off, Windows does as before. The other pages have more about each." } else { pc.refused });
}

/// What Windows does unasked: chosen first, and changed all at once, as Windows asks about it.
fn windows_extras(pc: &mut Pc, f: &mut Form) {
    let t = &mut pc.tidy;
    if t.is.is_empty() {
        if pc.demo { t.is = vec![Some(true); tidy::ALL.len()] } else { t.read() }
    }
    for (n, (card, says)) in tidy::CARDS.iter().enumerate() {
        let here = || tidy::ALL.iter().enumerate().filter(|(i, x)| x.card == n && t.is[*i].is_some());
        f.card(card, here().count());
        let rows: Vec<usize> = here().map(|(i, _)| i).collect();
        for i in rows {
            let mut on = t.wants[i].or(t.is[i]).unwrap_or(true);
            if f.switch(tidy::ALL[i].name, &mut on) && !t.busy {
                (t.wants[i], t.failed) = (Some(on), false);
            }
        }
        f.note(says);
    }
    if !f.whole() || matches!(f.how, How::Note(_)) {
        return;
    }
    f.card("Change Windows", 2);
    let some = (0..t.is.len()).any(|i| t.wants[i].or(t.is[i]) == Some(true));
    if f.button("Everything above", if some { "Turn off" } else { "Turn on" }) && !t.busy {
        (t.wants, t.failed) = ([Some(!some); tidy::ALL.len()], false);
    }
    let all = t.changes();
    let says = match (t.busy, all.len()) {
        (true, _) => "Changing Windows\u{2026}".to_string(),
        (_, 0) => "Nothing to change".into(),
        (_, 1) => "1 change".into(),
        (_, n) => format!("{n} changes"),
    };
    if f.button_that_says("apply", &says, "Apply", !all.is_empty(), !t.busy && !all.is_empty()) && !pc.demo {
        (t.busy, t.failed, t.go) = (true, false, Some(all.clone()));
    }
    let names = |on: bool| all.iter().filter(|a| a.1 == on).map(|a| tidy::ALL[a.0].name).collect::<Vec<_>>().join(", ");
    let (off, on) = (names(false), names(true));
    f.note(&match (off.is_empty(), on.is_empty()) {
        _ if t.failed => "Not all of it could be changed. The switches show how it is now.".to_string(),
        (true, true) => "Everything can be turned on again: Meniscus remembers how it was, and puts it back when you uninstall it.".into(),
        (false, true) => format!("To be turned off: {off}."),
        (true, false) => format!("To be turned on: {on}."),
        _ => format!("To be turned off: {off}. To be turned on: {on}."),
    });
}

/// What there is to do about updates, and what came of it, in a row that stays where it is.
fn updates(pc: &mut Pc, f: &mut Form, c: &mut Config) {
    f.card("Updates", if c.updates { 3 } else { 2 });
    f.switch("Check for updates automatically", &mut c.updates);
    let (says, does) = match &pc.found {
        Found::Unknown => ("Check for updates".to_string(), "Check now"),
        Found::Newest => ("Meniscus is up to date".into(), "Check now"),
        Found::News(n) => (format!("Meniscus {} is out", n.version), "Update now"),
        Found::Wrong(why) => (why.words().into(), "Check now"),
    };
    let news = matches!(pc.found, Found::News(_));
    if f.button_that_says("Check for updates", &says, does, news, !pc.waits) {
        (pc.asks, pc.waits) = (Some(news), true);
    }
    if f.out("updates", c.updates) {
        f.switch("Install updates while I'm away", &mut c.updates_alone);
        f.full();
    }
    f.note(match &pc.found {
        Found::News(n) if !n.notes.is_empty() => &n.notes,
        _ if c.updates && c.updates_alone => "Every few hours it asks GitHub for a new version. It goes in once you have been away for 10 minutes with no window of Meniscus open.",
        _ if c.updates => "Every few hours it asks GitHub for a new version. Nothing is installed until you say so.",
        _ => "It asks GitHub for a new version only when you do.",
    });
}

/// The switch that makes Files, or Notepad, what Windows opens its kinds with.
fn default_switch(pc: &mut Pc, f: &mut Form, on: &mut bool, side: crate::defaults::Side) {
    use crate::defaults::Side;
    let (name, what) = match side {
        Side::Files => ("Open folders and archives in Files", "Folders, ZIPs and other archives"),
        Side::Notepad => ("Open text files in Notepad", "Text files"),
    };
    f.card("Default app", 1);
    if f.switch(name, on) && !pc.demo {
        if *on { crate::defaults::on(side) } else { crate::defaults::off(side) }
        pc.guarded = guarded();
    }
    let left = pc.guarded[side as usize].iter().map(|e| format!(".{e}")).collect::<Vec<_>>().join(", ");
    match (*on, left.is_empty()) {
        (false, _) => f.note(&format!("Turned on, {} open here from every program. After turning it off, Windows asks once which app to use for most kinds.", what.replacen("Folders", "folders", 1).replacen("Text", "text", 1))),
        (true, true) => f.note(&format!("{what} open here.")),
        (true, false) => f.note(&format!("{what} open here. You chose another program for {left} since. Turn this off and on again to take them back.")),
    }
}

/// What Windows still opens elsewhere, for each switch.
fn guarded() -> [Vec<&'static str>; 2] {
    crate::defaults::Side::ALL.map(crate::defaults::guarded)
}

struct Window {
    hwnd: HWND,
    settings: Settings,
    surface: Surface,
    forced: Option<bool>,
    last: Option<Instant>,
    /// The dock gives the next keys to this window.
    catches: bool,
    /// Tells of microphones that come and go, while their row is in sight.
    hears: Option<Option<crate::mic::Watch>>,
}

thread_local! {
    static WINDOW: RefCell<Option<Window>> = const { RefCell::new(None) };
}

fn with<R>(f: impl FnOnce(&mut Window) -> R) -> Option<R> {
    WINDOW.with(|w| w.try_borrow_mut().ok()?.as_mut().map(f))
}

/// The number of a page by its name.
pub fn page_of(name: &str) -> Option<usize> {
    TABS.iter().position(|t| t.2 == name)
}

pub fn run(forced: Option<bool>, page: Option<String>, dev: Option<Device>) -> Result<()> {
    // Asked for again before the first one had its window.
    let name = page.clone().unwrap_or_default();
    if config::show_settings(&name) || crate::files::standby::hand(&["--settings".into(), name]) {
        return Ok(());
    }
    // SAFETY: one window of this thread, its class, and its message loop.
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let instance = GetModuleHandleW(None)?;
        let class = WNDCLASSW {
            lpfnWndProc: Some(proc),
            hInstance: instance.into(),
            lpszClassName: w!("meniscus.Settings"),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            ..Default::default()
        };
        RegisterClassW(&class);
        let (m, scale) = crate::float::monitor();
        let (w, h) = ((980.0 * scale) as i32, (720.0 * scale) as i32);
        let (x, y) = (m.left + (m.right - m.left - w) / 2, m.top + (m.bottom - m.top - h) / 2);
        // A frame that is never drawn: with it Windows animates how it opens, shrinks and closes.
        let style = WS_OVERLAPPEDWINDOW;
        let hwnd = CreateWindowExW(WS_EX_NOREDIRECTIONBITMAP | WS_EX_LAYERED, class.lpszClassName, w!("Settings"), style, x, y, w, h, None, None, Some(instance.into()), None)?;
        crate::frame::dress(hwnd, forced.unwrap_or_else(style::dark));
        let dev = dev.map_or_else(Device::new, Ok)?;
        let size = (w.max(1) as u32, h.max(1) as u32);
        let surface = crate::frame::surface(&dev, hwnd, size, forced.unwrap_or_else(style::dark))?;
        let mut settings = Settings::new(&dev, size, scale, forced.unwrap_or_else(style::dark), false)?;
        settings.ui.still = !style::motion();
        if let Some(n) = page.and_then(|p| page_of(&p)) {
            settings.tab = TABS[n].3;
        }
        WINDOW.with(|slot| *slot.borrow_mut() = Some(Window { hwnd, settings, surface, forced, last: None, catches: false, hears: None }));
        let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER);
        with(Window::draw);
        crate::appear::open(hwnd);
        let _ = SetForegroundWindow(hwnd);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        WINDOW.with(|slot| slot.borrow_mut().take());
    }
    Ok(())
}

impl Window {
    fn again(&self) {
        // SAFETY: our own window.
        let _ = unsafe { InvalidateRect(Some(self.hwnd), None, false) };
    }

    fn draw(&mut self) {
        let now = Instant::now();
        let dt = self.last.map_or(1.0 / 120.0, |t| (now - t).as_secs_f32());
        let (moving, act) = self.settings.frame(dt).unwrap_or((false, None));
        let _ = self.settings.ui.board.show(&self.surface);
        if let Some(update) = self.settings.pc.asks.take() {
            update::by_hand(update, self.hwnd, ANSWER);
        }
        if let Some(what) = self.settings.pc.tidy.go.take() {
            let me = self.hwnd.0 as isize;
            std::thread::spawn(move || {
                // SAFETY: COM for the question of Windows, on a thread that ends with it.
                let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
                let done = tidy::turn(&what);
                // SAFETY: a post without pointers to a window that may be gone.
                let _ = unsafe { PostMessageW(Some(HWND(me as _)), TIDIED, WPARAM(usize::from(done)), LPARAM(0)) };
            });
        }
        if let Some(left) = self.settings.unsure_in() {
            // SAFETY: a timer of our own window.
            unsafe { SetTimer(Some(self.hwnd), UNSURE, left.as_millis() as u32 + 20, None) };
        }
        self.last = moving.then_some(now);
        // Only while its row is in sight.
        self.settings.pc.catching &= self.settings.tab == Tab::Replay;
        if (self.settings.tab == Tab::Replay) != self.hears.is_some() {
            let me = self.hwnd.0 as isize;
            self.hears = (self.settings.tab == Tab::Replay).then(|| {
                crate::mic::Watch::new(move || {
                    // SAFETY: a post without pointers to a window that may be gone.
                    let _ = unsafe { PostMessageW(Some(HWND(me as _)), HEARS, WPARAM(0), LPARAM(0)) };
                })
                .ok()
            });
        }
        if self.settings.pc.catching != self.catches {
            self.catches = self.settings.pc.catching;
            crate::keys::ask(self.hwnd, self.catches);
        }
        crate::lean::drew(moving);
        crate::blink::next(self.hwnd, CARET);
        if moving {
            self.again();
        } else {
            // SAFETY: a timer of our own window; each frame puts it off.
            unsafe { SetTimer(Some(self.hwnd), QUIET, 1500, None) };
        }
        if let Some(act) = act {
            let command = match act {
                Do::Min => SC_MINIMIZE,
                Do::Max if self.settings.maximized => SC_RESTORE,
                Do::Max => SC_MAXIMIZE,
                Do::Close => {
                    crate::frame::close(self.hwnd);
                    0
                }
            };
            if command != 0 {
                // SAFETY: a post to our own window: nothing runs inside this drawing.
                let _ = unsafe { PostMessageW(Some(self.hwnd), WM_SYSCOMMAND, WPARAM(command as usize), LPARAM(0)) };
            }
        }
        self.theme();
    }

    fn theme(&mut self) {
        let dark = self.forced.unwrap_or_else(style::dark);
        ui::ink::tint(self.settings.config.accent);
        if self.settings.ui.turn_to(Ink::page(dark)) {
            self.again();
        }
        crate::ground::lay(&self.settings.ui);
        crate::frame::rim(&self.surface, self.hwnd, self.settings.ui.dark());
        self.settings.ui.still = !style::motion();
    }

    fn pointer(&mut self, lparam: LPARAM, down: Option<bool>) {
        let scale = self.settings.ui.board.scale;
        let at = |v: isize| f32::from(v as i16) / scale;
        let to = Some(point(self.settings.ui.across(at(lparam.0)), at(lparam.0 >> 16)));
        let felt = down.is_some() || self.last.is_some() || self.settings.ui.stirs(to);
        let p = &mut self.settings.ui.pointer;
        p.at = to;
        if let Some(down) = down {
            p.down = down;
            if down { p.pressed = true } else { p.released = true }
        }
        if felt {
            self.again();
        }
    }
}

extern "system" fn proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if msg == config::changed() && msg != 0 {
        if config::only_glass(wparam) {
            with(|w| w.again());
            return LRESULT(0);
        }
        style::refresh();
        with(|w| {
            w.settings.reload();
            w.theme();
            w.again();
        });
        return LRESULT(0);
    }
    if crate::appear::tells(hwnd, msg, wparam) {
        return LRESULT(0);
    }
    // SAFETY: the usual calls of a window procedure on its own window.
    unsafe {
        match msg {
            ANSWER => {
                with(|w| {
                    w.settings.pc.waits = false;
                    w.settings.pc.found = update::found().unwrap_or_default();
                    w.again();
                });
            }
            config::SHOW => {
                with(|w| {
                    if let Some(t) = TABS.get(wparam.0) {
                        w.settings.menu.close();
                        w.settings.stop();
                        w.settings.tab = t.3;
                        (w.settings.goal, w.settings.scroll) = (None, 0.0);
                    }
                    w.again();
                });
            }
            // The whole window is ours to draw; a maximised one keeps inside its monitor.
            WM_NCCALCSIZE if wparam.0 != 0 => {
                if IsZoomed(hwnd).as_bool() {
                    let p = &mut *(lparam.0 as *mut NCCALCSIZE_PARAMS);
                    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
                    let _ = GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut info);
                    p.rgrc[0] = info.rcWork;
                }
                return LRESULT(0);
            }
            WM_NCHITTEST => {
                let mut p = POINT { x: i32::from(lparam.0 as i16), y: i32::from((lparam.0 >> 16) as i16) };
                let mut r = RECT::default();
                let _ = GetWindowRect(hwnd, &mut r);
                let edge = GetDpiForWindow(hwnd) as i32 * 7 / 96;
                if !IsZoomed(hwnd).as_bool() {
                    let side = |lo: i32, hi: i32, v: i32| if v < lo + edge { 0 } else if v >= hi - edge { 2 } else { 1 };
                    let at = match (side(r.top, r.bottom, p.y), side(r.left, r.right, p.x)) {
                        (0, 0) => HTTOPLEFT,
                        (0, 1) => HTTOP,
                        (0, 2) => HTTOPRIGHT,
                        (1, 0) => HTLEFT,
                        (1, 2) => HTRIGHT,
                        (2, 0) => HTBOTTOMLEFT,
                        (2, 1) => HTBOTTOM,
                        (2, 2) => HTBOTTOMRIGHT,
                        _ => HTCLIENT,
                    };
                    if at != HTCLIENT {
                        return LRESULT(at as isize);
                    }
                }
                let _ = ScreenToClient(hwnd, &mut p);
                let drags = with(|w| {
                    let s = w.settings.ui.board.scale;
                    w.settings.handle(w.settings.ui.across(p.x as f32 / s), p.y as f32 / s)
                });
                return LRESULT(if drags == Some(true) { HTCAPTION } else { HTCLIENT } as isize);
            }
            WM_NCACTIVATE => {
                with(|w| w.surface.awake(wparam.0 != 0));
                return crate::frame::activate(hwnd, wparam);
            }
            WM_GETMINMAXINFO => {
                let info = &mut *(lparam.0 as *mut MINMAXINFO);
                let s = GetDpiForWindow(hwnd).max(96) as f32 / 96.0;
                info.ptMinTrackSize = POINT { x: (MIN.0 * s) as i32, y: (MIN.1 * s) as i32 };
            }
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                BeginPaint(hwnd, &mut ps);
                let _ = EndPaint(hwnd, &ps);
                with(Window::draw);
            }
            WM_SIZE if wparam.0 != SIZE_MINIMIZED as usize => {
                with(|w| {
                    let size = ((lparam.0 & 0xffff).max(1) as u32, (lparam.0 >> 16 & 0xffff).max(1) as u32);
                    let scale = GetDpiForWindow(hwnd).max(96) as f32 / 96.0;
                    w.settings.maximized = wparam.0 == SIZE_MAXIMIZED as usize;
                    if w.surface.resize(size.0, size.1).and_then(|()| w.settings.ui.board.resize(size, scale)).is_ok() {
                        w.draw();
                    }
                });
            }
            WM_DPICHANGED => {
                let r = &*(lparam.0 as *const RECT);
                let _ = SetWindowPos(hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
            }
            // Back from Windows' own page, where something may have been handed over.
            WM_ACTIVATE => {
                with(|w| {
                    if wparam.0 & 0xffff != 0 {
                        w.settings.pc.guarded = guarded();
                        // Its page looks for them again.
                        w.settings.pc.mics = None;
                    } else {
                        w.settings.pc.catching = false;
                    }
                    w.again();
                });
                return DefWindowProcW(hwnd, msg, wparam, lparam);
            }
            WM_SETTINGCHANGE => {
                style::refresh();
                with(|w| {
                    w.theme();
                    w.again();
                });
            }
            WM_MOUSEMOVE => {
                let mut track = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
                let _ = TrackMouseEvent(&mut track);
                with(|w| w.pointer(lparam, None));
            }
            WM_MOUSELEAVE => {
                with(|w| {
                    w.settings.ui.pointer.at = None;
                    w.again();
                });
            }
            WM_LBUTTONDOWN => {
                SetCapture(hwnd);
                with(|w| w.pointer(lparam, Some(true)));
            }
            WM_LBUTTONUP => {
                let _ = ReleaseCapture();
                with(|w| w.pointer(lparam, Some(false)));
            }
            WM_MOUSEWHEEL => {
                with(|w| {
                    w.settings.wheel(f32::from((wparam.0 >> 16) as i16) / 120.0);
                    w.again();
                });
            }
            HEARS => {
                // Several at once are told of one by one: the last look counts.
                let mut m = MSG::default();
                while PeekMessageW(&mut m, Some(hwnd), HEARS, HEARS, PM_REMOVE).as_bool() {}
                with(|w| {
                    w.settings.mics_changed();
                    w.again();
                });
            }
            TIDIED => {
                with(|w| {
                    let t = &mut w.settings.pc.tidy;
                    t.read();
                    // What the user refused is still to be done.
                    let left = !t.changes().is_empty();
                    (t.busy, t.failed) = (false, wparam.0 == 0);
                    if !left {
                        t.wants = Default::default();
                    }
                    w.again();
                });
            }
            crate::keys::WM_CAUGHT => {
                with(|w| {
                    w.settings.caught(wparam.0 as u32);
                    w.again();
                });
            }
            // Without the dock they come here by themselves.
            WM_KEYDOWN | WM_SYSKEYDOWN | WM_KEYUP | WM_SYSKEYUP | WM_CHAR | WM_SYSCHAR if with(|w| w.settings.pc.catching) == Some(true) => {
                let k = VIRTUAL_KEY(wparam.0 as u16);
                if matches!(msg, WM_KEYDOWN | WM_SYSKEYDOWN | WM_KEYUP | WM_SYSKEYUP) && crate::chord::only_held(k) {
                    // Held on, it says so again and again.
                    if !matches!(msg, WM_KEYDOWN | WM_SYSKEYDOWN) || lparam.0 & 1 << 30 == 0 {
                        with(|w| {
                            w.settings.holds(crate::chord::of(VIRTUAL_KEY(0), held(VK_CONTROL), held(VK_MENU), held(VK_SHIFT), held(VK_LWIN) || held(VK_RWIN)), matches!(msg, WM_KEYDOWN | WM_SYSKEYDOWN));
                            w.again();
                        });
                    }
                } else if matches!(msg, WM_KEYDOWN | WM_SYSKEYDOWN) {
                    with(|w| {
                        w.settings.caught(crate::chord::of(k, held(VK_CONTROL), held(VK_MENU), held(VK_SHIFT), held(VK_LWIN) || held(VK_RWIN)));
                        w.again();
                    });
                }
            }
            WM_KEYDOWN => {
                let k = VIRTUAL_KEY(wparam.0 as u16);
                let took = with(|w| {
                    let took = w.settings.key(k);
                    w.again();
                    took
                });
                if took != Some(true) && k == VK_ESCAPE {
                    let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                }
            }
            WM_CHAR => {
                with(|w| {
                    if let Some(c) = crate::field::letter(wparam.0) {
                        w.settings.typed(c);
                    }
                    w.again();
                });
            }
            WM_TIMER if wparam.0 == QUIET => {
                let _ = KillTimer(Some(hwnd), QUIET);
                with(|w| {
                    if w.last.is_none() {
                        w.settings.ui.rest();
                    }
                });
            }
            WM_TIMER if wparam.0 == UNSURE => {
                let _ = KillTimer(Some(hwnd), UNSURE);
                with(|w| w.again());
            }
            WM_TIMER if wparam.0 == CARET => {
                let _ = KillTimer(Some(hwnd), CARET);
                with(|w| {
                    w.again();
                });
            }
            WM_DESTROY => PostQuitMessage(0),
            WM_ERASEBKGND => return LRESULT(1),
            _ => return DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
    LRESULT(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_is_reset_and_what_was_gathered_stays() {
        let kept = Config { pins: Some(vec!["a".into()]), places: Some(vec!["b".into()]), recent: vec!["c".into()], ..Config::default() };
        let mut c = Config { left: true, hides: true, hide_after: 3, dates: 2, thousand: true, paste: false, ..kept.clone() };
        let mut look = style::Look::default();
        // One page leaves the others alone.
        Tab::Dock.back(&mut c, &mut look);
        assert_eq!(c, Config { dates: 2, thousand: true, paste: false, ..kept.clone() });
        for t in &TABS {
            t.3.back(&mut c, &mut look);
        }
        assert_eq!(c, kept);
    }

    /// Whatever a switch brings or takes rolls in and out: at no frame does the page jump.
    #[test]
    fn a_page_never_snaps_when_a_switch_changes_it() {
        let mut s = Settings::new(&Device::new().unwrap(), (980, 720), 1.0, true, true).unwrap();
        s.ui.still = false;
        type Set = fn(&mut Config, bool);
        let all: [(Tab, Set); 9] = [
            (Tab::Tasks, |c, on| c.tasks = on),
            (Tab::Snip, |c, on| c.snip = on),
            (Tab::Replay, |c, on| c.replay = on),
            (Tab::Replay, |c, on| c.replay_mic = on),
            (Tab::Toasts, |c, on| c.toasts = on),
            (Tab::Clipboard, |c, on| c.paste = on),
            (Tab::Dock, |c, on| c.hides = on),
            (Tab::About, |c, on| c.updates = on),
            (Tab::About, |c, on| c.updates_alone = on),
        ];
        let still = |s: &mut Settings| while s.frame(1.0 / 60.0).unwrap().0 {};
        s.shows(|c| c.replay = true);
        for (n, (tab, set)) in all.into_iter().enumerate() {
            s.tab = tab;
            s.shows(|c| set(c, false));
            still(&mut s);
            for on in [true, false] {
                s.shows(|c| set(c, on));
                let under = |s: &Settings| under_tab(&s.parts[tab as usize], usize::MAX);
                let mut seen = vec![(s.tall, under(&s))];
                while s.frame(1.0 / 240.0).unwrap().0 {
                    seen.push((s.tall, under(&s)));
                }
                let far = |of: fn(&(f32, f32)) -> f32| {
                    let step = seen.windows(2).map(|w| (of(&w[1]) - of(&w[0])).abs()).fold(0.0, f32::max);
                    (step, (of(&seen[seen.len() - 1]) - of(&seen[0])).abs())
                };
                for (step, way) in [far(|s| s.0), far(|s| s.1)] {
                    assert!(step <= 0.06 * way + 1.0, "{n} {on}: {step} of {way} in one frame");
                }
            }
        }
    }

    /// Clicking the close button closes the window instead of flipping a switch scrolled behind it.
    #[test]
    fn the_window_buttons_are_not_stolen_by_a_scrolled_row() {
        let mut s = Settings::new(&Device::new().unwrap(), (980, 720), 1.0, true, true).unwrap();
        s.ui.still = true;
        s.tab = Tab::Controls;
        s.frame(1.0 / 60.0).unwrap();
        let corner = s.parts[Tab::Controls as usize].iter().find(|p| p.0 == "Beside the clock").unwrap().1;
        s.scroll = corner + 30.0 + ROW * 3.0;
        s.frame(1.0 / 60.0).unwrap();
        let before = s.config.corner;
        let close = point(980.0 - 16.0 - 22.0, 40.0);
        s.ui.pointer = ui::touch::Pointer { at: Some(close), down: true, pressed: true, ..Default::default() };
        let (_, act1) = s.frame(1.0 / 60.0).unwrap();
        s.ui.pointer = ui::touch::Pointer { at: Some(close), down: false, released: true, ..Default::default() };
        let (_, act2) = s.frame(1.0 / 60.0).unwrap();
        assert!(act1.is_none());
        assert!(act2 == Some(Do::Close));
        assert_eq!(s.config.corner, before, "nothing behind the button may flip");
    }

    /// Opening the Language dropdown, closing it, and scrolling right away leaves no ghost button pill at the old Y.
    #[test]
    fn scrolling_while_a_dropdown_closes_leaves_no_ghost_button() {
        let dev = Device::new().unwrap();
        let mut s = Settings::new(&dev, (980, 720), 1.0, true, true).unwrap();
        s.ui.still = false;
        s.tab = Tab::General;
        let settle = |s: &mut Settings| {
            for _ in 0..180 {
                if !s.frame(1.0 / 60.0).unwrap().0 {
                    break;
                }
            }
        };
        settle(&mut s);
        let lang_id = id(("set", Tab::General as u8, "Language"));
        let lang_y = s.parts[Tab::General as usize].iter().find(|p| p.0 == "System").unwrap().1 + (NAV + 48.0) - s.scroll + 30.0 + ROW / 2.0;
        let lang = point(850.0, lang_y);
        // Open the Language dropdown.
        s.ui.pointer = ui::touch::Pointer { at: Some(lang), down: true, pressed: true, ..Default::default() };
        s.frame(1.0 / 60.0).unwrap();
        s.ui.pointer = ui::touch::Pointer { at: Some(lang), down: false, released: true, ..Default::default() };
        s.frame(1.0 / 60.0).unwrap();
        assert!(s.menu.is_open(), "Language dropdown should open");
        let old_button = s.ui.stands(Some(lang_id), Rect::default()).unwrap();
        settle(&mut s);
        // Dismiss it by clicking outside, then immediately scroll down so Language moves to the top.
        let outside = point(340.0, 200.0);
        s.ui.pointer = ui::touch::Pointer { at: Some(outside), down: true, pressed: true, ..Default::default() };
        s.frame(1.0 / 60.0).unwrap();
        s.ui.pointer = ui::touch::Pointer { at: Some(outside), down: false, released: true, ..Default::default() };
        assert!(!s.menu.is_open() && s.menu.shown());
        s.wheel(-0.8);
        let mut saw_moved = false;
        let mut late_frame_pixels = None;
        for n in 0..120 {
            s.frame(1.0 / 60.0).unwrap();
            if n == 28 {
                // Late in the closing morph, after Language has scrolled far above old_button.
                assert!(s.menu.shown(), "dropdown should still be finishing its closing animation at frame 28");
                late_frame_pixels = Some(s.ui.board.read().unwrap());
            }
            if let Some((at, visible)) = s.ui.stands_now(Some(lang_id), old_button)
                && visible
                && (at.y - old_button.y).abs() > 60.0
            {
                saw_moved = true;
            }
            if !s.menu.shown() {
                break;
            }
        }
        assert!(saw_moved, "closing dropdown must stay bound to the scrolled Language button");
        assert!(!s.menu.shown());
        settle(&mut s);
        // Compare the old button region at frame 28 against the settled scrolled page: no ghost pill may appear there.
        let settled = s.ui.board.read().unwrap();
        let late = late_frame_pixels.unwrap();
        let max_bright_diff = |r: Rect| {
            let mut worst = 0i32;
            for y in (r.y as usize)..(r.bottom() as usize) {
                for x in (r.x as usize)..(r.right() as usize) {
                    let i = (y * 980 + x) * 4;
                    let luma = |buf: &[u8]| (i32::from(buf[i]) + i32::from(buf[i + 1]) + i32::from(buf[i + 2])) / 3;
                    worst = worst.max((luma(&late) - luma(&settled)).abs());
                }
            }
            worst
        };
        let diff = max_bright_diff(old_button);
        assert!(diff < 24, "stale ghost pill pixels detected at old button rect {old_button:?}: max luma diff {diff}");

        // Now scroll all the way down while closing so Language slides behind the Look header and window buttons.
        s.scroll = 0.0;
        settle(&mut s);
        s.ui.pointer = ui::touch::Pointer { at: Some(lang), down: true, pressed: true, ..Default::default() };
        s.frame(1.0 / 60.0).unwrap();
        s.ui.pointer = ui::touch::Pointer { at: Some(lang), down: false, released: true, ..Default::default() };
        s.frame(1.0 / 60.0).unwrap();
        assert!(s.menu.is_open());
        settle(&mut s);
        s.ui.pointer = ui::touch::Pointer { at: Some(outside), down: true, pressed: true, ..Default::default() };
        s.frame(1.0 / 60.0).unwrap();
        s.ui.pointer = ui::touch::Pointer { at: Some(outside), down: false, released: true, ..Default::default() };
        assert!(!s.menu.is_open() && s.menu.shown());
        s.wheel(-6.0);
        let mut late_header = None;
        for n in 0..120 {
            s.frame(1.0 / 60.0).unwrap();
            if n == 28 && s.menu.shown() {
                late_header = Some(s.ui.board.read().unwrap());
            }
            if !s.menu.shown() {
                break;
            }
        }
        assert!(!s.menu.shown());
        settle(&mut s);
        if let Some(late) = late_header {
            let settled = s.ui.board.read().unwrap();
            let diff_in = |r: Rect| {
                let mut worst = 0i32;
                for y in (r.y as usize)..(r.bottom() as usize) {
                    for x in (r.x as usize)..(r.right() as usize) {
                        let i = (y * 980 + x) * 4;
                        let luma = |buf: &[u8]| (i32::from(buf[i]) + i32::from(buf[i + 1]) + i32::from(buf[i + 2])) / 3;
                        worst = worst.max((luma(&late) - luma(&settled)).abs());
                    }
                }
                worst
            };
            let old_diff = diff_in(old_button);
            let win_btns = Rect::new(980.0 - 16.0 - 132.0, 18.0, 132.0, 44.0);
            let btn_diff = diff_in(win_btns);
            assert!(old_diff < 24 && btn_diff < 24, "ghost pill over old spot ({old_diff}) or window buttons ({btn_diff})");
        }
    }
}
