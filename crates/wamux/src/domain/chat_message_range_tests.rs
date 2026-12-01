//! `lib_message_range` and `seconds_from_millis` (#266): the edge's range in
//! ms becomes the protocol's seconds, keys kept as the request named them.

use wamux_types::{ChatMessageRange, Jid, MessageId, MessageTarget, RangeMessage};

use super::lib_message_range;
use crate::domain::wire_time::{millis_from_signed_seconds, seconds_from_millis};

const PHONE: &str = "5511999999999@s.whatsapp.net";
const GROUP: &str = "120363001234567890@g.us";
const AUTHOR: &str = "5511777777777@s.whatsapp.net";

fn target(chat: &str, id: &str, from_me: bool, participant: Option<&str>) -> MessageTarget {
    MessageTarget {
        chat: Jid::parse(chat).expect("chat"),
        id: MessageId::new(id.to_string()).expect("id"),
        from_me,
        participant: participant.map(|p| Jid::parse(p).expect("participant")),
    }
}

#[test]
fn seconds_from_millis_floors() {
    assert_eq!(seconds_from_millis(1_796_148_537_000), 1_796_148_537);
    assert_eq!(seconds_from_millis(1_796_148_537_999), 1_796_148_537);
    assert_eq!(seconds_from_millis(0), 0);
    assert_eq!(seconds_from_millis(-1), -1);
    assert_eq!(seconds_from_millis(-1000), -1);
    assert_eq!(seconds_from_millis(-1001), -2);
    // A time read off an event comes back as the same second.
    assert_eq!(
        seconds_from_millis(millis_from_signed_seconds(1_796_148_537)),
        1_796_148_537
    );
}

#[test]
fn lib_range_converts_millis_to_seconds() {
    let range = ChatMessageRange {
        last_message_ms: 1_796_148_537_500,
        last_system_message_ms: Some(1_796_000_000_000),
        messages: vec![RangeMessage {
            target: target(PHONE, "3EB0ONE", true, None),
            timestamp_ms: 1_796_148_537_000,
        }],
    };
    let lib = lib_message_range(&range).expect("valid range");
    assert_eq!(lib.last_message_timestamp, Some(1_796_148_537));
    assert_eq!(lib.last_system_message_timestamp, Some(1_796_000_000));
    assert_eq!(lib.messages.len(), 1);
    assert_eq!(lib.messages[0].timestamp, Some(1_796_148_537));
}

#[test]
fn lib_range_keeps_key_order_participant_and_from_me() {
    let range = ChatMessageRange {
        last_message_ms: 2_000,
        last_system_message_ms: None,
        messages: vec![
            RangeMessage {
                target: target(GROUP, "3EB0SECOND", false, Some(AUTHOR)),
                timestamp_ms: 2_000,
            },
            RangeMessage {
                target: target(PHONE, "3EB0FIRST", true, None),
                timestamp_ms: 1_000,
            },
        ],
    };
    let lib = lib_message_range(&range).expect("valid range");
    let keys: Vec<_> = lib
        .messages
        .iter()
        .map(|m| m.key.as_option().expect("each message has its key").clone())
        .collect();
    assert_eq!(keys[0].id.as_deref(), Some("3EB0SECOND"));
    assert_eq!(keys[0].remote_jid.as_deref(), Some(GROUP));
    assert_eq!(keys[0].from_me, Some(false));
    assert_eq!(keys[0].participant.as_deref(), Some(AUTHOR));
    assert_eq!(keys[1].id.as_deref(), Some("3EB0FIRST"));
    assert_eq!(keys[1].remote_jid.as_deref(), Some(PHONE));
    assert_eq!(keys[1].from_me, Some(true));
    assert_eq!(keys[1].participant, None);
    let times: Vec<_> = lib.messages.iter().map(|m| m.timestamp).collect();
    assert_eq!(times, vec![Some(2), Some(1)]);
}

#[test]
fn lib_range_without_system_timestamp_leaves_it_unset() {
    let range = ChatMessageRange {
        last_message_ms: 1_796_148_537_000,
        last_system_message_ms: None,
        messages: vec![],
    };
    let lib = lib_message_range(&range).expect("valid range");
    assert_eq!(lib.last_message_timestamp, Some(1_796_148_537));
    assert_eq!(lib.last_system_message_timestamp, None);
    assert!(lib.messages.is_empty());
}
