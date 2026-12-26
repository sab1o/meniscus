//! Windows' own list of its settings, out of the files its Settings app searches in. Their format is told
//! nowhere; only what is needed of it is looked for.

/// A setting as it stands there. The texts may be references to the text in the language of Windows.
#[derive(Debug, PartialEq)]
pub struct Page {
    pub name: String,
    pub link: String,
    /// Each a list with semicolons.
    pub keywords: Vec<String>,
}

pub fn pages(xml: &str) -> impl Iterator<Item = Page> + '_ {
    elements(xml, "SearchableContent").filter_map(|(_, inside)| {
        let text = |tag| elements(inside, tag).map(|e| plain(e.1)).find(|t| !t.is_empty());
        let page = || elements(inside, "Node").find(|(about, _)| about.contains(r#"Type="Page""#)).and_then(|(_, id)| link(&plain(id)));
        Some(Page {
            link: text("DeepLink").filter(|l| l.starts_with(LINK)).or_else(page)?,
            name: text("Description").or_else(|| text("Name"))?,
            keywords: ["HighKeywords", "Keywords", "LowKeywords"].into_iter().filter_map(text).collect(),
        })
    })
}

/// All elements of that name, each with its attributes and what is in it. One that does not end is none.
fn elements<'a>(xml: &'a str, tag: &'a str) -> impl Iterator<Item = (&'a str, &'a str)> + 'a {
    let mut rest = xml;
    std::iter::from_fn(move || {
        loop {
            let at = rest.find('<')?;
            rest = &rest[at + 1..];
            let Some(after) = rest.strip_prefix(tag).filter(|a| a.starts_with(['>', '/', ' ', '\t', '\r', '\n'])) else { continue };
            let (about, inside) = after.split_once('>')?;
            if let Some(about) = about.strip_suffix('/') {
                rest = inside;
                return Some((about, ""));
            }
            let end = inside.match_indices("</").map(|m| m.0).find(|m| inside[m + 2..].strip_prefix(tag).is_some_and(|a| a.trim_start().starts_with('>')))?;
            rest = &inside[end..];
            return Some((about, &inside[..end]));
        }
    })
}

fn plain(text: &str) -> String {
    let text = text.trim();
    if !text.contains('&') {
        return text.into();
    }
    // The sign itself last: what it is part of then stays as it was meant.
    [("&lt;", "<"), ("&gt;", ">"), ("&quot;", "\""), ("&apos;", "'"), ("&amp;", "&")].iter().fold(text.to_string(), |t, (from, to)| t.replace(from, to))
}

const LINK: &str = "ms-settings:";

/// The pages whose address does not follow from their id.
const OTHERS: [(&str, &str); 9] = [
    ("systemabout", "about"),
    ("appsfeatures", "appsfeatures"),
    ("appsdefaults", "defaultapps"),
    ("networkstatus", "network-status"),
    ("personalizationbackground", "personalization-background"),
    ("powerandbattery", "powersleep"),
    ("rationalizedsearchsettings", "search"),
    ("searchindex", "search-moredetails"),
    ("appssound", "sound"),
];

/// The address of a page by its id. Kept in users' files: it must stay the same for an id.
fn link(id: &str) -> Option<String> {
    let id = id.to_lowercase().replacen("settingspage", "", 1);
    let page = OTHERS.iter().find(|o| o.0 == id).map_or(id.as_str(), |o| o.1);
    (!page.is_empty()).then(|| format!("{LINK}{page}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(xml: &str) -> Vec<Page> {
        pages(xml).collect()
    }

    const OLD: &str = "<PCSettings><SearchableContent>
        <SettingInformation><Description>@{windows?ms-resource://a/b}</Description><HighKeywords> @{windows?ms-resource://a/c}
        </HighKeywords><LowKeywords/></SettingInformation>
        <ApplicationInformation><DeepLink>ms-settings:display</DeepLink></ApplicationInformation></SearchableContent>";

    #[test]
    fn an_address_that_is_there_is_taken() {
        let page = Page { name: "@{windows?ms-resource://a/b}".into(), link: "ms-settings:display".into(), keywords: vec!["@{windows?ms-resource://a/c}".into()] };
        assert_eq!(read(OLD), [page]);
    }

    #[test]
    fn a_page_is_known_by_its_id() {
        let new = r#"<SearchableContent IncludeWithFeature="x"><Path><Node Type="Group">Other</Node>
            <Node Type="Page">SettingsPageDisplay</Node><Node Type="Page">SettingsPageLater</Node></Path>
            <Name>Sound &amp; volume &amp;lt;</Name><Keywords>b</Keywords><LowKeywords>c</LowKeywords><HighKeywords>a</HighKeywords></SearchableContent>"#;
        let found = read(new);
        assert_eq!((found[0].name.as_str(), found[0].link.as_str()), ("Sound & volume &lt;", "ms-settings:display"));
        assert_eq!(found[0].keywords, ["a", "b", "c"]);
    }

    #[test]
    fn what_has_no_page_or_no_name_is_left_out() {
        assert!(read(r"<SearchableContent><Description>a</Description><DeepLink>%windir%\system32\x.cpl</DeepLink></SearchableContent>").is_empty());
        assert!(read("<SearchableContent><DeepLink>ms-settings:x</DeepLink></SearchableContent>").is_empty());
        assert!(read("<SearchableContents><Name>a</Name><DeepLink>ms-settings:x</DeepLink></SearchableContents>").is_empty());
    }

    #[test]
    fn a_file_cut_short_is_read_as_far_as_it_goes() {
        for (n, _) in OLD.char_indices() {
            assert!(read(&OLD[..n]).is_empty());
        }
    }

    #[test]
    fn addresses() {
        for (id, to) in [("SettingsPageDisplay", "display"), ("settingspagesystemabout", "about"), ("SettingsPageAppsSound", "sound"), ("SettingsPagePowerAndBattery", "powersleep"), ("SettingsPageSearchIndex", "search-moredetails")] {
            assert_eq!(link(id).unwrap(), format!("{LINK}{to}"));
        }
        assert_eq!(link("SettingsPage"), None);
    }
}
