//! What the members of a squad tell each other.

use serde::{Deserialize, Serialize};

/// Longest name shown on the map.
pub const MAX_NAME: usize = 20;
const VERSION: u8 = 1;
/// Farther than any map: a position beyond is not one.
const MAX_COORDINATE: f32 = 20_000.0;

/// What tells a raid from another. Everything unknown: any raid.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RaidId {
    /// Session on the server, the same for all its players. Not sent up to
    /// 0.20.2.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// Short identifier, as the game gives it to this member. It looks like the
    /// one of a mate in the same raid, but is not the same.
    #[serde(default, rename = "raid", skip_serializing_if = "Option::is_none")]
    pub short: Option<String>,
}

impl RaidId {
    /// Can they be the same raid? `false` only if nothing they both know agrees.
    pub fn may_be(&self, other: &RaidId) -> bool {
        // Seen in the same raid: `5TRTH8` and `5TRTHH`, `5K7RKB` and `5K7R4M`.
        let start = |id: &str| id.char_indices().rev().nth(1).map(|(end, _)| id[..end].to_owned());
        let session = self.session.as_ref().zip(other.session.as_ref()).map(|(a, b)| a == b);
        let short = self.short.as_ref().zip(other.short.as_ref()).map(|(a, b)| start(a) == start(b));
        match (session, short) {
            (None, None) => true,
            _ => session == Some(true) || short == Some(true),
        }
    }

    fn is_sound(&self) -> bool {
        let sound = |s: &str, longest: usize| !s.is_empty() && s.len() <= longest && s.bytes().all(|b| b.is_ascii_graphic());
        self.session.as_deref().is_none_or(|s| sound(s, 100)) && self.short.as_deref().is_none_or(|s| sound(s, 40))
    }
}

/// Where a member is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Place {
    /// Map, as tarkov.dev names it.
    pub map: String,
    #[serde(flatten)]
    pub raid: RaidId,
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
    /// Raid it was set for; unknown out of a raid.
    #[serde(flatten)]
    pub raid: RaidId,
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
            short(&p.map) && p.raid.is_sound() && p.at.is_none_or(|(xyz, heading)| heading.is_finite() && xyz.iter().all(near))
        });
        let mark_ok = m.mark.as_ref().is_none_or(|k| short(&k.map) && k.raid.is_sound() && k.at.iter().all(near));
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

    const SESSION: &str = "xx-abc01lgs001_0123456789abcdef01234567_01.01.26_00-00-00";

    fn at(x: f32) -> Option<Place> {
        let raid = RaidId { session: Some(SESSION.into()), short: Some("503ZMV".into()) };
        Some(Place { map: "customs".into(), raid, at: Some(([x, 2.0, 3.0], 0.5)), taken: Some(4) })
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
        let mark = |x| Mark { map: "customs".into(), raid: RaidId::default(), at: [x, 3.0], set: 2_000 };
        let m = Message::new("a1", "Alex", 62_000, at(1.0)).with_mark(Some(mark(7.0)));
        assert_eq!(Message::decode(&m.encode()), Some(m.clone()));
        assert_eq!(m.mark_age(), 60);
        assert!(m.encode().len() < 500, "fits in a relay message once encrypted");
        let far = Message::new("a1", "Alex", 5, None).with_mark(Some(mark(1e9)));
        assert_eq!(Message::decode(&far.encode()), None);
    }

    #[test]
    fn players_of_one_raid_are_together() {
        let id = |session: &str, short: &str| {
            let known = |s: &str| Some(s.to_owned()).filter(|s| !s.is_empty());
            RaidId { session: known(session), short: known(short) }
        };
        // All seen for real, two players each time.
        for (a, b) in [("5TRTH8", "5TRTHH"), ("5TN7L4", "5TN7LT"), ("5TSBB8", "5TSBBH"), ("5K05HF", "5K05HS"), ("5K7RKB", "5K7R4M")] {
            assert!(id("", a).may_be(&id("", b)), "{a} and {b}, before the session was sent");
        }
        assert!(!id("", "5TRTH8").may_be(&id("", "5TN7L4")), "two raids");
        assert!(id("s1", "5TRTH8").may_be(&id("s1", "9ABCDE")), "the session is enough");
        assert!(id("s1", "5TRTH8").may_be(&id("", "5TRTHH")), "with someone who did not update");
        assert!(!id("s1", "5TRTH8").may_be(&id("s2", "5TN7L4")), "two sessions");
        assert!(!id("s1", "").may_be(&id("s2", "")));
        // Until the session is seen to be the same for two real players.
        assert!(id("s1", "5TRTH8").may_be(&id("s2", "5TRTHH")), "the short one is enough too");
        assert!(id("", "").may_be(&id("s1", "5TRTH8")) && id("s1", "").may_be(&id("", "5TRTH8")), "not known yet");
        assert!(id("", "é").may_be(&id("", "è")) && !id("", "aéé").may_be(&id("", "béé")), "not cut inside a character");
    }

    #[test]
    fn a_message_of_the_version_before_is_read() {
        let old = r#"{"v":1,"member":"a1","name":"Alex","sent":5,"place":{"map":"customs","raid":"5K7R4M"},"mark":{"map":"customs","at":[1.0,2.0],"set":4}}"#;
        let m = Message::decode(old.as_bytes()).unwrap();
        assert_eq!(m.place.unwrap().raid, RaidId { session: None, short: Some("5K7R4M".into()) });
        assert_eq!(m.mark.unwrap().raid, RaidId::default());
        // The version before still finds the short identifier in ours.
        let ours: serde_json::Value = serde_json::from_slice(&Message::new("a1", "Alex", 5, at(1.0)).encode()).unwrap();
        assert_eq!((&ours["place"]["raid"], &ours["place"]["session"]), (&"503ZMV".into(), &SESSION.into()));
        let mut far = at(1.0);
        far.as_mut().unwrap().raid.session = Some("x".repeat(101));
        assert_eq!(Message::decode(&Message::new("a1", "Alex", 5, far).encode()), None);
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
