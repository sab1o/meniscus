//! The order of names in lists.

use seek::fold;

/// By the first letter without its accent, then by the name. What begins with no letter comes first, all of it
/// together.
pub fn sort_key(name: &str) -> (bool, char, String) {
    let first = name.chars().next().filter(|c| c.is_alphabetic());
    let group = first.and_then(|c| fold(c.encode_utf8(&mut [0; 4])).chars().next()).and_then(|c| c.to_uppercase().next());
    (group.is_some(), group.unwrap_or_default(), name.to_lowercase())
}

#[cfg(test)]
mod tests {
    use super::sort_key;

    #[test]
    fn names_go_by_letter() {
        let mut names = ["Яндекс", "zoom", "Émile", "eagle", "", "Ångström", "7-Zip"];
        names.sort_by_key(|n| sort_key(n));
        assert_eq!(names, ["", "7-Zip", "Ångström", "eagle", "Émile", "zoom", "Яндекс"]);
    }
}
