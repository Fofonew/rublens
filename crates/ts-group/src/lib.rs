//! Squad: players who share an invite code see each other on the map.
//!
//! There is no Rublens server. The messages go through a public relay (ntfy,
//! open source, replaceable in the settings), which only sees a random-looking
//! topic and encrypted bytes: both the topic and the key come from the invite
//! code, which is never sent.
//!
//! - [`code`]: the invite code;
//! - [`crypto`]: topic and key from the code, authenticated encryption (CNG);
//! - [`message`]: what is said;
//! - [`roster`]: who is where, from the messages received;
//! - [`relay`]: sending and receiving, on their own threads.

pub mod code;
pub mod crypto;
pub mod message;
pub mod relay;
pub mod roster;

pub use code::InviteCode;
pub use crypto::Keys;
pub use message::{Mark, Message, Place};
pub use relay::{Event, Link, RelayConfig, Status};
pub use roster::{Member, Roster};

#[derive(Debug, thiserror::Error)]
pub enum GroupError {
    #[error("Windows cryptography: {0}")]
    Crypto(String),
    #[error("message refused")]
    Refused,
}
