//! What the members of a squad tell each other.

use serde::{Deserialize, Serialize};

/// Longest name shown on the map.
pub const MAX_NAME: usize = 20;
const VERSION: u8 = 1;
/// Farther than any map: a position beyond is not one.
const MAX_COORDINATE: f32 = 20_000.0;

/// Where a member is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Place {
    /// Map, as tarkov.dev names it.
    pub map: String,
    /// Short identifier of the raid, as the game gives it to this member. The
    /// one of a mate in the same raid ends with another character.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raid: Option<String>,
    /// Position and heading of the last screenshot; `None` before the first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<([f32; 3], f32)>,
    /// Date of that screenshot (Unix, ms), on the same clock as
    /// [`Message::sent`]: their difference is its age, whatever the clock.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub taken: Option<i64>,
}

/// A place a member shows to the others.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Mark {
    /// Map, as tarkov.dev names it.
    pub map: String,
    /// Raid it was set for; `None` out of a raid.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raid: Option<String>,
    /// `x` and `z`, in meters.
    pub at: [f32; 2],
    /// Date it was set (Unix, ms), on the same clock as [`Message::sent`].
    pub set: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Message {
    v: u8,
    /// Random identifier of the sender.
    pub member: String,
    pub name: String,
    /// Date (Unix, ms) on the machine of the sender: orders their messages.
    pub sent: i64,
    /// `None`: not in a raid any more.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<Place>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mark: Option<Mark>,
}

impl Message {
    /// Age of the position when the message left, in seconds.
    pub fn position_age(&self) -> i64 {
        self.age_of(self.place.as_ref().and_then(|p| p.taken))
    }

    /// Age of the mark when the message left, in seconds.
    pub fn mark_age(&self) -> i64 {
        self.age_of(self.mark.as_ref().map(|m| m.set))
    }

    fn age_of(&self, date: Option<i64>) -> i64 {
        (self.sent.saturating_sub(date.unwrap_or(self.sent)) / 1000).clamp(0, 24 * 3600)
    }

    pub fn with_mark(self, mark: Option<Mark>) -> Self {
        Message { mark, ..self }
    }

    pub fn new(member: &str, name: &str, sent: i64, place: Option<Place>) -> Self {
        Message { v: VERSION, member: member.to_owned(), name: clean_name(name), sent, place, mark: None }
    }

    pub fn encode(&self) -> Vec<u8> {
        serde_json::to_vec(self).unwrap_or_default()
    }

    /// Reads a decrypted message. A mate may run another version or a modified
    /// one: everything is checked.
    pub fn decode(bytes: &[u8]) -> Option<Message> {
        let mut m: Message = serde_json::from_slice(bytes).ok()?;
        let short = |s: &str| !s.is_empty() && s.len() <= 40 && s.bytes().all(|b| b.is_ascii_graphic());
        let near = |c: &f32| c.is_finite() && c.abs() < MAX_COORDINATE;
        let place_ok = m.place.as_ref().is_none_or(|p| {
            short(&p.map)
                && p.raid.as_deref().is_none_or(short)
                && p.at.is_none_or(|(xyz, heading)| heading.is_finite() && xyz.iter().all(near))
        });
        let mark_ok = m.mark.as_ref().is_none_or(|k| short(&k.map) && k.raid.as_deref().is_none_or(short) && k.at.iter().all(near));
        if m.v != VERSION || !short(&m.member) || !place_ok || !mark_ok {
            return None;
        }
        m.name = clean_name(&m.name);
        Some(m)
    }
}

/// One short line, without control or direction characters.
pub fn clean_name(name: &str) -> String {
    let invisible =
        |c: char| c.is_control() || matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}');
    let name: String = name.chars().filter(|c| !invisible(*c)).collect();
    name.trim().chars().take(MAX_NAME).collect::<String>().trim_end().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(x: f32) -> Option<Place> {
        Some(Place { map: "customs".into(), raid: Some("503ZMV".into()), at: Some(([x, 2.0, 3.0], 0.5)), taken: Some(4) })
    }

    #[test]
    fn a_message_is_read_back() {
        let m = Message::new("a1", " Alex\n ", 5, at(1.0));
        assert_eq!(m.name, "Alex");
        assert_eq!(Message::decode(&m.encode()), Some(m.clone()));
        assert!(m.encode().len() < 400, "fits in a relay message once encrypted");
        let gone = Message::new("a1", "Alex", 6, None);
        assert_eq!(Message::decode(&gone.encode()), Some(gone));
    }

    #[test]
    fn a_mark_goes_with_the_message() {
        let mark = |x| Mark { map: "customs".into(), raid: None, at: [x, 3.0], set: 2_000 };
        let m = Message::new("a1", "Alex", 62_000, at(1.0)).with_mark(Some(mark(7.0)));
        assert_eq!(Message::decode(&m.encode()), Some(m.clone()));
        assert_eq!(m.mark_age(), 60);
        assert!(m.encode().len() < 500, "fits in a relay message once encrypted");
        let far = Message::new("a1", "Alex", 5, None).with_mark(Some(mark(1e9)));
        assert_eq!(Message::decode(&far.encode()), None);
    }

    #[test]
    fn strange_messages_are_dropped() {
        assert_eq!(Message::decode(b"{}"), None);
        assert_eq!(Message::decode(&Message::new("a1", "Alex", 5, at(1e9)).encode()), None);
        assert_eq!(Message::decode(&Message::new("", "Alex", 5, None).encode()), None);
        assert_eq!(Message::decode(&Message::new(&"a".repeat(99), "Alex", 5, None).encode()), None);
        let other = String::from_utf8(Message::new("a1", "Alex", 5, None).encode()).unwrap().replace("\"v\":1", "\"v\":2");
        assert_eq!(Message::decode(other.as_bytes()), None, "another format");
        assert_eq!(clean_name(&"x".repeat(90)).len(), MAX_NAME);
        assert_eq!(clean_name("a\u{202E}b"), "ab");
    }
}
