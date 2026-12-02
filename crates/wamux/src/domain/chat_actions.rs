//! Chat-action relays: star/archive/pin/mute/delete a chat or message. Each is
//! a thin wrapper over `client.chat_actions()`; the lib syncs these mutations
//! across the account's linked devices. No policy lives here (the core never
//! invents a mute duration or decides what "archived" means).

use wamux_types::{ChatMessageRange, Jid, MessageTarget};
use whatsapp_rust::Client;
use whatsapp_rust::waproto::protobuf::MessageField;
use whatsapp_rust::waproto::whatsapp as wa;

use crate::domain::chat_message_range::lib_message_range;
use crate::domain::messaging::message_ref_of;
use crate::error::{WamuxError, client_err};

/// Star or unstar a single message. The message-locating fields all come off
/// the `MessageTarget`: a DM has no participant (relayed as `None`, never an
/// empty JID), exactly as `wa_message_key` treats it elsewhere.
pub async fn star_message(
    client: &Client,
    target: &MessageTarget,
    starred: bool,
) -> Result<(), WamuxError> {
    let message_ref = message_ref_of(target)?;
    let actions = client.chat_actions();
    let result = if starred {
        actions.star_message(&message_ref).await
    } else {
        actions.unstar_message(&message_ref).await
    };
    result.map_err(client_err)
}

/// Archive or unarchive a chat. The range is the edge's, relayed as given:
/// the phone ignores an archive whose mutation carries none (measured live,
/// #266), and the core keeps no history to build one.
pub async fn archive_chat(
    client: &Client,
    chat: Jid,
    archived: bool,
    range: Option<&ChatMessageRange>,
) -> Result<(), WamuxError> {
    let lib_range = range.map(lib_message_range).transpose()?;
    let actions = client.chat_actions();
    let result = if archived {
        actions.archive_chat(chat.as_lib(), lib_range).await
    } else {
        actions.unarchive_chat(chat.as_lib(), lib_range).await
    };
    result.map_err(client_err)
}

pub async fn pin_chat(client: &Client, chat: Jid, pinned: bool) -> Result<(), WamuxError> {
    let actions = client.chat_actions();
    let result = if pinned {
        actions.pin_chat(chat.as_lib()).await
    } else {
        actions.unpin_chat(chat.as_lib()).await
    };
    result.map_err(client_err)
}

/// Mute (indefinite or until a timestamp) or unmute. `mute_until_ms <= 0` with
/// `muted` means indefinite. A non-future timestamp is the lib's to reject
/// (`AppStateError::InvalidRequest`); `client_err` maps it to InvalidArgument
/// with the lib's reason (#101). The core supplies no clock, decides no duration.
pub async fn mute_chat(
    client: &Client,
    chat: Jid,
    muted: bool,
    mute_until_ms: i64,
) -> Result<(), WamuxError> {
    let actions = client.chat_actions();
    let result = if !muted {
        actions.unmute_chat(chat.as_lib()).await
    } else if mute_until_ms > 0 {
        actions.mute_chat_until(chat.as_lib(), mute_until_ms).await
    } else {
        actions.mute_chat(chat.as_lib()).await
    };
    result.map_err(client_err)
}

/// Mark the chat read on this account's own linked devices. No receipt leaves
/// for anybody else -- that is `messaging::mark_read` (#20).
///
/// The official app does both, and an edge that wants both composes them. The
/// core does not compose them for it, because bundling would leave no way to
/// ask for one alone. The range is the edge's, relayed as given (#266).
pub async fn mark_chat_read(
    client: &Client,
    chat: &Jid,
    range: Option<&ChatMessageRange>,
) -> Result<(), WamuxError> {
    let lib_range = range.map(lib_message_range).transpose()?;
    client
        .chat_actions()
        .mark_chat_as_read(chat.as_lib(), true, lib_range)
        .await
        .map_err(client_err)
}

/// Mark a chat unread. The symmetric twin of `mark_chat_read`, kept apart
/// because flipping MarkChatRead's proto3-default `read` bool would silently
/// change the existing RPC's meaning. The range is the edge's, relayed as given.
pub async fn mark_unread(
    client: &Client,
    chat: &Jid,
    range: Option<&ChatMessageRange>,
) -> Result<(), WamuxError> {
    let lib_range = range.map(lib_message_range).transpose()?;
    client
        .chat_actions()
        .mark_chat_as_read(chat.as_lib(), false, lib_range)
        .await
        .map_err(client_err)
}

/// Delete a whole chat locally. Distinct from `messaging::delete_message`
/// (revoke one message for everyone). `delete_media` and the edge's range
/// relay verbatim (#266).
pub async fn delete_chat(
    client: &Client,
    chat: Jid,
    delete_media: bool,
    range: Option<&ChatMessageRange>,
) -> Result<(), WamuxError> {
    let lib_range = range.map(lib_message_range).transpose()?;
    client
        .chat_actions()
        .delete_chat(chat.as_lib(), delete_media, lib_range)
        .await
        .map_err(client_err)
}

/// Replace the account's favorite chats with `chats`, in order (#267).
/// Favorites is one `Set` for the whole account that the next one replaces,
/// so this sends the list, never a toggle: the core keeps no list to toggle
/// against. An empty slice is the "no favorites" list, with the action present.
pub async fn set_favorites(client: &Client, chats: &[Jid]) -> Result<(), WamuxError> {
    // The lib's typed helpers stamp with `runtime.wall_time_millis()`, which is
    // crate-private; `wacore::time::now_millis` is the same clock.
    let value = favorites_value(chats, wacore::time::now_millis());
    client
        .send_app_state_action(&whatsapp_rust::schemas::FAVORITES, &[], &value)
        .await
        .map_err(client_err)
}

/// The `SyncActionValue` for a favorites `Set`. The action is present even for
/// an empty list: the lib reads an absent action as malformed on the way in.
fn favorites_value(chats: &[Jid], timestamp_millis: i64) -> wa::SyncActionValue {
    let mut action = wa::sync_action_value::FavoritesAction::default();
    action.favorites = chats.iter().map(favorite_of).collect();
    let mut value = wa::SyncActionValue::default();
    value.favorites_action = MessageField::some(action);
    value.timestamp = Some(timestamp_millis);
    value
}

fn favorite_of(chat: &Jid) -> wa::sync_action_value::favorites_action::Favorite {
    let mut favorite = wa::sync_action_value::favorites_action::Favorite::default();
    favorite.id = Some(chat.to_string());
    favorite
}
