//! SetFavorites (#267): the account's favorite chats are ONE app-state
//! mutation, indexed by `["favorites"]` alone in `regular_high`, whose value is
//! the whole list. Each test opens the patch the daemon sent with the seeded
//! key and asserts the list, not a toggle.

use tonic::Code;
use wamux::proto::v1 as pb;

use crate::messaging_service::harness::{
    Fixture, GROUP, assert_only_the_probe_was_sent, fixture, index, jids, mutation_after,
    patches_sent, value, wire_count,
};

/// A LID chat as the phone lists one: relayed in its own spelling.
const LID_CHAT: &str = "100000000000042@lid";

fn favorites(f: &Fixture, chats: &[&str]) -> pb::SetFavoritesRequest {
    pb::SetFavoritesRequest {
        account: f.a(),
        chats: jids(chats),
    }
}

/// The ids of the one `favorites` mutation the call sent, in wire order.
async fn sent_favorites(f: &mut Fixture, chats: &[&str]) -> (Vec<String>, Option<i64>) {
    let sent = patches_sent(&f.mock);
    f.messages
        .set_favorites(favorites(f, chats))
        .await
        .expect("set favorites");
    let mutation = mutation_after(f, "regular_high", sent).await;
    assert_eq!(mutation.index, index(&["favorites"]));
    let value = value(&mutation);
    let action = value
        .favorites_action
        .as_option()
        .expect("the favorites action is present, even for an empty list");
    let ids = action
        .favorites
        .iter()
        .map(|favorite| favorite.id.clone().expect("each favorite has an id"))
        .collect();
    (ids, value.timestamp)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn set_favorites_sends_the_whole_list_in_order() {
    let mut f = fixture("set_favorites_sends_the_whole_list_in_order").await;
    let peer = f.peer.pn().to_string();
    // Deliberately not sorted: the order sent is the order the phone shows.
    let chats = [GROUP, peer.as_str(), LID_CHAT];
    let (ids, _) = sent_favorites(&mut f, &chats).await;
    assert_eq!(ids, chats.map(str::to_string).to_vec());
    f.cleanup().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn set_favorites_stamps_the_mutation_time() {
    let mut f = fixture("set_favorites_stamps_the_mutation_time").await;
    let peer = f.peer.pn().to_string();
    let before = wall_clock_ms();
    let (_, timestamp) = sent_favorites(&mut f, &[peer.as_str()]).await;
    let after = wall_clock_ms();
    let timestamp = timestamp.expect("the mutation carries a timestamp");
    assert!(
        (before..=after).contains(&timestamp),
        "timestamp {timestamp} outside the call, {before}..={after}"
    );
    f.cleanup().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn set_favorites_with_no_chats_sends_an_empty_list() {
    let mut f = fixture("set_favorites_with_no_chats_sends_an_empty_list").await;
    let (ids, _) = sent_favorites(&mut f, &[]).await;
    assert!(ids.is_empty(), "{ids:?}");
    f.cleanup().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn set_favorites_refuses_a_malformed_jid_and_sends_nothing() {
    let mut f = fixture("set_favorites_refuses_a_malformed_jid_and_sends_nothing").await;
    let before = wire_count(&f);
    let peer = f.peer.pn().to_string();
    let status = f
        .messages
        .set_favorites(favorites(&f, &[peer.as_str(), "not a jid"]))
        .await
        .expect_err("a malformed chat");
    assert_eq!(status.code(), Code::InvalidArgument, "{status:?}");
    assert!(
        status.message().starts_with("invalid jid 'not a jid'"),
        "{status:?}"
    );
    assert_only_the_probe_was_sent(&mut f, before).await;
    f.cleanup().await;
}

fn wall_clock_ms() -> i64 {
    let since_epoch = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("the clock is after 1970");
    i64::try_from(since_epoch.as_millis()).expect("epoch ms fit in i64")
}
