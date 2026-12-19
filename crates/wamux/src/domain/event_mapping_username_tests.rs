//! #320: the usernames a message envelope carries cross as the bare handles,
//! and stay unset when the stanza named none.

use std::sync::Arc;
use wacore::types::message::{MessageInfo, MessageSource, MessageUsernames};
use whatsapp_rust::waproto::whatsapp as wa;

use super::*;

const DM: &str = "5511999000320@s.whatsapp.net";

fn info(usernames: Option<Box<MessageUsernames>>) -> MessageInfo {
    MessageInfo {
        source: MessageSource {
            chat: DM.parse().unwrap(),
            sender: DM.parse().unwrap(),
            is_from_me: false,
            ..Default::default()
        },
        id: "USERNAME-320".into(),
        timestamp: wacore::time::from_secs(1_792_000_000).unwrap(),
        usernames,
        ..Default::default()
    }
}

fn mapped(usernames: Option<Box<MessageUsernames>>) -> pb::InboundMessage {
    map_message(
        &Arc::new(wa::Message::default()),
        &Arc::new(info(usernames)),
    )
}

#[test]
fn both_usernames_cross_as_the_bare_handles() {
    let out = mapped(MessageUsernames::boxed(
        Some("maria.silva".into()),
        Some("joao.souza".into()),
    ));
    assert_eq!(out.sender_username.as_deref(), Some("maria.silva"));
    assert_eq!(out.recipient_username.as_deref(), Some("joao.souza"));
}

#[test]
fn only_the_one_the_envelope_named_is_set_and_none_leaves_both_unset() {
    let out = mapped(MessageUsernames::boxed(Some("maria.silva".into()), None));
    assert_eq!(out.sender_username.as_deref(), Some("maria.silva"));
    assert_eq!(out.recipient_username, None);

    let out = mapped(None);
    assert_eq!(out.sender_username, None);
    assert_eq!(out.recipient_username, None);
}
