//! Username notifications: another account set or removed one, or this
//! account's own changed (#320).

use wacore::types::events::{OwnUsernameInfo, OwnUsernameUpdate, UsernameDelete, UsernameSet};
use wamux_types::{relay_lib_jid, relay_optional_lib_jid};

use crate::proto::v1 as pb;
use crate::proto::v1::username_notice::Notice;

/// Every field as the library gave it: nothing absent becomes empty.
pub fn username_set_notice_of(update: &UsernameSet) -> pb::UsernameNotice {
    notice(Notice::Set(pb::UsernameSet {
        lid: relay_lib_jid(&update.lid),
        username: update.username.clone(),
        from: relay_optional_lib_jid(update.from.as_ref()),
        stanza_id: update.stanza_id.clone(),
        offline: update.offline.clone(),
    }))
}

pub fn username_delete_notice_of(update: &UsernameDelete) -> pb::UsernameNotice {
    notice(Notice::Delete(pb::UsernameDelete {
        lid: relay_lib_jid(&update.lid),
        display_name: update.display_name.clone(),
        from: relay_optional_lib_jid(update.from.as_ref()),
        stanza_id: update.stanza_id.clone(),
        offline: update.offline.clone(),
    }))
}

pub fn own_username_notice_of(update: &OwnUsernameUpdate) -> pb::UsernameNotice {
    notice(Notice::Own(pb::OwnUsernameUpdate {
        lid: relay_lib_jid(&update.lid),
        info: update.info.as_ref().map(own_username_info_of),
        from: relay_optional_lib_jid(update.from.as_ref()),
        stanza_id: update.stanza_id.clone(),
        offline: update.offline.clone(),
    }))
}

fn own_username_info_of(info: &OwnUsernameInfo) -> pb::OwnUsernameInfo {
    pb::OwnUsernameInfo {
        username: info.username.clone(),
        state: info.state.clone(),
        key: info.key.clone(),
        context: info.context.clone(),
    }
}

fn notice(notice: Notice) -> pb::UsernameNotice {
    pb::UsernameNotice {
        notice: Some(notice),
    }
}

#[cfg(test)]
#[path = "username_notice_tests.rs"]
mod tests;
