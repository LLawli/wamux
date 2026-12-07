//! Which offers `AcceptCall` can answer.

use tonic::Code;
use wacore::types::call::{
    CallAction, CallEndedElsewhere, ElsewhereOutcome, MissedCall, MissedReason,
};
use wacore::types::events::Event;
use wamux::proto::v1 as pb;

use super::harness::*;

async fn accept_code(f: &mut Fixture, video: bool) -> Code {
    f.accept(video, 30).await.expect_err("refused").code()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn accept_call_answers_the_ringing_offer() {
    let mut f = fixture("accept_call_answers_the_ringing_offer").await;
    let call = f.answered_call(false, 30).await;
    assert_eq!(call.offer.action.call_id(), CALL_ID);
    assert!(call.video.is_none(), "audio only was asked");
    f.logged.cleanup().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_video_offer_is_answered_with_or_without_video() {
    let mut f = fixture("a_video_offer_is_answered_with_or_without_video").await;
    f.ring(offer(CALL_ID, true));
    f.accept(false, 30).await.expect("audio only");
    assert!(f.next_answered().await.video.is_none());
    f.end_call().await.expect("end");
    f.ring(offer(CALL_ID, true));
    f.accept(true, 30).await.expect("with video");
    assert!(f.next_answered().await.video.is_some());
    f.logged.cleanup().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_unknown_call_is_not_found() {
    let mut f = fixture("an_unknown_call_is_not_found").await;
    assert_eq!(accept_code(&mut f, false).await, Code::NotFound);
    f.logged.cleanup().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_missing_grace_or_creator_is_invalid() {
    let mut f = fixture("a_missing_grace_or_creator_is_invalid").await;
    f.ring(offer(CALL_ID, false));
    let mut no_grace = accept_request(&f.account, false, 30);
    no_grace.reconnect_grace_seconds = None;
    let mut no_creator = accept_request(&f.account, false, 30);
    no_creator.call_creator = None;
    for request in [no_grace, no_creator] {
        let code = f.calls.accept_call(request).await.expect_err("refused");
        assert_eq!(code.code(), Code::InvalidArgument);
    }
    f.accept(false, 30)
        .await
        .expect("a refused request keeps the offer");
    f.logged.cleanup().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn another_creator_does_not_answer_the_offer() {
    let mut f = fixture("another_creator_does_not_answer_the_offer").await;
    f.ring(offer(CALL_ID, false));
    let mut request = accept_request(&f.account, false, 30);
    request.call_creator = jid("100000000000009@lid");
    let status = f.calls.accept_call(request).await.expect_err("refused");
    assert_eq!(status.code(), Code::NotFound);
    f.logged.cleanup().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn video_on_an_audio_offer_is_a_failed_precondition() {
    let mut f = fixture("video_on_an_audio_offer_is_a_failed_precondition").await;
    f.ring(offer(CALL_ID, false));
    assert_eq!(accept_code(&mut f, true).await, Code::FailedPrecondition);
    f.accept(false, 30).await.expect("the offer is still there");
    f.logged.cleanup().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_offer_is_answered_once() {
    let mut f = fixture("an_offer_is_answered_once").await;
    let _call = f.answered_call(false, 30).await;
    assert_eq!(accept_code(&mut f, false).await, Code::NotFound);
    f.logged.cleanup().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_failed_answer_reports_the_engine_error_and_leaves_no_call() {
    let mut f = fixture_refusing("a_failed_answer_reports_the_engine_error", true, false).await;
    f.ring(offer(CALL_ID, false));
    assert_eq!(accept_code(&mut f, false).await, Code::FailedPrecondition);
    let part = f.attach_part(true, true);
    assert_eq!(f.open_error(part).await, Code::NotFound);
    f.logged.cleanup().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_offer_ends_with_the_callers_terminate() {
    let mut f = fixture("an_offer_ends_with_the_callers_terminate").await;
    f.ring(offer(CALL_ID, false));
    f.ring(incoming(CallAction::Terminate {
        call_id: CALL_ID.to_string(),
        call_creator: lib_jid(CALLER),
        reason: None,
        duration: None,
        audio_duration: None,
    }));
    assert_eq!(accept_code(&mut f, false).await, Code::NotFound);
    f.logged.cleanup().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_offer_ends_when_missed_or_resolved_elsewhere() {
    let mut f = fixture("an_offer_ends_when_missed_or_resolved_elsewhere").await;
    let at = wacore::time::from_secs(1_796_000_001).expect("test instant");
    let gone = [
        Event::MissedCall(MissedCall::new(
            lib_jid(CALLER),
            CALL_ID.to_string(),
            at,
            MissedReason::Remote,
        )),
        Event::CallEndedElsewhere(CallEndedElsewhere::new(
            lib_jid(CALLER),
            CALL_ID.to_string(),
            at,
            ElsewhereOutcome::Accepted,
        )),
    ];
    for event in gone {
        f.ring(offer(CALL_ID, false));
        f.publish(event);
        assert_eq!(accept_code(&mut f, false).await, Code::NotFound);
    }
    f.logged.cleanup().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_rejected_offer_cannot_be_answered() {
    let mut f = fixture("a_rejected_offer_cannot_be_answered").await;
    f.ring(offer(CALL_ID, false));
    let reject = pb::RejectCallRequest {
        account: Some(f.account.clone()),
        call_id: CALL_ID.to_string(),
        peer: jid(CALLER),
        call_creator: jid(CALLER),
    };
    f.calls.reject_call(reject).await.expect("reject");
    assert_eq!(accept_code(&mut f, false).await, Code::NotFound);
    f.logged.cleanup().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_dropped_connection_forgets_ringing_offers() {
    let mut f = fixture("a_dropped_connection_forgets_ringing_offers").await;
    f.ring(offer(CALL_ID, false));
    f.publish(Event::Disconnected(
        wacore::types::events::Disconnected::builder()
            .reason(wacore::net::DisconnectReason::StreamEnded)
            .build(),
    ));
    assert_eq!(accept_code(&mut f, false).await, Code::NotFound);
    f.logged.cleanup().await;
}
