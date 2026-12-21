//! #320: the username notifications, routed through `map_event`, so each test
//! also proves the event no longer falls into the RawEvent catch-all.

use wacore::types::events::{
    Event, OwnUsernameInfo, OwnUsernameUpdate, UsernameDelete, UsernameSet,
};
use whatsapp_rust::Jid;

use crate::domain::event_mapping::map_event;
use crate::proto::v1 as pb;
use crate::proto::v1::event_envelope::Event as PbEvent;
use crate::proto::v1::username_notice::Notice;

const LID: &str = "169815004184633@lid";
const SERVER: &str = "s.whatsapp.net";

fn lib(value: &str) -> Jid {
    value.parse().expect("test jid parses")
}

fn notice_of(event: &Event) -> Notice {
    match map_event(event).as_slice() {
        [PbEvent::UsernameNotice(pb::UsernameNotice { notice: Some(n) })] => n.clone(),
        other => panic!("expected one UsernameNotice, got {other:?}"),
    }
}

#[test]
fn a_username_set_crosses_every_field() {
    let event = Event::UsernameSet(
        UsernameSet::builder()
            .lid(lib(LID))
            .username("maria.silva".to_string())
            .from(lib(SERVER))
            .stanza_id("3EB0USER320".to_string())
            .offline("1".to_string())
            .build(),
    );
    let Notice::Set(set) = notice_of(&event) else {
        panic!("expected a username set");
    };
    assert_eq!(set.lid.expect("lid").value, LID);
    assert_eq!(set.username, "maria.silva");
    assert_eq!(set.from.expect("from").value, SERVER);
    assert_eq!(set.stanza_id.as_deref(), Some("3EB0USER320"));
    assert_eq!(set.offline.as_deref(), Some("1"));
}

#[test]
fn a_username_set_without_the_optional_fields_leaves_them_unset() {
    let event = Event::UsernameSet(
        UsernameSet::builder()
            .lid(lib(LID))
            .username("maria.silva".to_string())
            .build(),
    );
    let Notice::Set(set) = notice_of(&event) else {
        panic!("expected a username set");
    };
    assert!(set.from.is_none());
    assert_eq!(set.stanza_id, None);
    assert_eq!(set.offline, None);
}

fn deleted(display_name: Option<&str>) -> Event {
    Event::UsernameDelete(
        UsernameDelete::builder()
            .lid(lib(LID))
            .maybe_display_name(display_name.map(str::to_string))
            .build(),
    )
}

#[test]
fn a_username_delete_with_and_without_a_display_name() {
    let Notice::Delete(with) = notice_of(&deleted(Some("Maria"))) else {
        panic!("expected a username delete");
    };
    assert_eq!(with.lid.expect("lid").value, LID);
    assert_eq!(with.display_name.as_deref(), Some("Maria"));

    let Notice::Delete(without) = notice_of(&deleted(None)) else {
        panic!("expected a username delete");
    };
    assert_eq!(without.display_name, None, "absent is not an empty name");
}

fn own(info: Option<OwnUsernameInfo>) -> Event {
    Event::OwnUsernameUpdate(
        OwnUsernameUpdate::builder()
            .lid(lib(LID))
            .maybe_info(info)
            .build(),
    )
}

#[test]
fn the_own_username_carries_its_settings() {
    let info = OwnUsernameInfo::builder()
        .username("maria.silva".to_string())
        .state("ACTIVE".to_string())
        .key("1234".to_string())
        .context("REVOKED".to_string())
        .build();
    let Notice::Own(update) = notice_of(&own(Some(info))) else {
        panic!("expected an own username update");
    };
    assert_eq!(update.lid.expect("lid").value, LID);
    let info = update.info.expect("the settings");
    assert_eq!(info.username.as_deref(), Some("maria.silva"));
    assert_eq!(info.state.as_deref(), Some("ACTIVE"));
    assert_eq!(info.key.as_deref(), Some("1234"));
    assert_eq!(info.context.as_deref(), Some("REVOKED"));
}

#[test]
fn the_own_username_without_settings_says_the_server_left_them_out() {
    let Notice::Own(none) = notice_of(&own(None)) else {
        panic!("expected an own username update");
    };
    assert!(none.info.is_none());

    let removed = OwnUsernameInfo::default();
    let Notice::Own(removed) = notice_of(&own(Some(removed))) else {
        panic!("expected an own username update");
    };
    let info = removed.info.expect("empty settings are still settings");
    assert_eq!(info.username, None, "a removed username is unset");
}
