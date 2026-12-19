//! WhatsApp Business changes synced from a linked device: contact notes,
//! device agents and chat assignments (#320).

use wacore::types::events::{
    BusinessAgent, ChatAssignmentUpdate, DeviceAgentUpdate, NoteEditUpdate,
};
use wamux_types::{relay_lib_jid, relay_optional_lib_jid};
use whatsapp_rust::Jid;
use whatsapp_rust::waproto::whatsapp::sync_action_value::NoteEditAction;
use whatsapp_rust::waproto::whatsapp::sync_action_value::note_edit_action::NoteType;

use crate::proto::v1 as pb;
use crate::proto::v1::business_notice::Notice;

pub fn note_edit_notice_of(update: &NoteEditUpdate) -> pb::BusinessNotice {
    let action: &NoteEditAction = &update.action;
    notice(Notice::NoteEdit(pb::NoteEdit {
        id: update.id.clone(),
        timestamp: update.timestamp.as_millis(),
        // Unset, never the epoch, when the mutation carried no time.
        action_timestamp: update.action_timestamp.map(|time| time.as_millis()),
        r#type: note_type_of(action.r#type) as i32,
        chat: note_chat_of(action.chat_jid.as_deref()),
        created_at: action.created_at,
        deleted: action.deleted,
        unstructured_content: action.unstructured_content.clone(),
        from_full_sync: update.from_full_sync,
    }))
}

fn note_type_of(note_type: Option<NoteType>) -> pb::NoteType {
    match note_type {
        Some(NoteType::UNSTRUCTURED) => pb::NoteType::Unstructured,
        Some(NoteType::STRUCTURED) => pb::NoteType::Structured,
        _ => pb::NoteType::Unspecified,
    }
}

/// A chat the library cannot parse stays unset rather than crossing as text
/// the edge could not use as a jid.
fn note_chat_of(chat_jid: Option<&str>) -> Option<pb::Jid> {
    let parsed: Option<Jid> = chat_jid.and_then(|value| value.parse().ok());
    relay_optional_lib_jid(parsed.as_ref())
}

pub fn device_agent_notice_of(update: &DeviceAgentUpdate) -> pb::BusinessNotice {
    notice(Notice::DeviceAgent(pb::DeviceAgentUpdate {
        agent_id: update.agent_id.clone(),
        agent: update.agent.as_ref().map(business_agent_of),
        from_full_sync: update.from_full_sync,
    }))
}

fn business_agent_of(agent: &BusinessAgent) -> pb::BusinessAgent {
    pb::BusinessAgent {
        id: agent.id.clone(),
        name: agent.name.clone(),
        device_id: agent.device_id,
        deleted: agent.deleted,
        is_me: agent.is_me,
    }
}

pub fn chat_assignment_notice_of(update: &ChatAssignmentUpdate) -> pb::BusinessNotice {
    notice(Notice::ChatAssignment(pb::ChatAssignmentUpdate {
        chat: relay_lib_jid(&update.chat_jid),
        agent_id: update.agent_id.clone(),
        from_full_sync: update.from_full_sync,
    }))
}

fn notice(notice: Notice) -> pb::BusinessNotice {
    pb::BusinessNotice {
        notice: Some(notice),
    }
}

#[cfg(test)]
#[path = "business_sync_notice_tests.rs"]
mod tests;
