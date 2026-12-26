//! The controls a program adds to the window, as it told of them: which of them ours can show, what is
//! said of them to the picker, and what comes back. No Windows in here but for the numbers of the states.

/// The bits of a control's state.
const ENABLED: i32 = 1;
const VISIBLE: i32 = 2;
/// More than these, and the files are squeezed out of the window.
const MOST: usize = 12;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum What {
    /// The arrow beside the button that opens.
    Drop,
    Menu,
    Button,
    Combo,
    Radio,
    Check,
    Edit,
    Line,
    Text,
    /// Holds others; its name stands before them.
    Group,
}

struct Item {
    id: u32,
    text: String,
    state: i32,
}

pub struct Control {
    pub id: u32,
    what: What,
    /// Its name, or the words of a text.
    pub label: String,
    /// What is typed in an edit box.
    pub text: String,
    pub on: bool,
    pub selected: Option<u32>,
    pub state: i32,
    group: Option<u32>,
    items: Vec<Item>,
}

impl Control {
    pub fn add_item(&mut self, id: u32, text: String) {
        self.items.push(Item { id, text, state: ENABLED | VISIBLE });
    }

    pub fn remove_item(&mut self, id: u32) {
        self.items.retain(|i| i.id != id);
        self.selected = self.selected.filter(|s| *s != id);
    }

    pub fn remove_items(&mut self) {
        self.items.clear();
        self.selected = None;
    }

    pub fn item_text(&mut self, id: u32, text: String) {
        self.items.iter_mut().filter(|i| i.id == id).for_each(|i| i.text = text.clone());
    }

    pub fn item_state(&mut self, id: u32, state: i32) {
        self.items.iter_mut().filter(|i| i.id == id).for_each(|i| i.state = state);
    }

    /// What the button alone stands for: the first item that can be picked.
    fn first(&self) -> Option<u32> {
        self.items.iter().find(|i| i.state == ENABLED | VISIBLE).map(|i| i.id)
    }
}

/// What the user changed, as the program's events tell it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Change {
    Item(u32, u32),
    Check(u32, bool),
}

#[derive(Default)]
pub struct Custom {
    all: Vec<Control>,
    /// The group controls are added to.
    open: Option<u32>,
}

/// One field of a line: no tabs and no line breaks.
pub fn plain(s: &str) -> String {
    s.replace(['\t', '\r', '\n'], " ")
}

impl Custom {
    pub fn add(&mut self, id: u32, what: What, label: String) -> &mut Control {
        let group = self.open.filter(|_| what != What::Drop);
        self.all.push(Control { id, what, label, text: String::new(), on: false, selected: None, state: ENABLED | VISIBLE, group, items: Vec::new() });
        self.all.last_mut().expect("just pushed")
    }

    pub fn start_group(&mut self, id: u32, label: String) {
        self.add(id, What::Group, label);
        self.open = Some(id);
    }

    pub fn end_group(&mut self) {
        self.open = None;
    }

    pub fn get(&mut self, id: u32) -> Option<&mut Control> {
        self.all.iter_mut().find(|c| c.id == id)
    }

    /// The bits of its state that its group leaves it.
    fn state(&self, c: &Control) -> i32 {
        c.state & c.group.and_then(|g| self.all.iter().find(|o| o.id == g)).map_or(!0, |g| g.state)
    }

    fn shown(&self) -> impl Iterator<Item = &Control> {
        self.all.iter().filter(|c| self.state(c) & VISIBLE != 0)
    }

    /// Whether our window has all that is to be seen. Buttons and menus do something while the window
    /// is open, which ours cannot tell the program of.
    pub fn fits(&self) -> bool {
        self.shown().all(|c| !matches!(c.what, What::Menu | What::Button)) && self.shown().filter(|c| c.what != What::Group).count() <= MOST
    }

    /// What the picker is told: a line for each control, and one for each of its items after it.
    pub fn write(&self, out: &mut String) {
        for c in self.shown() {
            let (what, value) = match c.what {
                What::Drop => ("drop", String::new()),
                What::Combo | What::Radio => ("combo", c.selected.map_or_else(String::new, |s| s.to_string())),
                What::Check => ("check", u8::from(c.on).to_string()),
                What::Edit => ("edit", plain(&c.text)),
                What::Line => ("line", String::new()),
                What::Text => ("text", String::new()),
                // Its name, as words before what it holds.
                What::Group if !c.label.is_empty() && self.shown().any(|o| o.group == Some(c.id)) => ("text", String::new()),
                What::Group | What::Menu | What::Button => continue,
            };
            let on = u8::from(self.state(c) & ENABLED != 0);
            *out += &format!("control\t{what}\t{}\t{on}\t{}\t{value}\n", c.id, plain(&c.label));
            for i in c.items.iter().filter(|i| i.state & VISIBLE != 0) {
                *out += &format!("item\t{}\t{}\t{}\n", i.id, u8::from(i.state & ENABLED != 0), plain(&i.text));
            }
        }
    }

    /// Takes what was chosen in ours, `set id value` with tabs between, and tells what changed.
    pub fn answer(&mut self, lines: &[String]) -> Vec<Change> {
        let set: Vec<(u32, &str)> = lines.iter().filter_map(|l| l.strip_prefix("set\t")?.split_once('\t')).filter_map(|(id, v)| Some((id.parse().ok()?, v))).collect();
        let mut changes = Vec::new();
        for c in &mut self.all {
            let v = set.iter().find(|s| s.0 == c.id).map(|s| s.1);
            match (c.what, v) {
                // Picked from the arrow's menu, or the button alone.
                (What::Drop, v) => {
                    let picked = v.and_then(|v| v.parse().ok());
                    changes.extend(picked.map(|i| Change::Item(c.id, i)));
                    c.selected = picked.or_else(|| c.first());
                }
                (What::Combo | What::Radio, Some(v)) => {
                    if let Ok(i) = v.parse()
                        && c.selected != Some(i)
                    {
                        c.selected = Some(i);
                        changes.push(Change::Item(c.id, i));
                    }
                }
                (What::Check, Some(v)) if c.on != (v == "1") => {
                    c.on = v == "1";
                    changes.push(Change::Check(c.id, c.on));
                }
                // Left as it was, it keeps what a line cannot carry.
                (What::Edit, Some(v)) if plain(&c.text) != v => c.text = v.into(),
                _ => {}
            }
        }
        changes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn some() -> Custom {
        let mut c = Custom::default();
        let drop = c.add(1, What::Drop, String::new());
        drop.add_item(10, "Open".into());
        drop.add_item(11, "Open as\tcopy".into());
        c.start_group(2, "Encoding:".into());
        let combo = c.add(3, What::Combo, String::new());
        combo.add_item(30, "ANSI".into());
        combo.add_item(31, "UTF-8".into());
        combo.selected = Some(30);
        c.end_group();
        c.add(4, What::Check, "Read\nonly".into());
        c.add(5, What::Edit, String::new()).text = "a\tb".into();
        c
    }

    fn said(c: &Custom) -> String {
        let mut out = String::new();
        c.write(&mut out);
        out
    }

    #[test]
    fn controls_are_told_line_by_line() {
        let mut c = some();
        assert_eq!(said(&c), "control\tdrop\t1\t1\t\t\nitem\t10\t1\tOpen\nitem\t11\t1\tOpen as copy\ncontrol\ttext\t2\t1\tEncoding:\t\ncontrol\tcombo\t3\t1\t\t30\nitem\t30\t1\tANSI\nitem\t31\t1\tUTF-8\ncontrol\tcheck\t4\t1\tRead only\t0\ncontrol\tedit\t5\t1\t\ta b\n");
        // A hidden group takes its name and what it holds along; a disabled one greys them.
        c.get(2).unwrap().state = ENABLED;
        assert!(!said(&c).contains("Encoding") && !said(&c).contains("combo"));
        c.get(2).unwrap().state = VISIBLE;
        assert!(said(&c).contains("control\tcombo\t3\t0\t"));
    }

    #[test]
    fn ours_comes_unless_a_button_or_menu_is_to_be_seen() {
        assert!(Custom::default().fits() && some().fits());
        for what in [What::Button, What::Menu] {
            let mut c = some();
            c.add(9, what, "More".into());
            assert!(!c.fits());
            c.get(9).unwrap().state = ENABLED;
            assert!(c.fits());
        }
        let mut c = some();
        for i in 20..32 {
            c.add(i, What::Text, "x".into());
        }
        assert!(!c.fits());
    }

    #[test]
    fn answers_are_taken_and_changes_told() {
        let mut c = some();
        let lines = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        // The button alone means the first item, and nothing that was not touched is told of.
        assert_eq!(c.answer(&lines(&["set\t3\t30", "set\t4\t0", "set\t5\ta b"])), []);
        assert_eq!((c.get(1).unwrap().selected, c.get(5).unwrap().text.as_str()), (Some(10), "a\tb"));
        assert_eq!(c.answer(&lines(&["set\t1\t11", "set\t3\t31", "set\t4\t1", "set\t5\tnew words"])), [Change::Item(1, 11), Change::Item(3, 31), Change::Check(4, true)]);
        assert_eq!((c.get(1).unwrap().selected, c.get(5).unwrap().text.as_str()), (Some(11), "new words"));
    }
}
