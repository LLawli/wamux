//! The message range on the chat actions (#266). WhatsApp's phone ignores an
//! archive whose mutation has no range (measured live), and the core keeps no
//! history to build one, so the request carries the edge's and the mutation
//! must carry it to the wire: ms in the request, seconds in the patch.

use tonic::Code;
use wamux::proto::v1 as pb;
use whatsapp_rust::waproto::whatsapp as wa;

use crate::messaging_service::harness::{
    Fixture, assert_only_the_probe_was_sent, fixture, jid, key, mutation_after, patches_sent,
    value, wire_count,
};

const LAST_MS: i64 = 1_796_148_537_000;
const LAST_SECONDS: i64 = 1_796_148_537;
const MESSAGE_ID: &str = "3EB0F4D45F4D1DD72D6117";

/// A range naming one message the account sent to the peer, as an
/// AppStateUpdate would have reported it.
fn range(f: &Fixture) -> Option<pb::SyncMessageRange> {
    Some(pb::SyncMessageRange {
        last_message_timestamp: Some(LAST_MS),
        last_system_message_timestamp: None,
        messages: vec![pb::SyncRangeMessage {
            key: Some(key(f.peer.pn(), MESSAGE_ID)),
            timestamp: Some(LAST_MS),
        }],
    })
}

/// The range the mutation carried: the times in seconds, the one key as sent.
fn assert_the_range(sent: Option<&wa::sync_action_value::SyncActionMessageRange>, chat: &str) {
    let sent = sent.expect("the mutation carries the request's range");
    assert_eq!(sent.last_message_timestamp, Some(LAST_SECONDS));
    assert_eq!(sent.last_system_message_timestamp, None);
    assert_eq!(sent.messages.len(), 1, "{:?}", sent.messages);
    assert_eq!(sent.messages[0].timestamp, Some(LAST_SECONDS));
    let key = sent.messages[0].key.as_option().expect("the message key");
    assert_eq!(key.id.as_deref(), Some(MESSAGE_ID));
    assert_eq!(key.remote_jid.as_deref(), Some(chat));
    assert_eq!(key.from_me, Some(true));
}

fn archive(
    f: &Fixture,
    archived: bool,
    range: Option<pb::SyncMessageRange>,
) -> pb::ArchiveChatRequest {
    pb::ArchiveChatRequest {
        account: f.a(),
        chat: jid(f.peer.pn()),
        archived,
        message_range: range,
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn archive_and_unarchive_carry_the_message_range() {
    let mut f = fixture("archive_and_unarchive_carry_the_message_range").await;
    let chat = f.peer.pn().to_string();
    for archived in [true, false] {
        let sent = patches_sent(&f.mock);
        f.messages
            .archive_chat(archive(&f, archived, range(&f)))
            .await
            .expect("archive");
        let mutation = mutation_after(&f, "regular_low", sent).await;
        let action = value(&mutation)
            .archive_chat_action
            .as_option()
            .expect("archive action");
        assert_eq!(action.archived, Some(archived));
        assert_the_range(action.message_range.as_option(), &chat);
    }
    f.cleanup().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn archive_without_range_sends_none() {
    let mut f = fixture("archive_without_range_sends_none").await;
    let sent = patches_sent(&f.mock);
    f.messages
        .archive_chat(archive(&f, true, None))
        .await
        .expect("archive");
    let mutation = mutation_after(&f, "regular_low", sent).await;
    let action = value(&mutation)
        .archive_chat_action
        .as_option()
        .expect("archive action");
    assert_eq!(action.archived, Some(true));
    assert!(action.message_range.as_option().is_none(), "{action:?}");
    f.cleanup().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mark_chat_read_and_mark_unread_carry_the_message_range() {
    let mut f = fixture("mark_chat_read_and_mark_unread_carry_the_message_range").await;
    let chat = f.peer.pn().to_string();
    let request = pb::MarkReadRequest {
        account: f.a(),
        chat: jid(&chat),
        message_range: range(&f),
        ..Default::default()
    };

    let sent = patches_sent(&f.mock);
    f.messages
        .mark_chat_read(request.clone())
        .await
        .expect("read");
    let read = mutation_after(&f, "regular_low", sent).await;
    let action = value(&read)
        .mark_chat_as_read_action
        .as_option()
        .expect("read action");
    assert_eq!(action.read, Some(true));
    assert_the_range(action.message_range.as_option(), &chat);

    let sent = patches_sent(&f.mock);
    f.messages.mark_unread(request).await.expect("unread");
    let unread = mutation_after(&f, "regular_low", sent).await;
    let action = value(&unread)
        .mark_chat_as_read_action
        .as_option()
        .expect("unread action");
    assert_eq!(action.read, Some(false));
    assert_the_range(action.message_range.as_option(), &chat);
    f.cleanup().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn delete_chat_carries_the_message_range() {
    let mut f = fixture("delete_chat_carries_the_message_range").await;
    let chat = f.peer.pn().to_string();
    let request = pb::DeleteChatRequest {
        account: f.a(),
        chat: jid(&chat),
        delete_media: true,
        message_range: range(&f),
    };
    let sent = patches_sent(&f.mock);
    f.messages.delete_chat(request).await.expect("delete chat");
    let delete = mutation_after(&f, "regular_high", sent).await;
    let action = value(&delete)
        .delete_chat_action
        .as_option()
        .expect("delete action");
    assert_the_range(action.message_range.as_option(), &chat);
    f.cleanup().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn range_without_last_message_timestamp_is_refused_and_sends_nothing() {
    let mut f = fixture("range_without_last_message_timestamp_is_refused_and_sends_nothing").await;
    let mut incomplete = range(&f);
    if let Some(r) = incomplete.as_mut() {
        r.last_message_timestamp = None;
    }
    let before = wire_count(&f);
    let status = f
        .messages
        .archive_chat(archive(&f, true, incomplete))
        .await
        .expect_err("a range with no last message time");
    assert_eq!(status.code(), Code::InvalidArgument, "{status:?}");
    assert!(
        status
            .message()
            .contains("message_range.last_message_timestamp"),
        "{status:?}"
    );
    assert_only_the_probe_was_sent(&mut f, before).await;
    f.cleanup().await;
}
