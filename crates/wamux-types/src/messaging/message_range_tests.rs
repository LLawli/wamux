//! `ChatMessageRange::from_proto` (#266): what a request's range becomes, and
//! what a set range must carry (the library's helper needs every time but the
//! system one).

use wamux_proto::v1 as pb;

use crate::{ChatMessageRange, Jid, MessageId, MessageTarget, RangeMessage, WamuxError};

const PHONE: &str = "5511999999999@s.whatsapp.net";
const GROUP: &str = "120363001234567890@g.us";
const AUTHOR: &str = "5511777777777@s.whatsapp.net";

fn invalid_argument<T: std::fmt::Debug>(result: Result<T, WamuxError>) -> String {
    match result {
        Err(WamuxError::InvalidArgument(message)) => message,
        other => panic!("expected InvalidArgument, got {other:?}"),
    }
}

fn wire(value: &str) -> Option<pb::Jid> {
    Some(pb::Jid {
        value: value.to_string(),
    })
}

fn key(chat: &str, id: &str, from_me: bool, participant: &str) -> pb::MessageKey {
    pb::MessageKey {
        chat: wire(chat),
        id: id.to_string(),
        from_me,
        participant: wire(participant),
    }
}

fn message(key: Option<pb::MessageKey>, timestamp: Option<i64>) -> pb::SyncRangeMessage {
    pb::SyncRangeMessage { key, timestamp }
}

fn target(chat: &str, id: &str, from_me: bool, participant: Option<&str>) -> MessageTarget {
    MessageTarget {
        chat: Jid::parse(chat).expect("chat"),
        id: MessageId::new(id.to_string()).expect("id"),
        from_me,
        participant: participant.map(|p| Jid::parse(p).expect("participant")),
    }
}

#[test]
fn absent_range_is_none() {
    assert_eq!(
        ChatMessageRange::from_proto(None).expect("absent is valid"),
        None
    );
}

#[test]
fn range_reads_times_and_keys_in_order() {
    let range = pb::SyncMessageRange {
        last_message_timestamp: Some(1_796_148_537_000),
        last_system_message_timestamp: Some(1_796_000_000_000),
        messages: vec![
            message(
                Some(key(GROUP, "3EB0SECOND", false, AUTHOR)),
                Some(1_796_148_537_000),
            ),
            message(
                Some(key(PHONE, "3EB0FIRST", true, "")),
                Some(1_796_148_000_000),
            ),
        ],
    };
    let expected = ChatMessageRange {
        last_message_ms: 1_796_148_537_000,
        last_system_message_ms: Some(1_796_000_000_000),
        messages: vec![
            RangeMessage {
                target: target(GROUP, "3EB0SECOND", false, Some(AUTHOR)),
                timestamp_ms: 1_796_148_537_000,
            },
            RangeMessage {
                target: target(PHONE, "3EB0FIRST", true, None),
                timestamp_ms: 1_796_148_000_000,
            },
        ],
    };
    let parsed = ChatMessageRange::from_proto(Some(range)).expect("valid");
    assert_eq!(parsed, Some(expected));
}

#[test]
fn range_with_only_the_last_message_time_has_no_system_time_and_no_messages() {
    let range = pb::SyncMessageRange {
        last_message_timestamp: Some(1_796_148_537_000),
        ..Default::default()
    };
    let parsed = ChatMessageRange::from_proto(Some(range))
        .expect("valid")
        .expect("set");
    assert_eq!(parsed.last_system_message_ms, None);
    assert!(parsed.messages.is_empty());
}

#[test]
fn range_without_last_message_timestamp_is_invalid_argument() {
    let range = pb::SyncMessageRange {
        messages: vec![message(Some(key(PHONE, "3EB0X", true, "")), Some(1))],
        ..Default::default()
    };
    let error = invalid_argument(ChatMessageRange::from_proto(Some(range)));
    assert!(
        error.contains("message_range.last_message_timestamp"),
        "{error}"
    );
}

#[test]
fn range_message_without_key_is_invalid_argument() {
    let range = pb::SyncMessageRange {
        last_message_timestamp: Some(1),
        messages: vec![
            message(Some(key(PHONE, "3EB0X", true, "")), Some(1)),
            message(None, Some(1)),
        ],
        ..Default::default()
    };
    let error = invalid_argument(ChatMessageRange::from_proto(Some(range)));
    assert!(error.contains("message_range.messages[1].key"), "{error}");
}

#[test]
fn range_message_without_timestamp_is_invalid_argument() {
    let range = pb::SyncMessageRange {
        last_message_timestamp: Some(1),
        messages: vec![message(Some(key(PHONE, "3EB0X", true, "")), None)],
        ..Default::default()
    };
    let error = invalid_argument(ChatMessageRange::from_proto(Some(range)));
    assert!(
        error.contains("message_range.messages[0].timestamp"),
        "{error}"
    );
}

#[test]
fn range_message_with_a_bad_key_reports_the_key_error() {
    let range = pb::SyncMessageRange {
        last_message_timestamp: Some(1),
        messages: vec![message(Some(key(PHONE, "", true, "")), Some(1))],
        ..Default::default()
    };
    let error = invalid_argument(ChatMessageRange::from_proto(Some(range)));
    assert!(error.contains("empty message id"), "{error}");
}
