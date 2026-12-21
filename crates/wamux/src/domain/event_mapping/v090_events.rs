//! The whatsapp-rust v0.9.0 events wamux types (#320). They sit apart from the
//! main match so that arm stays readable; `None` means "not one of these", and
//! the caller falls through to the Raw catch-all.

use wacore::types::events::Event;

use crate::domain::business_sync_notice::{
    chat_assignment_notice_of, device_agent_notice_of, note_edit_notice_of,
};
use crate::domain::chat_theme_event::chat_theme_update_of;
use crate::domain::username_notice::{
    own_username_notice_of, username_delete_notice_of, username_set_notice_of,
};
use crate::proto::v1::event_envelope::Event as Pb;

pub(super) fn typed_event_of(event: &Event) -> Option<Pb> {
    Some(match event {
        Event::ChatThemeUpdate(u) => Pb::ChatTheme(chat_theme_update_of(u)),
        Event::NoteEditUpdate(u) => Pb::BusinessNotice(note_edit_notice_of(u)),
        Event::DeviceAgentUpdate(u) => Pb::BusinessNotice(device_agent_notice_of(u)),
        Event::ChatAssignmentUpdate(u) => Pb::BusinessNotice(chat_assignment_notice_of(u)),
        Event::UsernameSet(u) => Pb::UsernameNotice(username_set_notice_of(u)),
        Event::UsernameDelete(u) => Pb::UsernameNotice(username_delete_notice_of(u)),
        Event::OwnUsernameUpdate(u) => Pb::UsernameNotice(own_username_notice_of(u)),
        _ => return None,
    })
}
