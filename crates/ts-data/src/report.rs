//! Report of an item that is read wrong, sent to the reports service.
//!
//! Nothing here says who sends it: a picture around the cursor, what was read
//! there, the sizes and languages, and what the player wrote.

use crate::source::HttpSource;
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use std::time::Duration;

/// Longest texts taken by the service, in characters.
pub const MAX_COMMENT: usize = 1000;
pub const MAX_READING: usize = 4000;
/// Largest picture: the service takes 4 MB in all, and base64 adds a third.
pub const MAX_PICTURE: usize = 2_800_000;
/// Longest side of the picture.
pub const MAX_SIDE: u32 = 4096;
/// The picture may be sent over a slow line.
const TIMEOUT: Duration = Duration::from_secs(30);

/// What goes with the picture.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Report {
    pub version: String,
    pub game_language: String,
    pub interface_language: String,
    pub game_mode: String,
    /// Window of the game on the screen, and size it draws at.
    pub screen: [u32; 2],
    pub game: [u32; 2],
    /// In the picture.
    pub cursor: [i32; 2],
    /// What was read there, and what Rublens made of it.
    pub reading: String,
    pub comment: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReportError {
    /// Too many reports lately.
    Limited,
    /// Refused or not reached: the reason, for the log.
    Failed(String),
}

impl Report {
    /// Body of the request.
    fn body(&self, png: &[u8]) -> Result<Vec<u8>, ReportError> {
        #[derive(Serialize)]
        struct Body<'a> {
            #[serde(flatten)]
            report: &'a Report,
            picture: String,
        }
        let mut report = self.clone();
        cut(&mut report.reading, MAX_READING);
        cut(&mut report.comment, MAX_COMMENT);
        serde_json::to_vec(&Body { report: &report, picture: STANDARD.encode(png) }).map_err(|e| ReportError::Failed(e.to_string()))
    }

    /// Sends it to the service at `address`. To be called away from the
    /// interface.
    pub fn send(&self, address: &str, png: &[u8], user_agent: &str) -> Result<(), ReportError> {
        let body = self.body(png)?;
        let url = format!("{}/api/reports", address.trim_end_matches('/'));
        let answer = HttpSource::agent(TIMEOUT, user_agent).post(&url).header("Content-Type", "application/json").send(&body[..]);
        match answer.map(|r| r.status().as_u16()) {
            Ok(201) => Ok(()),
            Ok(429) => Err(ReportError::Limited),
            Ok(status) => Err(ReportError::Failed(format!("answer {status}"))),
            Err(e) => Err(ReportError::Failed(e.to_string())),
        }
    }
}

fn cut(text: &mut String, longest: usize) {
    if let Some((end, _)) = text.char_indices().nth(longest) {
        text.truncate(end);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The service refuses a field it does not know: these are the ones of
    /// `server/rublens_reports.py`.
    #[test]
    fn the_body_has_the_fields_of_the_service() {
        let report = Report { version: "1.2.3".into(), comment: "é".repeat(MAX_COMMENT + 5), ..Report::default() };
        let json: serde_json::Value = serde_json::from_slice(&report.body(b"\x89PNG").unwrap()).unwrap();
        let mut fields: Vec<_> = json.as_object().unwrap().keys().map(String::as_str).collect();
        fields.sort_unstable();
        let known =
            ["comment", "cursor", "game", "game_language", "game_mode", "interface_language", "picture", "reading", "screen", "version"];
        assert_eq!(fields, known);
        let service = include_str!("../../../server/rublens_reports.py");
        assert!(known.iter().all(|f| service.contains(&format!("\"{f}\""))));
        assert_eq!(json["comment"].as_str().unwrap().chars().count(), MAX_COMMENT);
        assert_eq!(json["picture"], "iVBORw==");
    }

    /// Sends the picture `RUBLENS_REPORT_PNG` to the service at
    /// `RUBLENS_REPORT_URL`, to try an installation.
    #[test]
    #[ignore = "sends a report"]
    fn a_report_reaches_the_service() {
        let address = std::env::var("RUBLENS_REPORT_URL").expect("RUBLENS_REPORT_URL");
        let png = std::fs::read(std::env::var_os("RUBLENS_REPORT_PNG").expect("RUBLENS_REPORT_PNG")).unwrap();
        let report = Report { version: "test".into(), comment: "installation test".into(), ..Report::default() };
        assert_eq!(report.send(&address, &png, &crate::default_user_agent()), Ok(()));
    }

    #[test]
    fn only_https_is_used() {
        let sent = Report::default().send("http://127.0.0.1:9", b"", "test");
        assert!(matches!(sent, Err(ReportError::Failed(_))), "{sent:?}");
    }
}
