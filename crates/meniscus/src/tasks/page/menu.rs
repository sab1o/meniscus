//! What can be done with the chosen row: its menu, the question before what cannot be undone, the
//! panel of a process's processors, and the sentence that says what went wrong.

use super::*;
use ui::alert::Tone;
use crate::tasks::quit::{self, Part};
use crate::tasks::services::{self, Verb};
use crate::tasks::users;

/// What a menu is about.
#[derive(Clone, PartialEq)]
pub enum Of {
    Proc(Key),
    Service(String),
    Columns,
    ProcColumns,
    ServiceColumns,
    Options,
}

pub struct Menu {
    of: Of,
    /// Held back to save power; its priority; its services.
    saves: bool,
    class: u32,
    service: Option<String>,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Pick {
    End,
    Tree,
    SwitchTo,
    Shrink,
    Details,
    GoService,
    Show,
    Search,
    About,
    Path,
    Copy,
    Priority,
    Class(u32),
    Affinity,
    Save,
    Restart,
    Column(u8),
    ProcColumn(u8),
    ServiceColumn(u8),
    ResetColumns,
    Start,
    Stop,
    Again,
    Windows,
    OnTop,
    StartOn,
    StartAt(usize),
    Speed,
    SpeedAt(usize),
    Tray,
    Chain,
    Dump,
}

/// What is asked before it is done.
pub enum Asked {
    End(Vec<Proc>),
    Priority(Key, u32),
    Service(Verb, String),
    Session(users::Verb, u32),
}

/// The toggles of the processors a process may use.
pub struct Affinity {
    pub(super) key: Key,
    pub(super) name: String,
    /// All there are, and those chosen.
    pub(super) all: u64,
    pub(super) chosen: u64,
    pub(super) from: Rect,
    pub open: bool,
}

/// A sentence that goes by itself; with what was refused, a button to do it with rights.
pub struct Said {
    pub words: String,
    pub since: Instant,
    pub admin: Option<Admin>,
}

/// What the menu calls starting it again, where that can be done: apps of the user's own, and the
/// shell of Windows.
pub fn restarts(p: &Proc) -> Option<&'static str> {
    if procs::is_shell(&p.known) {
        return Some("Restart Windows Explorer");
    }
    // A Store app is not started by its file, and ourselves would end before we start.
    let can = p.window && !p.known.path.is_empty() && !procs::is_ours(&p.known.path) && !procs::windows_own(&p.known) && !p.known.path.contains(r"\WindowsApps\");
    can.then_some("Restart")
}

/// What lies behind a row that has more.
fn behind(pick: Pick, options: Options, class: u32) -> Option<List<'static, Pick>> {
    let rows = List::default();
    Some(match pick {
        Pick::StartOn => rows.and(TABS.iter().enumerate().map(|(i, t)| choice(t.1, options.start == i, Pick::StartAt(i)))),
        Pick::Speed => rows.and(SPEEDS.iter().enumerate().map(|(i, s)| choice(s.0, options.speed == i, Pick::SpeedAt(i)))),
        Pick::Priority => rows.and(procs::PRIORITIES.iter().map(|(name, c)| choice(*name, class == *c, Pick::Class(*c)))),
        _ => return None,
    })
}

/// Asked before what is Windows' own is ended.
fn question(ui: &Ui, from: Rect, title: String, about: &str, yes: &'static str) -> Alert<bool> {
    Alert::new(ui, from, title, about, [("Cancel", Tone::Cancel, false), (yes, Tone::Red, true)])
}

impl Page {
    pub fn say(&mut self, words: &str) {
        self.said = Some(Said { words: words.into(), since: Instant::now(), admin: None });
    }

    /// It was refused: offered again with rights.
    pub fn needs(&mut self, what: Admin) {
        self.said = Some(Said { words: procs::NEEDS_ADMIN.into(), since: Instant::now(), admin: Some(what) });
    }

    /// How long until what was said goes.
    pub fn due(&self) -> Option<f32> {
        let s = self.said.as_ref()?;
        Some(lasts(s) - s.since.elapsed().as_secs_f32()).filter(|t| *t > 0.0)
    }

    pub(super) fn ask(&mut self, what: Asked, from: Rect, title: String, about: &str, yes: &'static str) {
        self.asked = Some(what);
        self.alert = Some(question(&self.ui, from, title, about, yes));
    }

    pub(super) fn answered(&mut self, yes: bool) {
        let Some(asked) = self.asked.take().filter(|_| yes) else { return };
        let act = match asked {
            Asked::End(all) => Admin::End(all.iter().map(Proc::key).collect()),
            Asked::Priority(key, class) => Admin::Priority(key, class),
            Asked::Service(verb, name) => Admin::Service(verb, name),
            Asked::Session(verb, id) => Admin::Session(verb, id),
        };
        self.act.push(Do::Act(act));
    }

    /// Ends what was chosen: at once, or after a question where it is Windows' own.
    pub(super) fn end(&mut self, what: (Key, bool), tree: bool, from: Rect) {
        let mut targets = self.of(what);
        // Several chosen in the table: all of them.
        let several = !tree && self.picked.len() > 1 && self.picked.contains(&what.0);
        if several {
            targets = (0..self.all.len()).filter(|&i| self.picked.contains(&self.all[i].key())).collect();
        }
        if tree && let Some(&first) = targets.first() {
            targets = procs::tree(&self.all, first);
        }
        let targets: Vec<Proc> = targets.iter().map(|&i| self.all[i].clone()).collect();
        let Some(first) = targets.first().cloned() else { return };
        let mut ours: Vec<Proc> = targets.into_iter().filter(|p| !procs::never(p.pid, &p.known)).collect();
        // Ourselves last, or the rest would be left running.
        ours.sort_by_key(|p| p.pid == std::process::id());
        if ours.is_empty() {
            self.say(procs::NEEDED);
        } else if ours.iter().any(|p| quit::part(p) == Part::Watchdog) {
            self.quit(ours, from);
        } else if several {
            let title = format!("End {} processes?", ours.len());
            self.ask(Asked::End(ours), from, title, "What they have not saved is lost.", "End");
        } else if ours.iter().any(|p| procs::windows_own(&p.known)) {
            let title = format!("End {}?", first.known.name());
            self.ask(Asked::End(ours), from, title, "It is part of Windows. Ending it can lose work or make the PC unsteady.", "End");
        } else {
            self.act.push(Do::Act(Admin::End(ours.iter().map(Proc::key).collect())));
        }
    }

    /// The same where our own watchdog is among them, which is the end of Meniscus. The dock goes with
    /// it: alone it would only have another one started.
    fn quit(&mut self, mut all: Vec<Proc>, from: Rect) {
        let dock = |p: &&Proc| quit::part(p) == Part::Dock && !all.iter().any(|o| o.key() == p.key());
        let docks: Vec<Proc> = self.all.iter().filter(dock).cloned().collect();
        all.splice(0..0, docks);
        let (title, first) = if all.iter().all(|p| procs::is_ours(&p.known.path)) { ("Quit Meniscus?".to_string(), "") } else { (format!("End {} processes?", all.len()), "Meniscus is one of them. ") };
        let about = format!("{first}The dock, launcher and desktop will close. The Windows taskbar will return. Open Meniscus from Start to bring it back. Unsaved changes in the selected apps will be lost.");
        self.ask(Asked::End(all), from, title, &about, "Quit");
    }

    /// Stops or restarts a service; those that need it are named first.
    pub(super) fn service(&mut self, verb: Verb, name: String, from: Rect) {
        let about = match services::dependents(&name) {
            _ if verb == Verb::Start => None,
            Some(needing) => (!needing.is_empty()).then(|| format!("These stop with it: {}.", needing.join(", "))),
            None => Some("Any service that needs it stops with it.".to_string()),
        };
        let Some(about) = about else {
            self.act.push(Do::Act(Admin::Service(verb, name)));
            return;
        };
        let yes = if verb == Verb::Stop { "Stop" } else { "Restart" };
        self.ask(Asked::Service(verb, name.clone()), from, format!("{yes} {name}?"), &about, yes);
    }

    /// `from`: the button it hangs from, or nothing but the place that was clicked.
    pub(super) fn open_menu(&mut self, of: Of, from: Rect) {
        let (saves, class, service) = match &of {
            Of::Proc(key) => (procs::saves(*key), procs::priority(*key).unwrap_or(0), services::of_pid(key.0).into_iter().next()),
            _ => (false, 0, None),
        };
        let m = Menu { of, saves, class, service };
        self.popup.open(&self.ui, from, self.entries(&m), 214.0);
        self.menu = Some(m);
    }

    /// The same where the pointer asked for it.
    pub(super) fn ask_menu(&mut self, of: Of, at: Point) {
        self.open_menu(of, Rect::around(at, 14.0, 14.0));
    }

    /// The menu's rows as they are now, and how it moves: before the frame begins.
    pub(super) fn step_menu(&mut self) {
        if let Some(m) = self.menu.as_ref().filter(|_| self.popup.is_open()) {
            self.popup.set(self.entries(m));
        }
        let (options, class) = (self.options, self.menu.as_ref().map_or(0, |m| m.class));
        self.popup.step(&mut self.ui, &|p| behind(p, options, class));
    }

    /// The keys of the open menu. True where it took one.
    pub(super) fn menu_key(&mut self, k: VIRTUAL_KEY) -> bool {
        let (options, class) = (self.options, self.menu.as_ref().map_or(0, |m| m.class));
        self.popup.key(&self.ui, k, &|p| behind(p, options, class))
    }

    /// The rows of the menu as it is now.
    fn entries(&self, m: &Menu) -> List<'static, Pick> {
        match &m.of {
            Of::Options => {
                let o = self.options;
                List::new([])
                    .and([choice("Always on top", o.top, Pick::OnTop), choice("Meter in the tray", o.tray, Pick::Tray)])
                    .and([act(Icon::Grid, "Start on", Pick::StartOn).more(), act(Icon::Refresh, "Update speed", Pick::Speed).more()])
            }
            Of::Columns => List::new([])
                .and(details::OPTIONAL.iter().enumerate().map(|(i, c)| choice(c.name(), self.columns & 1 << i != 0, Pick::Column(i as u8))))
                .and([act(Icon::Refresh, "Reset columns", Pick::ResetColumns)]),
            Of::ProcColumns => List::new([])
                .and(pcols::ALL.iter().map(|c| choice(c.name(), pcols::has(self.proc_layout.mask, *c), Pick::ProcColumn(*c as u8))))
                .and([act(Icon::Refresh, "Reset columns", Pick::ResetColumns)]),
            Of::ServiceColumns => List::new([])
                .and(["Status", "PID", "Starts"].iter().enumerate().map(|(i, n)| choice(*n, self.service_cols & 1 << i != 0, Pick::ServiceColumn(i as u8))))
                .and([act(Icon::Refresh, "Reset columns", Pick::ResetColumns)]),
            Of::Service(name) => {
                let s = self.services.iter().flatten().find(|s| s.name == *name);
                let (running, has_pid) = s.map_or((false, false), |s| (s.running(), s.pid != 0));
                List::new([])
                    .and([act(Icon::Play, "Start", Pick::Start).on(!running), act(Icon::Pause, "Stop", Pick::Stop).on(running), act(Icon::Refresh, "Restart", Pick::Again).on(running)])
                    .and([act(Icon::List, "Go to details", Pick::Details).on(has_pid), act(Icon::Open, "Open Windows' services", Pick::Windows), act(Icon::Clipboard, "Copy name", Pick::Copy)])
            }
            Of::Proc(key) => self.process_entries(m, *key),
        }
    }

    fn process_entries(&self, m: &Menu, key: Key) -> List<'static, Pick> {
        let p = self.all.iter().find(|p| p.key() == key);
        let path = p.is_some_and(|p| !p.known.path.is_empty());
        let window = p.is_some_and(|p| p.window);
        let details = self.tab == Tab::Details;
        if details && self.picked.len() > 1 && self.picked.contains(&key) {
            // What can be done with several at once.
            return List::new([]).and([act(Icon::Close, "End tasks", Pick::End).keys("Del").red(true)]).and([act(Icon::Clipboard, "Copy", Pick::Copy)]);
        }
        let hung = p.is_some_and(|p| p.hung && p.window);
        let mut rows = List::new([]).and([act(Icon::Close, "End task", Pick::End).keys("Del").red(true), act(Icon::Power, "End process tree", Pick::Tree).red(true)]);
        if window && !details {
            rows = rows.and([act(Icon::Reveal, "Switch to", Pick::SwitchTo), act(Icon::Min, "Minimize", Pick::Shrink)]);
        }
        let mut how = Vec::new();
        if details {
            how.push(act(Icon::Rail, "Priority", Pick::Priority).more());
            how.push(act(Icon::Grid, "Choose threads", Pick::Affinity));
        }
        how.push(act(Icon::Moon, if m.saves { "Efficiency mode off" } else { "Efficiency mode on" }, Pick::Save));
        how.extend(p.and_then(restarts).map(|words| act(Icon::Refresh, words, Pick::Restart)));
        let go = if details { m.service.as_ref().map(|_| act(Icon::Gear, "Go to service", Pick::GoService)) } else { Some(act(Icon::List, "Go to details", Pick::Details)) };
        let look = hung.then(|| act(Icon::Search, "Analyze wait chain", Pick::Chain));
        rows.and(how).and(look.into_iter().chain([act(Icon::Folder, "Create dump file", Pick::Dump)])).and(go.into_iter().chain([
            act(Icon::Folder, "Open file location", Pick::Show).on(path),
            act(Icon::Globe, "Search online", Pick::Search),
            act(Icon::Gear, "Properties", Pick::About).on(path),
            act(Icon::Clipboard, "Copy", Pick::Copy),
            act(Icon::Link, "Copy path", Pick::Path).on(path),
        ]))
    }

    fn pick(&mut self, pick: Pick, of: Of, from: Rect) {
        match of {
            Of::Options => match pick {
                Pick::OnTop | Pick::Tray | Pick::StartAt(_) | Pick::SpeedAt(_) => {
                    let o = &mut self.options;
                    match pick {
                        Pick::OnTop => o.top = !o.top,
                        Pick::StartAt(i) => o.start = i,
                        Pick::SpeedAt(i) => o.speed = i,
                        _ => o.tray = !o.tray,
                    }
                    self.act.push(Do::Options(self.options));
                }
                _ => {}
            },
            Of::Columns => match pick {
                Pick::Column(i) => {
                    self.columns ^= 1 << i;
                    self.act.push(Do::Columns(self.columns));
                }
                Pick::ResetColumns => {
                    self.columns = details::SHOWN;
                    self.widths = [0; COLS];
                    self.act.push(Do::Columns(self.columns));
                    self.act.push(Do::Widths(self.widths));
                }
                _ => {}
            },
            Of::ProcColumns => match pick {
                Pick::ProcColumn(i) => {
                    self.proc_layout.mask ^= 1 << i;
                    self.act.push(Do::ProcLayout(self.proc_layout.clone()));
                }
                Pick::ResetColumns => {
                    self.proc_layout = ProcLayout::default();
                    self.act.push(Do::ProcLayout(self.proc_layout.clone()));
                }
                _ => {}
            },
            Of::ServiceColumns => match pick {
                Pick::ServiceColumn(i) => {
                    self.service_cols ^= 1 << i;
                    self.act.push(Do::ServiceCols(self.service_cols));
                }
                Pick::ResetColumns => {
                    self.service_cols = 0b111;
                    self.act.push(Do::ServiceCols(self.service_cols));
                }
                _ => {}
            },
            Of::Service(name) => self.service_pick(pick, name, from),
            Of::Proc(key) => self.process_pick(pick, key, from),
        }
    }

    fn service_pick(&mut self, pick: Pick, name: String, from: Rect) {
        let pid = self.services.iter().flatten().find(|s| s.name == name).map_or(0, |s| s.pid);
        match pick {
            Pick::Start => self.service(Verb::Start, name, from),
            Pick::Stop => self.service(Verb::Stop, name, from),
            Pick::Again => self.service(Verb::Restart, name, from),
            Pick::Details => self.go_to(pid),
            Pick::Windows => self.act.push(Do::Open("services.msc")),
            Pick::Copy => self.copy(name),
            _ => {}
        }
    }

    fn process_pick(&mut self, pick: Pick, key: Key, from: Rect) {
        let whole = self.chosen.is_some_and(|c| c.0 == key && c.1);
        let Some(p) = self.all.iter().find(|p| p.key() == key).cloned() else { return };
        match pick {
            Pick::End => self.end((key, whole), false, from),
            Pick::Tree => self.end((key, false), true, from),
            Pick::SwitchTo => self.act.push(Do::Raise(p.hwnd)),
            Pick::Shrink => self.act.push(Do::Shrink(p.hwnd)),
            Pick::Details => self.go_to(p.pid),
            Pick::GoService => {
                let service = services::of_pid(p.pid).into_iter().next();
                self.show(Tab::Services);
                self.service_chosen = service;
                self.reveal = true;
            }
            Pick::Show => self.act.push(Do::Reveal(p.known.path.clone())),
            Pick::Search => self.act.push(Do::Search(p.known.exe.clone())),
            Pick::About => self.act.push(Do::About(p.known.path.clone())),
            Pick::Path => self.copy(p.known.path.clone()),
            Pick::Copy => {
                let several = self.picked.len() > 1 && self.picked.contains(&key);
                let line = |p: &Proc| format!("{}\t{}\t{}\t{}", p.known.name(), p.pid, size(p.mem as f64), p.known.path);
                let lines: Vec<String> = self.all.iter().filter(|x| if several { self.picked.contains(&x.key()) } else { x.key() == key }).map(line).collect();
                self.copy(lines.join("\r\n"));
            }
            Pick::Chain => self.act.push(Do::Chain(p.hwnd, p.known.name().into(), self.all.clone())),
            Pick::Dump => {
                self.say("Writing the dump\u{2026}");
                self.act.push(Do::Dump(p));
            }
            Pick::Class(class) if class == procs::PRIORITIES[0].1 => {
                let title = format!("Run {} in real time?", p.known.name());
                self.ask(Asked::Priority(key, class), from, title, "It can make the PC stop answering, mouse and keys too.", "Real time");
            }
            Pick::Class(class) => self.act.push(Do::Act(Admin::Priority(key, class))),
            Pick::Affinity => {
                if let Some((own, all)) = procs::affinity(key) {
                    self.affinity = Some(Affinity { key, name: p.known.name().into(), all, chosen: own, from, open: true });
                    self.ui.put(id("affinity"), 0, 0.0);
                } else {
                    self.say(procs::NEEDS_ADMIN);
                }
            }
            Pick::Save => {
                let on = !procs::saves(key);
                p.known.saves.store(on, std::sync::atomic::Ordering::Relaxed);
                self.act.push(Do::Act(Admin::Efficiency(key, on)));
            }
            Pick::Restart => {
                let targets = self.of((key, whole)).into_iter().map(|i| self.all[i].clone()).collect();
                self.act.push(Do::Restart(targets, p.known.path.clone()));
            }
            _ => {}
        }
    }

    fn copy(&mut self, words: String) {
        self.act.push(Do::Copy(words));
        self.say("Copied");
    }

    /// The details of this process, chosen and in sight.
    pub(super) fn go_to(&mut self, pid: u32) {
        let key = self.all.iter().find(|p| p.pid == pid).map(Proc::key);
        self.search.say("");
        self.show(Tab::Details);
        self.chosen = key.map(|k| (k, false));
        self.lay();
        self.reveal = true;
    }

    pub(super) fn draw_menu(&mut self) {
        let (options, class) = (self.options, self.menu.as_ref().map_or(0, |m| m.class));
        let Some(pick) = self.popup.draw(&self.ui, &|p| behind(p, options, class)) else { return };
        let from = self.popup.place().unwrap_or_default();
        // Of several to choose from, one after the other can be.
        if !matches!(pick, Pick::Column(_) | Pick::ProcColumn(_) | Pick::ServiceColumn(_)) {
            self.popup.close();
        }
        if let Some(of) = self.menu.as_ref().map(|m| m.of.clone()) {
            self.pick(pick, of, from);
        }
        self.ui.go_on(true);
    }

    /// A toggle for each processor. The last one cannot be taken away.
    pub(super) fn draw_affinity(&mut self, b: Rect) {
        let Some(a) = &mut self.affinity else { return };
        let ui = &self.ui;
        let k = ui.spring_from(id("affinity"), 0, 0.0, if a.open { 1.0 } else { 0.0 }, if a.open { 0.34 } else { 0.2 }, if a.open { 0.84 } else { 1.0 }).clamp(0.0, 1.0);
        if !a.open && k < 0.02 {
            self.affinity = None;
            return;
        }
        ui.paint.plate(b, 0.0, [0.0, 0.0, 0.0, if ui.dark() { 0.48 } else { 0.22 } * k]);
        let all: Vec<u32> = (0..64).filter(|i| a.all & 1 << i != 0).collect();
        let across = all.len().clamp(4, 8);
        let lines = all.len().div_ceil(across);
        let (w, h) = (across as f32 * 48.0 + 40.0, 74.0 + lines as f32 * 42.0 + 70.0);
        let full = Rect::around(point(b.w / 2.0, b.h / 2.0), w.max(300.0), h);
        let from = if a.from.w > 0.0 { a.from } else { full.grown(-14.0) };
        let mix = |x: f32, y: f32| x + (y - x) * k;
        let (x, y) = (mix(from.x, full.x), mix(from.y, full.y));
        let r = Rect::new(x, y, mix(from.right(), full.right()) - x, mix(from.bottom(), full.bottom()) - y);
        let round = 30.0_f32.min(r.shorter() / 2.0);
        let _ = ui.board.pane(&Pane { look: Recipe::panel(ui.tone()), opacity: (k * 1.6).min(1.0), ..Pane::new(r, round, ui.tone()) });
        let (mut toggled, mut done) = (None, None);
        ui.paint.rounded(r, round, ((k - 0.55) / 0.45).clamp(0.0, 1.0), || {
            let c = full.shifted(r.center().x - full.center().x, r.center().y - full.center().y);
            ui.paint.text(Rect::new(c.x + 22.0, c.y + 18.0, c.w - 44.0, 22.0), &format!("Threads for {}", a.name), 17.0, Weight::Bold, Side::Left, ui.ink.text);
            let left = c.center().x - across as f32 * 24.0;
            for (n, &i) in all.iter().enumerate() {
                let cell = Rect::new(left + 48.0 * (n % across) as f32 + 3.0, c.y + 58.0 + 42.0 * (n / across) as f32, 42.0, 36.0);
                let t = ui.touch(id(("thread", i)), cell);
                let on = a.chosen & 1 << i != 0;
                ui.paint.plate(cell, 12.0, if on { ui.ink.lit } else { ui.ink.fill });
                ui.paint.plate(cell, 12.0, faded(ui.ink.hover, t.wash));
                ui.paint.text(cell, &format!("{}", i + 1), 14.0, Weight::Bold, Side::Middle, if on { ui.ink.on_lit } else { ui.ink.text });
                if t.clicked {
                    toggled = Some(i);
                }
            }
            let half = (c.w - 40.0) / 2.0;
            let low = c.bottom() - 58.0;
            if button(ui, id("affinity-no"), Rect::new(c.x + 16.0, low, half, 42.0), "Cancel", false) {
                done = Some(false);
            }
            if button(ui, id("affinity-yes"), Rect::new(c.x + 24.0 + half, low, half, 42.0), "OK", true) {
                done = Some(true);
            }
        });
        if let Some(i) = toggled.filter(|_| a.open) {
            let next = a.chosen ^ 1 << i;
            if next & a.all != 0 {
                a.chosen = next;
            }
            ui.go_on(true);
        }
        if let Some(yes) = done.filter(|_| a.open) {
            a.open = false;
            ui.go_on(true);
            if yes {
                self.act.push(Do::Act(Admin::Affinity(a.key, a.chosen)));
            }
        }
    }

    /// Esc or a click elsewhere leaves the processors as they are.
    pub(super) fn close_affinity(&mut self) -> bool {
        let open = self.affinity.as_mut().is_some_and(|a| std::mem::replace(&mut a.open, false));
        open
    }

    /// A sentence on glass that comes and goes by itself.
    pub(super) fn said(&mut self, b: Rect) {
        let Some(s) = &self.said else { return };
        let ui = &self.ui;
        let on = s.since.elapsed().as_secs_f32() < lasts(s);
        let k = ui.spring_from(id("tasks-said"), 0, 0.0, if on { 1.0 } else { 0.0 }, 0.3, 1.0).clamp(0.0, 1.0);
        if !on && k < 0.02 {
            self.said = None;
            return;
        }
        const DOES: &str = "Do it as administrator";
        let words = ui.paint.width(&s.words, 15.0, Weight::Bold) + 40.0;
        let more = if s.admin.is_some() { ui.paint.width(DOES, 15.0, Weight::Bold) + 40.0 } else { 0.0 };
        let r = Rect::around(point(SIDE + (b.w - SIDE) / 2.0, b.bottom() - 46.0 + 8.0 * (1.0 - k)), words + more, 46.0);
        let _ = ui.board.pane(&Pane { look: Recipe::pill(r.h, ui.tone()), opacity: k, ..Pane::new(r, r.h / 2.0, ui.tone()) });
        ui.paint.text(Rect::new(r.x, r.y, words, r.h), &s.words, 15.0, Weight::Bold, Side::Middle, faded(ui.ink.text, k));
        if s.admin.is_some() && button(ui, id("as-admin"), Rect::new(r.right() - more - 6.0, r.y + 6.0, more, 34.0), DOES, true) {
            let what = self.said.take().and_then(|s| s.admin);
            self.act.extend(what.map(Do::Elevated));
            self.ui.go_on(true);
        }
    }
}

/// One with a button stays longer.
fn lasts(s: &Said) -> f32 {
    if s.admin.is_some() { 3.0 * SAID } else { SAID }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tasks::procs::Known;

    #[test]
    fn what_can_be_started_again() {
        let made = |exe: &str, path: &str, window| Proc { window, ..Proc::made((9, 9), Arc::new(Known::of(exe, path))) };
        let windows = std::env::var("SystemRoot").unwrap();
        assert_eq!(restarts(&made("explorer.exe", &format!(r"{windows}\explorer.exe"), false)), Some("Restart Windows Explorer"));
        assert_eq!(restarts(&made("a.exe", r"C:\Apps\a.exe", true)), Some("Restart"));
        assert_eq!(restarts(&made("a.exe", r"C:\Apps\a.exe", false)), None);
        assert_eq!(restarts(&made("b.exe", r"C:\Program Files\WindowsApps\b\b.exe", true)), None);
        assert_eq!(restarts(&made("cmd.exe", &format!(r"{windows}\System32\cmd.exe"), true)), None);
        assert_eq!(restarts(&made("Meniscus.exe", &std::env::current_exe().unwrap().to_string_lossy(), true)), None);
    }
}
