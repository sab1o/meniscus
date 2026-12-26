//! The rows of a menu.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Command,
    Separator,
    Submenu,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Entry {
    /// What it is run by; 0 for what cannot be run.
    pub id: u32,
    pub label: String,
    /// The keys the menu names for it.
    pub shortcut: String,
    /// The name programs know the command by, in the spelling of its extension; often there is none.
    pub verb: String,
    pub kind: Kind,
    pub enabled: bool,
    pub checked: bool,
    /// The handle of a submenu, for `Job::Sub`.
    pub submenu: isize,
    /// Width, height and pixels: BGRA with alpha multiplied in, top row first.
    pub bitmap: Option<(u32, u32, Vec<u8>)>,
}

/// Parts the text of a menu item into label and shortcut, and takes out the marks of the access key.
pub(crate) fn words(text: &str) -> (String, String) {
    let (label, keys) = text.split_once('\t').unwrap_or((text, ""));
    let mut out = String::with_capacity(label.len());
    let mut rest = label;
    while let Some(at) = rest.find('&') {
        let (before, after) = (&rest[..at], &rest[at + 1..]);
        out.push_str(before);
        let mut next = after.chars();
        rest = match (next.next(), next.next()) {
            (Some('&'), _) => {
                out.push('&');
                &after[1..]
            }
            // East Asian menus add the key in brackets, as in "新建(&W)".
            (Some(_), Some(')')) if before.ends_with('(') => {
                out.pop();
                next.as_str()
            }
            _ => after,
        };
    }
    out.push_str(rest);
    (out.trim().to_string(), keys.trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::words;

    #[test]
    fn a_text_becomes_label_and_shortcut() {
        for (text, label, keys) in [
            ("&Open", "Open", ""),
            ("Undo &Rename\tCtrl+Z", "Undo Rename", "Ctrl+Z"),
            ("Tom && Jerry", "Tom & Jerry", ""),
            ("新建(&W)", "新建", ""),
            ("新建(&W)...\tCtrl+N", "新建...", "Ctrl+N"),
            ("Save && &quit\t Ctrl+Q ", "Save & quit", "Ctrl+Q"),
            ("", "", ""),
            ("&", "", ""),
            ("a&", "a", ""),
            ("&&&x", "&x", ""),
            ("(&&)", "(&)", ""),
            ("(&", "(", ""),
            ("&é (one)", "é (one)", ""),
        ] {
            assert_eq!(words(text), (label.to_string(), keys.to_string()), "{text:?}");
        }
    }
}
