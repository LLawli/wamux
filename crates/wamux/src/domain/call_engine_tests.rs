//! #304: the plan for answering an offer, and the one step of dialling a call's
//! relay that needs no relay: the library mints a self-signed DTLS certificate
//! before it sends anything, which depends on the versions the lock file resolved.

use std::sync::Arc;
use std::time::Duration;

use tokio::net::UdpSocket;
use wacore::types::call::{CallAction, IncomingCall};
use wacore::types::group_call::{GroupCallRelay, GroupCallUpdate};
use whatsapp_rust::TokioRuntime;
use whatsapp_rust::voip::transport::connect_relay_media;
use whatsapp_rust::{Jid, Server};

use super::{AnswerPlan, answer_plan};
use crate::proto::v1 as pb;

/// Long enough to build the certificate, shorter than the handshake gives up.
const DIAL: Duration = Duration::from_secs(2);

/// Seen live: with `rcgen` 0.14.11 under the library's `rtc-dtls` 0.21.1, every
/// `AcceptCall` failed with "dtls self-signed cert: Unsupported key_pair" before
/// a single datagram left. The lock file holds `rcgen` at 0.14.10, the version
/// the library locks itself; a `cargo update` that moves it fails here.
#[tokio::test]
async fn a_relay_dial_gets_past_its_own_certificate() {
    let silent = UdpSocket::bind("127.0.0.1:0").await.expect("bind");
    let address = silent.local_addr().expect("address");
    let dial = connect_relay_media(address, Arc::new(TokioRuntime));
    // Nobody answers: still handshaking at the deadline is the good outcome.
    let Ok(outcome) = tokio::time::timeout(DIAL, dial).await else {
        return;
    };
    let error = outcome.err().expect("a silent relay yields no channel");
    let chain = wamux_types::error::cause_chain(&error);
    assert!(!chain.contains("self-signed cert"), "{chain}");
}

fn caller() -> Jid {
    Jid::new("100000000000001", Server::Lid)
}

fn offer(group: Option<GroupCallUpdate>) -> IncomingCall {
    let mut call = IncomingCall::builder()
        .from(caller())
        .stanza_id("STANZA".to_string())
        .offline(false)
        .action(CallAction::Offer {
            call_id: "CALL".to_string(),
            call_creator: caller(),
            caller_pn: None,
            caller_country_code: None,
            device_class: None,
            joinable: false,
            is_video: false,
            audio: Vec::new(),
            group_jid: None,
        })
        .build();
    call.group = group.map(Box::new);
    call
}

fn roster(relay: Option<GroupCallRelay>) -> GroupCallUpdate {
    let mut roster = GroupCallUpdate::builder()
        .call_id("CALL".to_string())
        .call_creator(caller())
        .transaction_id(8)
        .media("audio".to_string())
        .connected_limit(32)
        .joinable(true)
        .av_upgradable(true)
        .rekey_requested(false)
        .participants(Vec::new())
        .build();
    roster.relay = relay;
    roster
}

#[test]
fn a_direct_offer_is_answered_at_once_in_standard_opus() {
    let want = AnswerPlan {
        accept_invitation_first: false,
        audio: pb::CallAudioFormat::StandardOpus,
    };
    assert_eq!(answer_plan(&offer(None)), want);
}

/// Seen live: answered at once, the server never acknowledges the accept and no
/// relay comes; in standard Opus the phones play nothing.
#[test]
fn a_relayless_group_invitation_is_accepted_first_in_opus_in_mlow() {
    let want = AnswerPlan {
        accept_invitation_first: true,
        audio: pb::CallAudioFormat::OpusInMlow,
    };
    assert_eq!(answer_plan(&offer(Some(roster(None)))), want);
}

#[test]
fn a_group_offer_that_has_its_relay_needs_no_early_accept() {
    let relay = GroupCallRelay::builder()
        .uuid("relay".to_string())
        .participant_uuid("participant".to_string())
        .attribute_padding(true)
        .endpoints(Vec::new())
        .build();
    let want = AnswerPlan {
        accept_invitation_first: false,
        audio: pb::CallAudioFormat::OpusInMlow,
    };
    assert_eq!(answer_plan(&offer(Some(roster(Some(relay))))), want);
}
