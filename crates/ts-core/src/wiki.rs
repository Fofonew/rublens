//! Wiki pages of the items.
//!
//! The links come from the downloaded data and end up in the browser: only the
//! name of the page is kept, and the address is always built on the wiki.

use crate::model::Item;

const PAGES: &str = "https://escapefromtarkov.fandom.com/wiki/";

/// Name of the page a link points to; `None` if it is not a page of the wiki.
pub fn page_of(link: &str) -> Option<String> {
    let page = link.strip_prefix(PAGES)?;
    let allowed = |c: char| c.is_ascii_alphanumeric() || "!%'()*,-./:_".contains(c);
    (!page.is_empty() && page.len() <= 200 && page.chars().all(allowed)).then(|| page.to_owned())
}

/// Address of the page of an item, or a search for its English name when the
/// data has no page for it.
pub fn url(item: &Item) -> String {
    match &item.wiki_page {
        Some(page) => format!("{PAGES}{page}"),
        None => {
            let words: Vec<&str> = item.normalized_name.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect();
            format!("{PAGES}Special:Search?query={}", words.join("+"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_pages_of_the_wiki_are_kept() {
        assert_eq!(page_of("https://escapefromtarkov.fandom.com/wiki/Dorm_room_206_key").as_deref(), Some("Dorm_room_206_key"));
        let page = "MP-133/153_plastic_stock_(50%25)";
        assert_eq!(page_of(&format!("{PAGES}{page}")).as_deref(), Some(page));
        for bad in [
            "",
            PAGES,
            "http://escapefromtarkov.fandom.com/wiki/A",
            "https://example.com/wiki/A",
            "https://escapefromtarkov.fandom.com.example.com/wiki/A",
            "https://escapefromtarkov.fandom.com/wiki/A\" --flag",
            "https://escapefromtarkov.fandom.com/wiki/A?x=1&y",
            "file:///C:/Windows/System32/calc.exe",
        ] {
            assert_eq!(page_of(bad), None, "{bad}");
        }
    }
}
