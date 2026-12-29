//! Pages of the wiki in another language.

use crate::source::HttpSource;
use serde::Deserialize;
use std::io::Read;
use std::time::Duration;
use ts_core::wiki;

/// The player waits for the page: after this, the English one.
const TIMEOUT: Duration = Duration::from_millis(2500);
const MAX_ANSWER: u64 = 256 * 1024;

/// Address of the page `url` in `language` when the wiki has it, else `url`
/// itself. One short request: to be called away from the interface.
pub fn in_language(url: &str, language: &str, user_agent: &str) -> String {
    let Some(ask) = wiki::translation_query(url, language) else { return url.to_owned() };
    match answer(&ask, user_agent) {
        Ok(json) => read_translation(&json, language).unwrap_or_else(|| url.to_owned()),
        Err(e) => {
            tracing::info!("wiki: English page used ({e})");
            url.to_owned()
        }
    }
}

fn answer(url: &str, user_agent: &str) -> Result<Vec<u8>, String> {
    let response = HttpSource::agent(TIMEOUT, user_agent).get(url).call().map_err(|e| e.to_string())?;
    if response.status().as_u16() != 200 {
        return Err(format!("answer {}", response.status().as_u16()));
    }
    let mut body = Vec::new();
    response.into_body().into_with_config().limit(MAX_ANSWER).reader().read_to_end(&mut body).map_err(|e| e.to_string())?;
    Ok(body)
}

/// Address of the translated page, from the answer of the wiki.
fn read_translation(json: &[u8], language: &str) -> Option<String> {
    #[derive(Deserialize)]
    struct Answer {
        query: Query,
    }
    #[derive(Deserialize)]
    struct Query {
        pages: Vec<Page>,
    }
    #[derive(Deserialize)]
    struct Page {
        #[serde(default)]
        langlinks: Vec<Link>,
    }
    #[derive(Deserialize)]
    struct Link {
        lang: String,
        title: String,
    }
    let answer: Answer = serde_json::from_slice(json).ok()?;
    let link = answer.query.pages.into_iter().flat_map(|p| p.langlinks).find(|l| l.lang == language)?;
    wiki::translated_url(&link.title, language)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_answer_gives_the_page_in_the_language() {
        let read = |links: &str| {
            let json = format!(r#"{{"query":{{"pages":[{{"pageid":1,"title":"T"{links}}}]}}}}"#);
            read_translation(json.as_bytes(), "fr")
        };
        let french = read(r#","langlinks":[{"lang":"fr","title":"Pénurie"}]"#);
        assert_eq!(french.as_deref(), Some("https://escapefromtarkov.fandom.com/fr/wiki/P%C3%A9nurie"));
        assert_eq!(read(r#","langlinks":[{"lang":"de","title":"Engpass"}]"#), None);
        assert_eq!(read(""), None, "not translated");
        assert_eq!(read_translation(b"<html>", "fr"), None);
    }

    /// `cargo test -p ts-data real_wiki -- --ignored`.
    #[test]
    #[ignore = "network"]
    fn real_wiki() {
        let page = |name: &str| format!("https://escapefromtarkov.fandom.com/wiki/{name}");
        let french = in_language(&page("Debut"), "fr", "test");
        assert_eq!(french, "https://escapefromtarkov.fandom.com/fr/wiki/Premi%C3%A8re_fois");
        assert_eq!(in_language(&page("Arena_Business"), "fr", "test"), page("Arena_Business"), "not translated");
    }
}
