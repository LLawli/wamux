//! #320: GetBlocklist relays the username the server names an entry by, the
//! bare handle, and leaves it unset on an entry without one.

use wacore_binary::builder::NodeBuilder;

use crate::common::mock_wire::sent_iq;
use crate::contact_service::harness::{BLOCKLIST, CONTACT_LID, CONTACT_PN, fixture};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn get_blocklist_relays_the_username_of_an_entry() {
    let mut f = fixture("get_blocklist_relays_the_username_of_an_entry").await;
    let list = NodeBuilder::new("list")
        .children([
            NodeBuilder::new("item")
                .attr("jid", CONTACT_LID)
                .attr("username", "maria.silva")
                .build(),
            NodeBuilder::new("item").attr("jid", CONTACT_PN).build(),
        ])
        .build();
    f.mock.answer_iq(BLOCKLIST, "get", "", list);
    let entries = f
        .contacts
        .get_blocklist(f.account.clone())
        .await
        .expect("blocklist")
        .into_inner()
        .entries;
    let usernames: Vec<Option<&str>> = entries.iter().map(|e| e.username.as_deref()).collect();
    assert_eq!(usernames, vec![Some("maria.silva"), None]);
    sent_iq(&f.mock, BLOCKLIST, "get", "").await;
    f.cleanup().await;
}
