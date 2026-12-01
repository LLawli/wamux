//! The range of messages an app-state chat action covers (#266): archive,
//! mark read or unread, delete. WhatsApp's phone ignores an archive that
//! carries none, and the core keeps no history to build one, so the edge
//! supplies it. Times are the contract's ms; the daemon turns them into the
//! seconds the protocol counts in.

use wamux_proto::v1 as pb;

use crate::error::WamuxError;
use crate::messaging::key::MessageTarget;

/// A request's range once taken off the wire. Mirrors the library's
/// `message_range(last, last_system, [(message, ts)])`, which needs every
/// time but the system one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChatMessageRange {
    pub last_message_ms: i64,
    pub last_system_message_ms: Option<i64>,
    pub messages: Vec<RangeMessage>,
}

/// One message the range names, with its time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RangeMessage {
    pub target: MessageTarget,
    pub timestamp_ms: i64,
}

impl ChatMessageRange {
    /// An unset range is `None`, relayed as no range. A set one needs
    /// `last_message_timestamp`, and each message its `key` and `timestamp`;
    /// a missing one is `InvalidArgument` naming the field and the shape.
    pub fn from_proto(range: Option<pb::SyncMessageRange>) -> Result<Option<Self>, WamuxError> {
        let Some(range) = range else {
            return Ok(None);
        };
        let last_message_ms = range.last_message_timestamp.ok_or_else(|| {
            WamuxError::InvalidArgument(
                "message_range.last_message_timestamp is required when message_range is set; \
                 expected the chat's last message time in ms"
                    .to_owned(),
            )
        })?;
        let messages = range
            .messages
            .into_iter()
            .enumerate()
            .map(|(index, message)| RangeMessage::from_proto(index, message))
            .collect::<Result<Vec<RangeMessage>, WamuxError>>()?;
        Ok(Some(Self {
            last_message_ms,
            last_system_message_ms: range.last_system_message_timestamp,
            messages,
        }))
    }
}

impl RangeMessage {
    fn from_proto(index: usize, message: pb::SyncRangeMessage) -> Result<Self, WamuxError> {
        let key = message.key.ok_or_else(|| {
            missing_message_field(index, "key", "the key of a message in the range")
        })?;
        let timestamp_ms = message
            .timestamp
            .ok_or_else(|| missing_message_field(index, "timestamp", "the message time in ms"))?;
        Ok(Self {
            target: MessageTarget::try_from(key)?,
            timestamp_ms,
        })
    }
}

fn missing_message_field(index: usize, field: &str, expected: &str) -> WamuxError {
    WamuxError::InvalidArgument(format!(
        "message_range.messages[{index}].{field} is required; expected {expected}"
    ))
}
