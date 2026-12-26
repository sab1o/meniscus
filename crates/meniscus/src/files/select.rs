//! Selection and keyboard focus helpers for a list or grid of items.

use std::collections::HashSet;

/// Selects every path in `all`.
pub fn all(all: &[String]) -> HashSet<String> {
    all.iter().cloned().collect()
}

/// Inverts the selection against `all`.
pub fn invert(all: &[String], chosen: &HashSet<String>) -> HashSet<String> {
    all.iter().filter(|p| !chosen.contains(*p)).cloned().collect()
}

/// Computes the destination index for a relative step, `Home` (`isize::MIN / 2`),
/// or `End` (`isize::MAX / 2`).
pub fn step_index(len: usize, cursor: Option<usize>, by: isize) -> Option<usize> {
    if len == 0 {
        return None;
    }
    let to = match cursor {
        Some(c) => c.saturating_add_signed(by).min(len - 1),
        None if by > isize::MAX / 4 => len - 1,
        None => 0,
    };
    Some(to)
}

/// Applies selection rules for choosing index `i` with modifier keys:
/// - `shift`: selects inclusive range `[anchor..=i]`, keeping `anchor`.
/// - `ctrl`: toggles `i`, updating `anchor` and `cursor` to `i`.
/// - plain: selects only `i`, updating `anchor` and `cursor` to `i`.
pub fn choose(
    all: &[String],
    chosen: &mut HashSet<String>,
    anchor: &mut usize,
    cursor: &mut Option<usize>,
    i: usize,
    ctrl: bool,
    shift: bool,
) {
    let Some(p) = all.get(i).cloned() else { return };
    if shift {
        let a = (*anchor).min(all.len().saturating_sub(1));
        let (lo, hi) = (a.min(i), a.max(i));
        *chosen = all[lo..=hi].iter().cloned().collect();
        *cursor = Some(i);
    } else if ctrl {
        if !chosen.remove(&p) {
            chosen.insert(p);
        }
        *anchor = i;
        *cursor = Some(i);
    } else {
        chosen.clear();
        chosen.insert(p);
        *anchor = i;
        *cursor = Some(i);
    }
}

/// `Ctrl+arrow`: moves only the focus cursor without changing selection or anchor.
pub fn move_focus(len: usize, cursor: &mut Option<usize>, by: isize) -> Option<usize> {
    let to = step_index(len, *cursor, by)?;
    *cursor = Some(to);
    Some(to)
}

/// `Ctrl+Space`: toggles the item currently under `cursor` without disturbing other choices.
pub fn toggle_focus(all: &[String], chosen: &mut HashSet<String>, anchor: &mut usize, cursor: Option<usize>) {
    let Some(i) = cursor else { return };
    let Some(p) = all.get(i).cloned() else { return };
    if !chosen.remove(&p) {
        chosen.insert(p);
    }
    *anchor = i;
}

/// Finds the item whose lowercase name starts with `query`. For a single character,
/// wraps from `cursor + 1` so pressing the same letter cycles through matches.
pub fn type_jump(names: &[String], cursor: Option<usize>, query: &str) -> Option<usize> {
    if names.is_empty() || query.is_empty() {
        return None;
    }
    let low = query.to_lowercase();
    let start = if low.chars().count() == 1 {
        cursor.map_or(0, |c| (c + 1) % names.len())
    } else {
        0
    };
    (0..names.len())
        .map(|offset| (start + offset) % names.len())
        .find(|&i| names[i].to_lowercase().starts_with(&low))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items() -> Vec<String> {
        ["alpha.txt", "beta.txt", "gamma.txt", "delta.txt", "epsilon.txt", "beta2.txt"]
            .into_iter()
            .map(String::from)
            .collect()
    }

    #[test]
    fn select_all_and_invert() {
        let list = items();
        let mut chosen = all(&list);
        assert_eq!(chosen.len(), list.len());

        chosen.remove("alpha.txt");
        chosen.remove("delta.txt");
        let inv = invert(&list, &chosen);
        assert_eq!(inv, HashSet::from(["alpha.txt".into(), "delta.txt".into()]));

        assert!(invert(&list, &all(&list)).is_empty());
        assert_eq!(invert(&list, &HashSet::new()), all(&list));
    }

    #[test]
    fn typing_jumps_and_cycles() {
        let names = items();
        // Single-letter jumps cycle forward from current cursor
        assert_eq!(type_jump(&names, None, "b"), Some(1));
        assert_eq!(type_jump(&names, Some(1), "b"), Some(5));
        assert_eq!(type_jump(&names, Some(5), "b"), Some(1));
        // Multi-letter jumps match from the start
        assert_eq!(type_jump(&names, Some(3), "be"), Some(1));
        assert_eq!(type_jump(&names, Some(0), "DEL"), Some(3));
        assert_eq!(type_jump(&names, Some(0), "zz"), None);
    }

    #[test]
    fn shift_arrows_and_ctrl_arrows_plus_space() {
        let list = items();
        let mut chosen = HashSet::new();
        let mut anchor = 0;
        let mut cursor = None;

        // Plain pick at 1
        choose(&list, &mut chosen, &mut anchor, &mut cursor, 1, false, false);
        assert_eq!((cursor, anchor), (Some(1), 1));
        assert_eq!(chosen, HashSet::from(["beta.txt".into()]));

        // Shift+Down twice -> selects 1..=3
        let to = step_index(list.len(), cursor, 1).unwrap();
        choose(&list, &mut chosen, &mut anchor, &mut cursor, to, false, true);
        let to = step_index(list.len(), cursor, 1).unwrap();
        choose(&list, &mut chosen, &mut anchor, &mut cursor, to, false, true);
        assert_eq!(cursor, Some(3));
        assert_eq!(anchor, 1);
        assert_eq!(chosen, HashSet::from(["beta.txt".into(), "gamma.txt".into(), "delta.txt".into()]));

        // Ctrl+Down twice -> moves focus only, selection untouched
        assert_eq!(move_focus(list.len(), &mut cursor, 1), Some(4));
        assert_eq!(move_focus(list.len(), &mut cursor, 1), Some(5));
        assert_eq!(chosen.len(), 3);
        assert!(!chosen.contains("beta2.txt"));

        // Ctrl+Space adds index 5 without dropping 1..=3
        toggle_focus(&list, &mut chosen, &mut anchor, cursor);
        assert_eq!(chosen.len(), 4);
        assert!(chosen.contains("beta2.txt"));

        // Ctrl+Space again removes index 5
        toggle_focus(&list, &mut chosen, &mut anchor, cursor);
        assert_eq!(chosen.len(), 3);
        assert!(!chosen.contains("beta2.txt"));
    }

    #[test]
    fn home_end_page_with_and_without_shift() {
        let list = items();
        let mut chosen = HashSet::new();
        let mut anchor = 0;
        let mut cursor = None;

        // End from no cursor jumps to last item
        let to = step_index(list.len(), cursor, isize::MAX / 2).unwrap();
        assert_eq!(to, 5);
        choose(&list, &mut chosen, &mut anchor, &mut cursor, to, false, false);
        assert_eq!(chosen, HashSet::from(["beta2.txt".into()]));

        // Shift+Home selects whole range 0..=5
        let to = step_index(list.len(), cursor, isize::MIN / 2).unwrap();
        assert_eq!(to, 0);
        choose(&list, &mut chosen, &mut anchor, &mut cursor, to, false, true);
        assert_eq!(chosen.len(), 6);

        // Plain Home resets to 0
        choose(&list, &mut chosen, &mut anchor, &mut cursor, 0, false, false);
        assert_eq!(chosen, HashSet::from(["alpha.txt".into()]));

        // Shift+PageDown (step 3) selects 0..=3
        let to = step_index(list.len(), cursor, 3).unwrap();
        choose(&list, &mut chosen, &mut anchor, &mut cursor, to, false, true);
        assert_eq!(chosen.len(), 4);
        assert!(chosen.contains("delta.txt"));

        // PageUp beyond start clamps to 0
        let to = step_index(list.len(), cursor, -10).unwrap();
        assert_eq!(to, 0);
        choose(&list, &mut chosen, &mut anchor, &mut cursor, to, false, false);
        assert_eq!(chosen, HashSet::from(["alpha.txt".into()]));
    }
}
