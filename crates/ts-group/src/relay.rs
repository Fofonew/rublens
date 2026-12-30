//! Relay: an ntfy server (the one of the project, or the player's own).
//!
//! Two threads: one keeps a connection open and receives, the other sends. A
//! message is only sent when something happens (a screenshot, the start or the
//! end of a raid), never at regular intervals: the relays limit the messages
//! of a day.

use crate::message::Message;
use crate::roster::FORGET_SECS;
use crate::{GroupError, InviteCode, Keys};
use crossbeam_channel::{Receiver, RecvTimeoutError, Sender, bounded, unbounded};
use serde::Deserialize;
use std::io::{BufRead, BufReader, Read};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// The server says something every 45 s: silent for longer, the connection is
/// dead (computer asleep, network changed).
const SILENCE: Duration = Duration::from_secs(100);
const TIMEOUT: Duration = Duration::from_secs(15);
/// Least time between two messages sent; in between, the last one counts.
const SEND_GAP: Duration = Duration::from_secs(2);
const MAX_BACKOFF: Duration = Duration::from_secs(60);
/// Longest accepted line: a relay message is at most 4 KB.
const MAX_LINE: u64 = 64 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Status {
    #[default]
    Connecting,
    Connected,
    /// No answer from the relay; it is tried again.
    Offline,
    /// The relay refuses more messages for now (daily limit).
    Limited,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Status(Status),
    /// A message and its date (Unix, s, on the clock of this machine).
    Message(Box<Message>, i64),
}

#[derive(Clone)]
pub struct RelayConfig {
    /// `https://ntfy.example.org`.
    pub server: String,
    pub user_agent: String,
    pub code: InviteCode,
}

/// Connection to a squad. Dropping it leaves the squad.
pub struct Link {
    outbox: Option<Sender<Message>>,
    events: Receiver<Event>,
    stop: Arc<AtomicBool>,
    /// Closed when the sending thread ends.
    sent: Receiver<()>,
}

impl Link {
    /// Connects in the background. `wake` is called after each event.
    pub fn start(config: RelayConfig, wake: impl Fn() + Send + Sync + 'static) -> std::io::Result<Link> {
        let (outbox, to_send) = unbounded::<Message>();
        let (event_tx, events) = unbounded();
        let (sent_tx, sent) = bounded::<()>(0);
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let emit = move |ev| {
            let _ = event_tx.send(ev);
            wake();
        };
        std::thread::Builder::new().name("squad-send".into()).spawn(move || {
            let _sent = sent_tx;
            // Derived here: slow on purpose.
            let keys = match Keys::derive(&config.code) {
                Ok(k) => Arc::new(k),
                Err(e) => {
                    tracing::warn!("squad unavailable: {e}");
                    return emit(Event::Status(Status::Offline));
                }
            };
            let emit = Arc::new(emit);
            let relay = Arc::new(Relay::new(&config, keys));
            let receiver = (relay.clone(), emit.clone());
            let spawned =
                std::thread::Builder::new().name("squad-receive".into()).spawn(move || receiver.0.receive_all(&stopped, &*receiver.1));
            if let Err(e) = spawned {
                tracing::warn!("squad unavailable: {e}");
            }
            relay.send_all(&to_send, &*emit);
        })?;
        Ok(Link { outbox: Some(outbox), events, stop, sent })
    }

    /// A link to nowhere, for the tests: what is sent comes out here.
    #[doc(hidden)]
    pub fn detached() -> (Link, Receiver<Message>) {
        let (outbox, sent_messages) = unbounded();
        let link = Link { outbox: Some(outbox), events: crossbeam_channel::never(), stop: Arc::default(), sent: bounded(0).1 };
        (link, sent_messages)
    }

    pub fn events(&self) -> &Receiver<Event> {
        &self.events
    }

    pub fn send(&self, message: Message) {
        if let Some(outbox) = &self.outbox {
            let _ = outbox.send(message);
        }
    }

    /// Sends what is waiting, at most for `timeout`, then leaves.
    pub fn close(mut self, timeout: Duration) {
        self.outbox = None;
        let _ = self.sent.recv_timeout(timeout);
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        // The receiving thread notices at the next line of the server.
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// Line of the subscription.
#[derive(Deserialize)]
struct Line {
    #[serde(default)]
    id: String,
    #[serde(default)]
    time: i64,
    event: String,
    #[serde(default)]
    message: String,
}

struct Relay {
    keys: Arc<Keys>,
    url: String,
    agent: ureq::Agent,
}

enum SendError {
    /// Sent too much for now.
    Limited,
    Failed(String),
}

impl Relay {
    fn new(config: &RelayConfig, keys: Arc<Keys>) -> Self {
        let tls = ureq::tls::TlsConfig::builder()
            .provider(ureq::tls::TlsProvider::NativeTls)
            .root_certs(ureq::tls::RootCerts::PlatformVerifier)
            .build();
        let agent = ureq::Agent::config_builder()
            .tls_config(tls)
            .http_status_as_error(false)
            .https_only(true)
            .user_agent(&config.user_agent)
            .timeout_connect(Some(TIMEOUT))
            .timeout_recv_response(Some(TIMEOUT))
            .timeout_per_read(Some(SILENCE))
            .build()
            .into();
        Relay { url: format!("{}/{}", config.server.trim_end_matches('/'), keys.topic()), keys, agent }
    }

    fn receive_all(&self, stop: &AtomicBool, emit: &dyn Fn(Event)) {
        // What was said before we came, then what was said since the last
        // message received.
        let mut since = format!("{FORGET_SECS}s");
        let mut backoff = Duration::from_secs(2);
        while !stop.load(Ordering::Relaxed) {
            let started = Instant::now();
            let end = self.receive(&mut since, stop, emit);
            if stop.load(Ordering::Relaxed) {
                return;
            }
            // A connection that lived is opened again at once.
            if started.elapsed() > SILENCE / 2 {
                backoff = Duration::from_secs(2);
            }
            tracing::debug!("squad relay: {end}, again in {} s", backoff.as_secs());
            emit(Event::Status(Status::Offline));
            std::thread::sleep(backoff);
            backoff = (backoff * 2).min(MAX_BACKOFF);
        }
    }

    /// Reads one connection until it ends; returns why.
    fn receive(&self, since: &mut String, stop: &AtomicBool, emit: &dyn Fn(Event)) -> String {
        let request = self.agent.get(format!("{}/json", self.url)).query("since", since.as_str()).header("Accept-Encoding", "identity");
        let response = match request.call() {
            Ok(r) if r.status().as_u16() == 200 => r,
            Ok(r) => return format!("answer {}", r.status().as_u16()),
            Err(e) => return e.to_string(),
        };
        let mut reader = BufReader::new(response.into_body().into_reader());
        // Clock of this machine minus the one of the server.
        let mut offset = 0;
        let mut text = String::new();
        loop {
            text.clear();
            match reader.by_ref().take(MAX_LINE).read_line(&mut text) {
                Ok(0) => return "closed".into(),
                Ok(_) => {}
                Err(e) => return e.to_string(),
            }
            if stop.load(Ordering::Relaxed) {
                return "left".into();
            }
            let Ok(line) = serde_json::from_str::<Line>(&text) else { continue };
            match line.event.as_str() {
                "open" => {
                    offset = now() - line.time;
                    emit(Event::Status(Status::Connected));
                }
                "message" => {
                    *since = line.id;
                    let opened = self.keys.open(&line.message).ok().and_then(|b| Message::decode(&b));
                    match opened {
                        Some(m) => emit(Event::Message(Box::new(m), line.time + offset)),
                        None => tracing::debug!("squad message ignored"),
                    }
                }
                _ => {}
            }
        }
    }

    /// Sends the messages; when several wait, only the last one matters.
    fn send_all(&self, to_send: &Receiver<Message>, emit: &dyn Fn(Event)) {
        let mut pending: Option<Message> = None;
        let mut wait = SEND_GAP;
        let mut limited = false;
        loop {
            let Some(message) = pending.take().or_else(|| to_send.recv().ok()) else { return };
            let mut message = to_send.try_iter().last().unwrap_or(message);
            // It may have waited: the age of its position counts from now.
            message.sent = message.sent.max(now_ms());
            let pause = match self.send(&message) {
                Ok(()) => {
                    if std::mem::take(&mut limited) {
                        emit(Event::Status(Status::Connected));
                    }
                    wait = SEND_GAP;
                    let gap = Instant::now() + SEND_GAP;
                    while let Ok(newer) = to_send.recv_deadline(gap) {
                        pending = Some(newer);
                    }
                    continue;
                }
                Err(SendError::Limited) => {
                    if !limited {
                        tracing::warn!("squad: limit of the relay reached, positions are not sent for now");
                    }
                    limited = true;
                    emit(Event::Status(Status::Limited));
                    MAX_BACKOFF
                }
                Err(SendError::Failed(e)) => {
                    tracing::debug!("squad message not sent: {e}");
                    wait = (wait * 2).min(MAX_BACKOFF);
                    wait
                }
            };
            pending = match to_send.recv_timeout(pause) {
                Ok(newer) => Some(newer),
                Err(RecvTimeoutError::Timeout) => Some(message),
                // The player leaves: one last try, or the mates would still see
                // them in the raid.
                Err(RecvTimeoutError::Disconnected) => {
                    if !limited {
                        let _ = self.send(&message);
                    }
                    return;
                }
            };
        }
    }

    fn send(&self, message: &Message) -> Result<(), SendError> {
        let body = self.keys.seal(&message.encode()).map_err(|e: GroupError| SendError::Failed(e.to_string()))?;
        // Not forwarded to the push service of the phones.
        match self.agent.post(&self.url).header("Firebase", "no").send(body.as_str()) {
            Ok(r) if r.status().is_success() => Ok(()),
            Ok(r) if r.status().as_u16() == 429 => Err(SendError::Limited),
            Ok(r) => Err(SendError::Failed(format!("answer {}", r.status().as_u16()))),
            Err(e) => Err(SendError::Failed(e.to_string())),
        }
    }
}

fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Place;

    /// Two players on the real relay, with a random code:
    /// `cargo test -p ts-group real_relay -- --ignored --nocapture`.
    #[test]
    #[ignore = "network"]
    fn real_relay() {
        let code = InviteCode::random().unwrap();
        let config = RelayConfig { server: "https://rublens-relay.fofow.fr".into(), user_agent: "Rublens-test".into(), code };
        let place = |x| Some(Place { map: "customs".into(), raid: crate::RaidId::default(), at: Some(([x, 0.0, 0.0], 0.0)), taken: None });
        let wait = |link: &Link, member: &str, x: f32| {
            let end = Instant::now() + Duration::from_secs(20);
            while let Ok(ev) = link.events().recv_deadline(end) {
                if let Event::Message(m, at) = ev
                    && m.member == member
                    && m.place.as_ref().and_then(|p| p.at).is_some_and(|(p, _)| p[0] == x)
                {
                    return at;
                }
            }
            panic!("no message from {member}");
        };
        let a = Link::start(config.clone(), || {}).unwrap();
        a.send(Message::new("a", "A", 1, place(1.0)));
        wait(&a, "a", 1.0);
        // Comes later: receives what was said before.
        let b = Link::start(config, || {}).unwrap();
        let at = wait(&b, "a", 1.0);
        assert!((now() - at).abs() < 30, "date on our clock");
        let start = Instant::now();
        b.send(Message::new("b", "B", 1, place(2.0)));
        wait(&a, "b", 2.0);
        println!("from one player to the other: {} ms", start.elapsed().as_millis());
        // A message sent just before leaving arrives.
        b.send(Message::new("b", "B", 2, place(3.0)));
        b.close(Duration::from_secs(8));
        wait(&a, "b", 3.0);
    }
}
