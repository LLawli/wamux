//! A request's `ChatMessageRange` as the library's `SyncActionMessageRange`
//! (#266). The phone ignores an archive whose mutation carries no range
//! (measured live), and the core keeps no history to build one, so it relays
//! the edge's: ms into the protocol's seconds, the keys as the request names
//! them, in its order.

use wamux_types::ChatMessageRange;
use whatsapp_rust::{SyncActionMessageRange, message_range};

use crate::domain::messaging::message_ref_of;
use crate::domain::wire_time::seconds_from_millis;
use crate::error::WamuxError;

/// Built with the library's own `message_range`, so the key shape is the one
/// every other mutation uses. A key the library refuses is `InvalidArgument`.
pub(crate) fn lib_message_range(
    range: &ChatMessageRange,
) -> Result<SyncActionMessageRange, WamuxError> {
    let messages = range
        .messages
        .iter()
        .map(|message| {
            let reference = message_ref_of(&message.target)?;
            Ok((reference, seconds_from_millis(message.timestamp_ms)))
        })
        .collect::<Result<Vec<_>, WamuxError>>()?;
    Ok(message_range(
        seconds_from_millis(range.last_message_ms),
        range.last_system_message_ms.map(seconds_from_millis),
        messages,
    ))
}

#[cfg(test)]
#[path = "chat_message_range_tests.rs"]
mod tests;
