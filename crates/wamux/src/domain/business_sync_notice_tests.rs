//! #320: the Business sync events, routed through `map_event`, so each test
//! also proves the event no longer falls into the RawEvent catch-all.

#![allow(clippy::field_reassign_with_default)] // waproto structs are built by assignment

use wacore::types::events::{
    BusinessAgent, ChatAssignmentUpdate, DeviceAgentUpdate, Event, NoteEditUpdate,
};
use whatsapp_rust::Jid;
use whatsapp_rust::waproto::whatsapp::sync_action_value::NoteEditAction;
use whatsapp_rust::waproto::whatsapp::sync_action_value::note_edit_action::NoteType;

use crate::domain::event_mapping::map_event;
use crate::proto::v1 as pb;
use crate::proto::v1::business_notice::Notice;
use crate::proto::v1::event_envelope::Event as PbEvent;

const CHAT: &str = "5511999000320@s.whatsapp.net";
const DISPATCH_MS: i64 = 1_792_000_100_000;
const ACTION_MS: i64 = 1_792_000_000_321;

fn notice_of(event: &Event) -> Notice {
    match map_event(event).as_slice() {
        [PbEvent::BusinessNotice(pb::BusinessNotice { notice: Some(n) })] => n.clone(),
        other => panic!("expected one BusinessNotice, got {other:?}"),
    }
}

fn note_action() -> NoteEditAction {
    let mut action = NoteEditAction::default();
    action.r#type = Some(NoteType::STRUCTURED);
    action.chat_jid = Some(CHAT.to_string());
    action.created_at = Some(1_792_000_000);
    action.deleted = Some(false);
    action.unstructured_content = Some("ligar amanhã".to_string());
    action
}

fn note_event(action_timestamp: Option<i64>, action: NoteEditAction) -> Event {
    Event::NoteEditUpdate(
        NoteEditUpdate::builder()
            .id("note-1".to_string())
            .timestamp(wacore::time::from_millis_or_now(
                action_timestamp.unwrap_or(DISPATCH_MS),
            ))
            .maybe_action_timestamp(action_timestamp.map(wacore::time::from_millis_or_now))
            .action(Box::new(action))
            .from_full_sync(true)
            .build(),
    )
}

#[test]
fn a_note_edit_crosses_every_action_field() {
    let Notice::NoteEdit(note) = notice_of(&note_event(Some(ACTION_MS), note_action())) else {
        panic!("expected a note edit");
    };
    assert_eq!(note.id, "note-1");
    assert_eq!(note.timestamp, ACTION_MS);
    assert_eq!(note.action_timestamp, Some(ACTION_MS));
    assert_eq!(note.r#type, pb::NoteType::Structured as i32);
    assert_eq!(note.chat.expect("chat").value, CHAT);
    assert_eq!(note.created_at, Some(1_792_000_000));
    assert_eq!(note.deleted, Some(false));
    assert_eq!(note.unstructured_content.as_deref(), Some("ligar amanhã"));
    assert!(note.from_full_sync);
}

#[test]
fn a_note_edit_without_an_action_time_keeps_it_unset_and_the_rest_empty() {
    let Notice::NoteEdit(note) = notice_of(&note_event(None, NoteEditAction::default())) else {
        panic!("expected a note edit");
    };
    assert_eq!(note.timestamp, DISPATCH_MS, "the local dispatch time");
    assert_eq!(
        note.action_timestamp, None,
        "absence never reads as the epoch"
    );
    assert_eq!(note.r#type, pb::NoteType::Unspecified as i32);
    assert!(note.chat.is_none());
    assert_eq!(note.created_at, None);
    assert_eq!(note.deleted, None);
    assert_eq!(note.unstructured_content, None);
}

fn agent(device_id: Option<i32>) -> BusinessAgent {
    BusinessAgent::builder()
        .id("agent-9".to_string())
        .name("Maria".to_string())
        .maybe_device_id(device_id)
        .deleted(false)
        .is_me(true)
        .build()
}

#[test]
fn a_device_agent_update_carries_the_agent() {
    let event = Event::DeviceAgentUpdate(
        DeviceAgentUpdate::builder()
            .agent_id("agent-9".to_string())
            .agent(agent(Some(0)))
            .from_full_sync(false)
            .build(),
    );
    let Notice::DeviceAgent(update) = notice_of(&event) else {
        panic!("expected a device agent");
    };
    assert_eq!(update.agent_id, "agent-9");
    assert!(!update.from_full_sync);
    let agent = update.agent.expect("the agent");
    assert_eq!(
        (agent.id.as_str(), agent.name.as_str()),
        ("agent-9", "Maria")
    );
    assert_eq!(
        agent.device_id,
        Some(0),
        "0 is the primary device, not absent"
    );
    assert!(!agent.deleted);
    assert!(agent.is_me);
}

#[test]
fn a_hard_removed_agent_has_no_agent_and_a_missing_device_id_stays_unset() {
    let removed = Event::DeviceAgentUpdate(
        DeviceAgentUpdate::builder()
            .agent_id("agent-9".to_string())
            .from_full_sync(true)
            .build(),
    );
    let Notice::DeviceAgent(update) = notice_of(&removed) else {
        panic!("expected a device agent");
    };
    assert_eq!(update.agent_id, "agent-9");
    assert!(update.agent.is_none());

    let no_device = Event::DeviceAgentUpdate(
        DeviceAgentUpdate::builder()
            .agent_id("agent-9".to_string())
            .agent(agent(None))
            .from_full_sync(true)
            .build(),
    );
    let Notice::DeviceAgent(update) = notice_of(&no_device) else {
        panic!("expected a device agent");
    };
    assert_eq!(update.agent.expect("the agent").device_id, None);
}

fn assignment(agent_id: Option<&str>) -> Event {
    Event::ChatAssignmentUpdate(
        ChatAssignmentUpdate::builder()
            .chat_jid(CHAT.parse::<Jid>().expect("test jid parses"))
            .maybe_agent_id(agent_id.map(str::to_string))
            .from_full_sync(false)
            .build(),
    )
}

#[test]
fn a_chat_assignment_and_an_unassignment() {
    let Notice::ChatAssignment(assigned) = notice_of(&assignment(Some("agent-9"))) else {
        panic!("expected a chat assignment");
    };
    assert_eq!(assigned.chat.expect("chat").value, CHAT);
    assert_eq!(assigned.agent_id.as_deref(), Some("agent-9"));
    assert!(!assigned.from_full_sync);

    let Notice::ChatAssignment(unassigned) = notice_of(&assignment(None)) else {
        panic!("expected a chat assignment");
    };
    assert_eq!(
        unassigned.agent_id, None,
        "unassignment is unset, not empty"
    );
}
