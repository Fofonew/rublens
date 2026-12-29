//! Wiki pages of the items.
//!
//! The links come from the downloaded data and end up in the browser: only the
//! name of the page is kept, and the address is always built on the wiki.

use crate::model::Item;
use crate::needs::Quest;

const SITE: &str = "https://escapefromtarkov.fandom.com/";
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

/// Address of the page of a quest, or a search for its name.
pub fn quest_url(quest: &Quest) -> Option<String> {
    match &quest.wiki_page {
        Some(page) => Some(format!("{PAGES}{page}")),
        None => search_url(&quest.name, "en"),
    }
}

/// Address of a search for a name read on screen, without the group in front
/// of it: "[UNTAR Control] Lay the Cable". `None` when no word can be sent.
/// `language` is the one of the name.
pub fn search_url(name: &str, language: &str) -> Option<String> {
    let name = name.strip_prefix('[').and_then(|n| n.split_once(']')).map_or(name, |(_, n)| n);
    let words: Vec<String> = name.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).take(12).map(encoded).collect();
    (!words.is_empty()).then(|| format!("{}Special:Search?query={}", pages(language), words.join("+")))
}

/// Everything but plain letters, digits and `-_.` as `%XX`.
fn encoded(text: &str) -> String {
    text.bytes()
        .map(|b| if b.is_ascii_alphanumeric() || b"-_.".contains(&b) { char::from(b).to_string() } else { format!("%{b:02X}") })
        .collect()
}

/// Root of the pages of the wiki in `language`.
fn pages(language: &str) -> String {
    if language == "en" { PAGES.to_owned() } else { format!("{SITE}{language}/wiki/") }
}

/// Request that tells how the page `url` is called in `language`. `None` when
/// there is nothing to ask: English, or a search.
pub fn translation_query(url: &str, language: &str) -> Option<String> {
    let page = page_of(url)?;
    let known = (2..=5).contains(&language.len()) && language.bytes().all(|b| b.is_ascii_lowercase() || b == b'-');
    (language != "en" && known).then(|| {
        format!("{SITE}api.php?action=query&prop=langlinks&redirects=1&format=json&formatversion=2&lllang={language}&titles={page}")
    })
}

/// Address of the page called `title` in `language`.
pub fn translated_url(title: &str, language: &str) -> Option<String> {
    let title = title.trim().replace(' ', "_");
    (!title.is_empty() && title.len() <= 200).then(|| format!("{}{}", pages(language), encoded(&title)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_quest_has_a_page_or_a_search() {
        let quest = |page: Option<&str>| Quest { name: "Shortage".into(), wiki_page: page.map(Into::into), ..Quest::default() };
        assert_eq!(quest_url(&quest(Some("Shortage"))).unwrap(), format!("{PAGES}Shortage"));
        assert_eq!(quest_url(&quest(None)).unwrap(), format!("{PAGES}Special:Search?query=Shortage"));
        assert_eq!(search_url("[UNTAR Control] Lay the Cable", "en").unwrap(), format!("{PAGES}Special:Search?query=Lay+the+Cable"));
        assert_eq!(search_url("Pénurie & \"x\"", "fr").unwrap(), format!("{SITE}fr/wiki/Special:Search?query=P%C3%A9nurie+x"));
        assert_eq!(search_url("[]?!", "fr"), None);
    }

    #[test]
    fn a_page_is_found_in_the_language_of_the_player() {
        let page = format!("{PAGES}The_Punisher_-_Part_1");
        assert!(translation_query(&page, "fr").unwrap().ends_with("&lllang=fr&titles=The_Punisher_-_Part_1"));
        assert_eq!(translation_query(&page, "en"), None);
        assert_eq!(translation_query(&page, "fr&x=1"), None);
        assert_eq!(translation_query(&search_url("x", "en").unwrap(), "fr"), None, "a search has no translation");
        assert_eq!(translated_url("Pénurie d'eau ?", "fr").unwrap(), format!("{SITE}fr/wiki/P%C3%A9nurie_d%27eau_%3F"));
        assert_eq!(translated_url(" ", "fr"), None);
    }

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
