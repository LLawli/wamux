//! The messaging domain's inputs (#63, #115): what a send, a reaction, a status
//! or a poll vote carries once the service has taken it off the wire.
//!
//! Each type converts from its generated `pb::*` struct once, at the service
//! boundary, so `domain/` never sees the wire schema. Routing fields (`account`,
//! `to`, `chat`) are not part of these: the service resolves them first. Every
//! check a conversion makes has its own message and a fixed order, and a jid is
//! parsed and an empty id refused (#115).

pub mod key;
pub mod media;
pub mod message_range;
pub mod polls;
pub mod rich;
pub mod status;
pub mod text;

pub use key::{MessageTarget, OutgoingContext, QuotedRef};
pub use media::{DownloadableMedia, OutgoingMedia, StickerAudio, sticker_audio_of};
pub use message_range::{ChatMessageRange, RangeMessage};
pub use polls::{EncryptedVote, NewPoll, POLL_SECRET_LEN, PollVoteCast, PollVotesToTally};
pub use rich::{ContactCard, InteractiveReply, ReplyChoice};
pub use status::{StatusMedia, StatusRevoke, StatusText};
pub use text::{LinkPreview, OutgoingText};

#[cfg(test)]
mod key_tests;
#[cfg(test)]
mod media_tests;
#[cfg(test)]
mod message_range_tests;
#[cfg(test)]
mod polls_tests;
#[cfg(test)]
mod quote_chat_tests;
#[cfg(test)]
mod quoted_message_tests;
#[cfg(test)]
mod rich_tests;
#[cfg(test)]
mod status_tests;
#[cfg(test)]
mod text_tests;
