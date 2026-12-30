//! Who is where, from the messages received.

use crate::message::{Mark, Message, Place};

/// Members kept at most: a raid group is five players.
pub const MAX_MEMBERS: usize = 10;
/// A member silent for longer than this is forgotten.
pub const FORGET_SECS: i64 = 3 * 3600;
/// A raid lasts less than an hour. A member who says nothing for longer is no
/// longer in it: their program was stopped before it could tell. A position
/// older than this is from another raid.
pub const RAID_SECS: i64 = 75 * 60;

#[derive(Debug, Clone, PartialEq)]
pub struct Member {
    pub id: String,
    pub name: String,
    /// `None`: not in a raid. See [`place_at`](Self::place_at).
    pub place: Option<Place>,
    /// Date (Unix, s) of the last message.
    pub heard: i64,
    /// Date (Unix, s) of the screenshot of the last position.
    pub seen: i64,
    /// Place they show, and its date (Unix, s).
    pub mark: Option<(Mark, i64)>,
    /// Color of the member: kept as long as they are here.
    pub slot: usize,
    sent: i64,
}

impl Member {
    /// Where they are at `now` (Unix, s); `None`: not in a raid.
    pub fn place_at(&self, now: i64) -> Option<&Place> {
        self.place.as_ref().filter(|_| now - self.heard < RAID_SECS)
    }

    /// Position to draw on `map`. In another raid of the same map, the
    /// position would mislead: it is left out.
    pub fn position_on(&self, map: &str, raid: Option<&str>, now: i64) -> Option<([f32; 3], f32)> {
        let place = self.place_at(now).filter(|p| p.map == map)?;
        place.at.filter(|_| same_raid(raid, place.raid.as_deref()))
    }

    /// Are they in another raid than `raid`? `false` when one is not known.
    pub fn is_elsewhere(&self, raid: Option<&str>) -> bool {
        self.place.as_ref().is_some_and(|p| !same_raid(raid, p.raid.as_deref()))
    }

    /// Can they make use of a position in `raid`, that began at `since`? Only
    /// someone surely in another raid cannot. What was heard before this raid
    /// says nothing: past the limit of the relay, a mate receives but can no
    /// longer tell that they changed raid. Out of a raid, they may look too.
    fn may_look_at(&self, raid: Option<&str>, since: i64, now: i64) -> bool {
        let silence = now - self.heard;
        let surely_elsewhere = self.is_elsewhere(raid) && self.heard >= since && silence < RAID_SECS;
        silence < FORGET_SECS && !surely_elsewhere
    }

    /// Place they show to someone in `raid`, and its date. One set before the
    /// raid counts too.
    pub fn mark_in(&self, raid: Option<&str>) -> Option<(&Mark, i64)> {
        let (mark, date) = self.mark.as_ref()?;
        same_raid(raid, mark.raid.as_deref()).then_some((mark, *date))
    }
}

/// `false` when both raids are known and differ. The game gives each player
/// their own identifier, where only the last character is not the one of the
/// raid: `5TRTH8` and `5TRTHH` are together.
fn same_raid(a: Option<&str>, b: Option<&str>) -> bool {
    let raid = |id: &str| id.char_indices().next_back().map(|(last, _)| id[..last].to_owned());
    a.zip(b).is_none_or(|(a, b)| raid(a) == raid(b))
}

#[derive(Debug, Default)]
pub struct Roster {
    own: String,
    members: Vec<Member>,
}

impl Roster {
    /// `own`: identifier of this player, whose own messages come back from the
    /// relay.
    pub fn new(own: &str) -> Self {
        Roster { own: own.to_owned(), members: Vec::new() }
    }

    pub fn members(&self) -> &[Member] {
        &self.members
    }

    /// Is there anyone to send a position in `raid` to? The raid began at
    /// `since` (Unix, s). The relay limits the messages of a day.
    pub fn is_watched(&self, raid: Option<&str>, since: i64, now: i64) -> bool {
        self.members.iter().any(|m| m.may_look_at(raid, since, now))
    }

    /// Takes a message received at `at` (Unix, s); `true` if something changed.
    pub fn apply(&mut self, mut m: Message, at: i64) -> bool {
        if m.member == self.own {
            return false;
        }
        if m.position_age() > RAID_SECS {
            // Up to 0.15.1, an old log of the game could pass for a raid.
            m.place = None;
        }
        let seen = at.saturating_sub(m.position_age());
        let marked = at.saturating_sub(m.mark_age());
        let mark = m.mark.map(|k| (k, marked));
        let has_position = m.place.as_ref().is_some_and(|p| p.at.is_some());
        if let Some(known) = self.members.iter_mut().find(|k| k.id == m.member) {
            // Late or repeated message.
            if m.sent <= known.sent {
                return false;
            }
            known.name = m.name;
            known.place = m.place;
            known.mark = mark;
            known.heard = at;
            known.sent = m.sent;
            if has_position {
                known.seen = seen;
            }
            return true;
        }
        if self.members.len() >= MAX_MEMBERS {
            return false;
        }
        let slot = (0..MAX_MEMBERS).find(|s| self.members.iter().all(|k| k.slot != *s)).unwrap_or(0);
        self.members.push(Member { id: m.member, name: m.name, place: m.place, heard: at, seen, mark, slot, sent: m.sent });
        true
    }

    /// Drops the members silent for too long; `true` if there were any.
    pub fn forget(&mut self, now: i64) -> bool {
        let before = self.members.len();
        self.members.retain(|m| now - m.heard < FORGET_SECS);
        self.members.len() != before
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Seen for real: two players in the same raid, then in the next one.
    const MINE: &str = "5TRTH8";
    const THEIRS: &str = "5TRTHH";
    const OTHER: &str = "5TN7L4";

    fn msg(member: &str, sent: i64, place: Option<(&str, &str, f32)>) -> Message {
        let place =
            place.map(|(map, raid, x)| Place { map: map.into(), raid: Some(raid.into()), at: Some(([x, 0.0, 0.0], 0.0)), taken: None });
        Message::new(member, member, sent, place)
    }

    #[test]
    fn the_last_position_of_each_mate_is_kept() {
        let mut r = Roster::new("me");
        assert!(!r.apply(msg("me", 1, Some(("customs", THEIRS, 1.0))), 100), "our own message");
        assert!(r.apply(msg("a", 1, Some(("customs", THEIRS, 1.0))), 100));
        assert!(r.apply(msg("b", 1, Some(("customs", THEIRS, 5.0))), 101));
        assert!(r.apply(msg("a", 3, Some(("customs", THEIRS, 3.0))), 110));
        assert!(!r.apply(msg("a", 2, Some(("customs", THEIRS, 2.0))), 111), "older message, delivered late");
        assert!(!r.apply(msg("a", 3, Some(("customs", THEIRS, 9.0))), 112), "replayed message");
        let a = &r.members()[0];
        assert_eq!(a.position_on("customs", Some(MINE), 120).unwrap().0[0], 3.0);
        assert_eq!((a.seen, a.slot, r.members()[1].slot), (110, 0, 1));
    }

    #[test]
    fn an_old_position_sent_again_stays_old() {
        let mut r = Roster::new("me");
        // Clock of the sender 1 h late: only the difference counts.
        let mut m = msg("a", 10_000_000, Some(("customs", THEIRS, 1.0)));
        m.place.as_mut().unwrap().taken = Some(10_000_000 - 1_200_000);
        r.apply(m.clone(), 13_600);
        assert_eq!((r.members()[0].seen, r.members()[0].heard), (12_400, 13_600));
        (m.sent, m.place.as_mut().unwrap().taken) = (i64::MAX, Some(i64::MIN));
        r.apply(m, 13_700);
        assert!(r.members()[0].seen < 13_700, "no overflow");
    }

    #[test]
    fn the_place_shown_by_a_mate_goes_with_the_raid() {
        let mut r = Roster::new("me");
        let mark = |raid: Option<&str>| Some(Mark { map: "customs".into(), raid: raid.map(Into::into), at: [1.0, 2.0], set: 10_000 });
        r.apply(msg("a", 70_000, None).with_mark(mark(None)), 500);
        assert_eq!(r.members()[0].mark_in(Some(MINE)).unwrap().1, 440, "set a minute before");
        r.apply(msg("a", 80_000, None).with_mark(mark(Some(THEIRS))), 510);
        assert!(r.members()[0].mark_in(Some(MINE)).is_some());
        assert!(r.members()[0].mark_in(Some(OTHER)).is_none(), "another raid");
        r.apply(msg("a", 90_000, None), 520);
        assert!(r.members()[0].mark_in(None).is_none(), "taken back");
    }

    #[test]
    fn each_player_has_their_own_identifier_of_the_raid() {
        for (a, b) in [(MINE, THEIRS), (OTHER, "5TN7LT"), ("5TSBB8", "5TSBBH"), (MINE, MINE)] {
            assert!(same_raid(Some(a), Some(b)), "{a} and {b}");
        }
        for (a, b) in [(MINE, OTHER), (THEIRS, "5TN7LT"), ("5TRTH8", "5TRTJ8"), (MINE, "5TRTH"), (MINE, "")] {
            assert!(!same_raid(Some(a), Some(b)), "{a} and {b}");
        }
        assert!(same_raid(None, Some(MINE)) && same_raid(Some("é"), Some("è")), "unknown, or not cut inside a character");
    }

    #[test]
    fn a_position_is_for_the_mates_who_can_use_it() {
        let mut r = Roster::new("me");
        // Our raid began at 100.
        let watched = |r: &Roster, now: i64| r.is_watched(Some(MINE), 100, now);
        assert!(!watched(&r, 100), "alone");
        r.apply(msg("me", 1, Some(("customs", MINE, 1.0))), 100);
        assert!(!watched(&r, 100), "our own message");
        r.apply(msg("a", 1, Some(("customs", OTHER, 1.0))), 90);
        assert!(watched(&r, 110), "in the raid before, they may not be able to tell that they are here");
        r.apply(msg("a", 2, Some(("customs", OTHER, 1.0))), 120);
        assert!(!watched(&r, 130), "in another raid at the same time");
        assert!(r.is_watched(None, 100, 130), "raid not known yet");
        assert!(watched(&r, 120 + RAID_SECS), "that raid is over");
        r.apply(msg("a", 3, Some(("customs", THEIRS, 1.0))), 200);
        assert!(watched(&r, 200), "together");
        r.apply(msg("a", 4, None), 300);
        assert!(watched(&r, 300 + 2 * RAID_SECS), "out of a raid, they may look");
        assert!(!watched(&r, 300 + FORGET_SECS), "gone");
    }

    #[test]
    fn a_mate_elsewhere_is_not_drawn() {
        let mut r = Roster::new("me");
        r.apply(msg("a", 1, Some(("customs", THEIRS, 1.0))), 100);
        let a = &r.members()[0];
        assert!(a.position_on("woods", Some(MINE), 120).is_none());
        assert!(a.position_on("customs", Some(OTHER), 120).is_none(), "another raid of the same map");
        assert!(a.position_on("customs", None, 120).is_some(), "raid not known yet");
        r.apply(msg("a", 2, None), 101);
        assert!(r.members()[0].position_on("customs", Some(MINE), 120).is_none(), "back in the menu");
    }

    #[test]
    fn a_raid_nobody_ended_is_over() {
        let mut r = Roster::new("me");
        r.apply(msg("a", 1, Some(("customs", THEIRS, 1.0))), 100);
        let a = &r.members()[0];
        assert!(a.place_at(100 + 50 * 60).is_some(), "a whole raid without a screenshot");
        assert!(a.place_at(100 + RAID_SECS).is_none(), "their program was stopped");
        assert!(a.position_on("customs", Some(MINE), 100 + RAID_SECS).is_none());
        // Seen for real: a raid of three weeks ago, read in an unused install.
        let mut old = msg("a", 1_700_000_000, Some(("customs", THEIRS, 1.0)));
        old.place.as_mut().unwrap().taken = Some(0);
        r.apply(old, 200);
        assert!(r.members()[0].place_at(200).is_none());
    }

    #[test]
    fn the_silent_are_forgotten_and_the_number_is_bounded() {
        let mut r = Roster::new("me");
        for i in 0..50 {
            r.apply(msg(&format!("m{i}"), 1, None), 100 + i);
        }
        assert_eq!(r.members().len(), MAX_MEMBERS);
        assert!(!r.forget(200));
        assert!(r.forget(100 + FORGET_SECS));
        assert_eq!(r.members().len(), MAX_MEMBERS - 1);
        r.apply(msg("new", 1, None), 300);
        assert_eq!(r.members().last().unwrap().slot, 0, "takes the free color");
    }
}
