//! What happens in the game and in the squad, followed on its own thread: it
//! goes on while the map window is hidden.

use crossbeam_channel::{Receiver, Sender, bounded, never, select, tick, unbounded};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use ts_group::{InviteCode, Link, Mark, Message, Place, RaidId, RelayConfig, Roster};
use ts_platform::game_logs::{GameWatcher, LogsFolder, Raid};
use ts_platform::screenshots::{self, FolderWatch, Shot};

/// Between two looks at the logs of the game.
const LOG_POLL: Duration = Duration::from_secs(1);
/// Between two looks for a folder that does not exist yet.
const FOLDER_RETRY: Duration = Duration::from_secs(5);
/// Time given to the last message of a member who leaves.
const GOODBYE: Duration = Duration::from_secs(4);

#[derive(Debug, Clone)]
pub struct Squad {
    pub code: InviteCode,
    pub name: String,
    pub member: String,
    pub relay_url: String,
}

pub enum Order {
    Join(Squad),
    Leave,
    /// Place shown to the squad; `None` takes it back. Its raid is filled in
    /// here.
    Mark(Option<Mark>),
    /// Folder of the game typed in the settings.
    GameDir(String),
    /// Says goodbye, then answers.
    Quit(Sender<()>),
}

pub enum Update {
    Raid(Option<Raid>),
    /// With its date.
    Shot(Shot, SystemTime),
    /// Screenshots of the raid taken before the map opened, oldest first.
    Path(Vec<(Shot, SystemTime)>),
    /// The raid of the place shown is over.
    MarkGone,
    Squad(ts_group::Event),
}

pub struct Worker {
    orders: Sender<Order>,
    updates: Receiver<Update>,
}

impl Worker {
    /// `game_dir`: folder of the game from the settings, empty to find it.
    /// `game_open` tells whether the game runs; `wake` is called after each
    /// update.
    pub fn start(
        game_dir: String,
        screenshots: Option<PathBuf>,
        game_open: fn() -> bool,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> std::io::Result<Worker> {
        let (orders, order_rx) = unbounded();
        let (update_tx, updates) = unbounded();
        let shots = screenshots.clone().map_or_else(never, |dir| watch_folder(dir, FOLDER_RETRY));
        let mut state = State {
            logs: LogsFolder::default(),
            game_dir,
            screenshots,
            game_open,
            game: GameWatcher::new(),
            raid: None,
            raid_from: 0,
            last_shot: Some(SystemTime::now()),
            position: None,
            mark: None,
            squad: None,
            mates: Roster::default(),
            held: false,
            updates: update_tx,
            wake: Arc::new(wake),
        };
        std::thread::Builder::new().name("map-live".into()).spawn(move || {
            let ticker = tick(LOG_POLL);
            state.follow_game();
            if state.raid.is_none() {
                // Known from the start: the map opens on the overview.
                state.say(Update::Raid(None));
            }
            loop {
                let squad = state.squad.as_ref().map_or_else(never, |(_, link)| link.events().clone());
                select! {
                    recv(order_rx) -> order => match order {
                        Ok(Order::Join(squad)) => state.join(squad),
                        Ok(Order::Leave) => state.leave(),
                        Ok(Order::Mark(mark)) => {
                            state.mark = mark;
                            state.announce();
                        }
                        Ok(Order::GameDir(dir)) => {
                            state.game_dir = dir;
                            state.logs.forget();
                            state.follow_game();
                        }
                        Ok(Order::Quit(done)) => {
                            state.leave();
                            let _ = done.send(());
                            return;
                        }
                        Err(_) => return,
                    },
                    recv(shots) -> _ => state.read_shot(),
                    recv(squad) -> ev => match ev {
                        Ok(ev) => state.hear(ev),
                        Err(_) => state.squad = None,
                    },
                    recv(ticker) -> _ => state.follow_game(),
                }
            }
        })?;
        Ok(Worker { orders, updates })
    }

    pub fn updates(&self) -> &Receiver<Update> {
        &self.updates
    }

    pub fn order(&self, order: Order) {
        let _ = self.orders.send(order);
    }

    /// Leaves the raid for the mates, then stops.
    pub fn quit(&self) {
        let (tx, rx) = bounded(1);
        self.order(Order::Quit(tx));
        let _ = rx.recv_timeout(GOODBYE + Duration::from_millis(500));
    }
}

/// Signals each change of the folder.
fn watch_folder(dir: PathBuf, retry: Duration) -> Receiver<()> {
    let (tx, rx) = bounded(1);
    let spawned = std::thread::Builder::new().name("map-shots".into()).spawn(move || {
        loop {
            let Some(watch) = FolderWatch::new(&dir) else {
                std::thread::sleep(retry);
                continue;
            };
            // The first screenshot may have come with the folder.
            let _ = tx.try_send(());
            while let Some(changed) = watch.wait(Duration::from_secs(60)) {
                if changed {
                    let _ = tx.try_send(());
                } else if !dir.is_dir() {
                    break;
                }
            }
        }
    });
    if let Err(e) = spawned {
        tracing::warn!("screenshots not followed: {e}");
    }
    rx
}

struct State {
    game_dir: String,
    logs: LogsFolder,
    screenshots: Option<PathBuf>,
    game_open: fn() -> bool,
    game: GameWatcher,
    raid: Option<Raid>,
    /// Date (Unix, s) it was first seen here.
    raid_from: i64,
    /// Date of the last screenshot read: only newer ones count.
    last_shot: Option<SystemTime>,
    /// Last position, and the date of its screenshot.
    position: Option<(([f32; 3], f32), SystemTime)>,
    mark: Option<Mark>,
    squad: Option<(Squad, Link)>,
    mates: Roster,
    /// The last position was not sent: nobody could use it.
    held: bool,
    updates: Sender<Update>,
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl State {
    fn say(&self, update: Update) {
        let _ = self.updates.send(update);
        (self.wake)();
    }

    fn follow_game(&mut self) {
        let Some(logs) = self.logs.get(&self.game_dir) else { return };
        self.game.poll(logs);
        // A game closed in a raid leaves its log as it was.
        let raid = self.game.raid().filter(|_| (self.game_open)()).cloned();
        if raid == self.raid {
            return;
        }
        let same = matches!((&raid, &self.raid), (Some(a), Some(b)) if a.since == b.since);
        let before = (self.place(), self.mark());
        // A place shown before the raid is where to go in it.
        let over = !same && self.raid.is_some();
        self.raid = raid;
        self.say(Update::Raid(self.raid.clone()));
        if over && self.mark.take().is_some() {
            self.say(Update::MarkGone);
        }
        if !same {
            (self.position, self.held) = (None, false);
            self.raid_from = ts_core::time::now_unix();
            if let Some(raid) = &self.raid {
                let shots = self.screenshots.as_deref().map(|d| screenshots::taken_since(d, &raid.since)).unwrap_or_default();
                self.say(Update::Path(shots.into_iter().map(|(at, shot)| (shot, at)).collect()));
                // The map may have been opened in the middle of the raid.
                self.last_shot = None;
                self.read_shot();
            }
        }
        // The relay counts the messages: only what changes for the mates.
        if (self.place(), self.mark()) != before {
            self.announce();
        }
    }

    fn read_shot(&mut self) {
        let Some((created, shot)) = self.screenshots.as_deref().and_then(|d| screenshots::newest(d, self.last_shot)) else { return };
        self.last_shot = Some(created);
        if !is_of_raid(&shot, self.raid.as_ref()) {
            return;
        }
        self.position = Some(((shot.position, shot.heading), created));
        self.say(Update::Shot(shot, created));
        self.held = true;
        self.send_held();
    }

    /// Sends the position kept, once a mate can use it. In a raid without them,
    /// the positions would use up the messages of the day.
    fn send_held(&mut self) {
        if self.held && self.mates.is_watched(&raid_id(self.raid.as_ref()), self.raid_from, ts_core::time::now_unix()) {
            self.announce();
        }
    }

    fn hear(&mut self, event: ts_group::Event) {
        self.mates.forget(ts_core::time::now_unix());
        if let ts_group::Event::Message(message, at) = &event
            && self.mates.apply((**message).clone(), *at)
        {
            self.send_held();
        }
        self.say(Update::Squad(event));
    }

    /// Tells the squad where we are.
    fn announce(&mut self) {
        self.held = false;
        let Some((squad, link)) = &self.squad else { return };
        link.send(Message::new(&squad.member, &squad.name, now_ms(), self.place()).with_mark(self.mark()));
    }

    fn mark(&self) -> Option<Mark> {
        let raid = raid_id(self.raid.as_ref());
        self.mark.clone().map(|m| Mark { raid, ..m })
    }

    fn place(&self) -> Option<Place> {
        let raid = self.raid.as_ref()?;
        let map = ts_map::meta::key_of_game_name(&raid.map)?;
        Some(Place {
            map: map.to_owned(),
            raid: raid_id(Some(raid)),
            at: self.position.map(|(at, _)| at),
            taken: self.position.map(|(_, date)| unix_ms(date)),
        })
    }

    fn join(&mut self, squad: Squad) {
        self.leave();
        self.mates = Roster::new(&squad.member);
        let config = RelayConfig { server: squad.relay_url.clone(), user_agent: ts_data::default_user_agent(), code: squad.code.clone() };
        let wake = self.wake.clone();
        match Link::start(config, move || wake()) {
            Ok(link) => {
                self.squad = Some((squad, link));
                self.announce();
            }
            Err(e) => tracing::warn!("squad unavailable: {e}"),
        }
    }

    fn leave(&mut self) {
        if let Some((squad, link)) = self.squad.take() {
            link.send(Message::new(&squad.member, &squad.name, now_ms(), None));
            link.close(GOODBYE);
        }
    }
}

/// What the mates need to know that they are in this raid too.
pub fn raid_id(raid: Option<&Raid>) -> RaidId {
    raid.map(|r| RaidId { session: r.session.clone(), short: r.id.clone() }).unwrap_or_default()
}

/// A screenshot of an earlier raid says nothing about this one.
fn is_of_raid(shot: &Shot, raid: Option<&Raid>) -> bool {
    raid.is_none_or(|r| shot.minute >= r.since)
}

pub fn now_ms() -> i64 {
    unix_ms(SystemTime::now())
}

fn unix_ms(date: SystemTime) -> i64 {
    date.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two players, the real relay: `cargo test -p rublens two_players --
    /// --ignored`.
    #[test]
    #[ignore = "network"]
    fn two_players_see_each_other() {
        let root = std::env::temp_dir().join(format!("rublens-squad-{}", std::process::id()));
        let (logs, shots) = (root.join("Logs/log_1"), root.join("Screenshots"));
        std::fs::create_dir_all(&logs).unwrap();
        std::fs::create_dir_all(&shots).unwrap();
        let line = "2026-12-29 10:07:11.000|1.4.0.1.49629|Info|application|scene preset path:maps/customs_preset.bundle rcid:x\n\
                    2026-12-29 10:07:12.000|1.4.0.1.49629|Debug|application|TRACE-NetworkGameCreate profileStatus: \
                    'Profileid: x, Status: Busy, RaidMode: Online, Ip: x, Port: 1, Location: bigmap, Sid: x, GameMode: deathmatch, shortId: ABC123'\n";
        std::fs::write(logs.join("1 application_000.log"), line).unwrap();

        let code = InviteCode::random().unwrap();
        let squad = |name: &str| Squad {
            code: code.clone(),
            name: name.into(),
            member: name.into(),
            relay_url: ts_config::settings::DEFAULT_RELAY_URL.into(),
        };
        let watcher = Worker::start(String::new(), None, || true, || {}).unwrap();
        watcher.order(Order::Join(squad("watcher")));
        let player = Worker::start(root.display().to_string(), Some(shots.clone()), || true, || {}).unwrap();
        player.order(Order::Join(squad("player")));
        let place = |wanted: &dyn Fn(&Option<Place>) -> bool| {
            let end = std::time::Instant::now() + Duration::from_secs(20);
            while let Ok(update) = watcher.updates().recv_deadline(end) {
                if let Update::Squad(ts_group::Event::Message(m, _)) = update
                    && m.member == "player"
                    && wanted(&m.place)
                {
                    return m.place;
                }
            }
            panic!("nothing from the player");
        };
        let seen = place(&|p| p.is_some()).unwrap();
        assert_eq!((seen.map.as_str(), seen.raid.short.as_deref(), seen.at), ("customs", Some("ABC123"), None));

        let taken = std::time::Instant::now();
        std::fs::write(shots.join("2026-12-29[10-20]_120.50, 1.20, -60.00_0.00000, 0.70711, 0.00000, 0.70711_1.0 (0).png"), b"").unwrap();
        let seen = place(&|p| p.as_ref().is_some_and(|p| p.at.is_some())).unwrap();
        println!("screenshot to mate: {:?}", taken.elapsed());
        assert_eq!(seen.at.unwrap().0, [120.5, 1.2, -60.0]);

        let mark = Mark { map: "customs".into(), raid: RaidId::default(), at: [10.0, -20.0], set: now_ms() };
        player.order(Order::Mark(Some(mark.clone())));
        let end = std::time::Instant::now() + Duration::from_secs(20);
        let seen = loop {
            match watcher.updates().recv_deadline(end).expect("a mark") {
                Update::Squad(ts_group::Event::Message(m, _)) if m.member == "player" && m.mark.is_some() => break m.mark.unwrap(),
                _ => {}
            }
        };
        assert_eq!(seen, Mark { raid: RaidId { session: Some("x".into()), short: Some("ABC123".into()) }, ..mark });

        player.quit();
        place(&|p| p.is_none());
        watcher.quit();
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    #[cfg(windows)]
    fn a_folder_created_with_its_first_screenshot_is_seen() {
        let dir = std::env::temp_dir().join(format!("rublens-first-shot-{}", std::process::id()));
        let changes = watch_folder(dir.clone(), Duration::from_millis(20));
        assert!(changes.recv_timeout(Duration::from_millis(100)).is_err());
        for _ in 0..2 {
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("shot.png"), "").unwrap();
            // Until the watch is in place, whatever comes with the folder.
            assert!(changes.recv_timeout(Duration::from_secs(5)).is_ok());
            while changes.recv_timeout(Duration::from_millis(200)).is_ok() {}
            // Deleted, then created again.
            std::fs::remove_dir_all(&dir).unwrap();
            while changes.recv_timeout(Duration::from_millis(200)).is_ok() {}
        }
    }

    #[test]
    fn a_position_waits_for_a_mate_who_can_use_it() {
        let root = std::env::temp_dir().join(format!("rublens-held-{}", std::process::id()));
        let (logs, shots) = (root.join("Logs/log_1"), root.join("Screenshots"));
        std::fs::create_dir_all(&logs).unwrap();
        std::fs::create_dir_all(&shots).unwrap();
        let enter = |id: &str, minute: &str| {
            use std::io::Write;
            let lines = format!(
                "2026-12-29 {minute}:11.000|1.4.0.1.49629|Info|application|scene preset path:maps/woods_preset.bundle rcid:x\n\
                 2026-12-29 {minute}:12.000|1.4.0.1.49629|Debug|application|TRACE-NetworkGameCreate profileStatus: \
                 'Profileid: x, Location: Woods, Sid: s-{id}, shortId: {id}'\n"
            );
            let log = std::fs::OpenOptions::new().create(true).append(true).open(logs.join("1 application_000.log"));
            log.unwrap().write_all(lines.as_bytes()).unwrap();
        };
        let (link, sent) = Link::detached();
        let squad = Squad { code: InviteCode::random().unwrap(), name: "Me".into(), member: "me".into(), relay_url: String::new() };
        let mut state = State {
            game_dir: root.display().to_string(),
            logs: LogsFolder::default(),
            screenshots: Some(shots.clone()),
            game_open: || true,
            game: GameWatcher::new(),
            raid: None,
            raid_from: 0,
            last_shot: None,
            position: None,
            mark: None,
            squad: Some((squad, link)),
            mates: Roster::new("me"),
            held: false,
            updates: unbounded().0,
            wake: Arc::new(|| {}),
        };
        // Raid and `x` of each message sent.
        let left = || {
            let of = |m: Message| {
                m.place.map(|p| {
                    let short = p.raid.short.unwrap_or_default();
                    assert_eq!(p.raid.session, Some(format!("s-{short}")), "the session goes with it");
                    (short, p.at.map(|(at, _)| at[0]))
                })
            };
            sent.try_iter().map(of).collect::<Vec<_>>()
        };
        let said = |id: &str, x: Option<f32>| Some((id.to_owned(), x));
        let mut count = 0;
        let mut hear = |state: &mut State, raid: &str, ago: i64| {
            count += 1;
            let place = Place { map: "woods".into(), raid: RaidId { session: None, short: Some(raid.into()) }, at: None, taken: None };
            let message = Message::new("mate", "Mate", count, Some(place));
            state.hear(ts_group::Event::Message(Box::new(message), ts_core::time::now_unix() - ago));
        };
        let shoot = |state: &mut State, minute: &str, x: u32| {
            let name = format!("2026-12-29[{minute}]_{x}.50, 1.20, -60.00_0.00000, 0.70711, 0.00000, 0.70711_1.0 (0).png");
            std::fs::write(shots.join(name), b"").unwrap();
            state.last_shot = None;
            state.read_shot();
            // Only the newest one is read: the next must be the only one.
            std::fs::remove_dir_all(&shots).unwrap();
            std::fs::create_dir_all(&shots).unwrap();
        };

        enter("5TRTH8", "10:07");
        state.follow_game();
        assert_eq!(left(), [said("5TRTH8", None)], "the start of a raid is always sent");
        shoot(&mut state, "10-20", 1);
        assert!(left().is_empty(), "alone");
        hear(&mut state, "5TN7LT", 0);
        assert!(left().is_empty(), "a mate in another raid");
        hear(&mut state, "5TRTHH", 0);
        assert_eq!(left(), [said("5TRTH8", Some(1.5))], "a mate comes in the raid: they get the last position");
        hear(&mut state, "5TRTHH", 0);
        assert!(left().is_empty(), "sent once");
        shoot(&mut state, "10-21", 2);
        assert_eq!(left(), [said("5TRTH8", Some(2.5))], "at once from now on");

        // The next raid. The mate cannot send any more: last heard in the
        // raid before.
        state.mates = Roster::new("me");
        hear(&mut state, "5TRTHH", 60);
        enter("5TN7L4", "10:40");
        state.follow_game();
        assert_eq!(left(), [said("5TN7L4", None)]);
        shoot(&mut state, "10-45", 3);
        assert_eq!(left(), [said("5TN7L4", Some(3.5))], "they still get the positions");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn screenshots_of_an_earlier_raid_are_ignored() {
        let shot = |minute: &str| Shot { minute: minute.into(), position: [0.0; 3], heading: 0.0 };
        let raid = Raid { since: "2026-12-29 10:07".into(), ..Raid::default() };
        assert!(!is_of_raid(&shot("2026-12-29 10:06"), Some(&raid)));
        assert!(is_of_raid(&shot("2026-12-29 10:07"), Some(&raid)));
        assert!(is_of_raid(&shot("2026-12-30 00:01"), Some(&raid)), "past midnight");
        assert!(is_of_raid(&shot("2026-12-29 10:06"), None));
    }
}
