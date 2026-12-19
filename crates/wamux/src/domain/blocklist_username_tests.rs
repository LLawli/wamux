//! #320: a blocklist entry the server names by a username carries it.

use whatsapp_rust::features::BlocklistEntry;

use super::blocklist_entry_of;

fn entry(username: Option<&str>) -> BlocklistEntry {
    BlocklistEntry {
        jid: "169815004184633@lid".parse().expect("test jid parses"),
        timestamp: Some(1_792_000_000),
        username: username.map(Into::into),
    }
}

#[test]
fn an_entry_carries_the_bare_username_and_one_without_leaves_it_unset() {
    assert_eq!(
        blocklist_entry_of(&entry(Some("maria.silva")))
            .username
            .as_deref(),
        Some("maria.silva")
    );
    assert_eq!(blocklist_entry_of(&entry(None)).username, None);
}
