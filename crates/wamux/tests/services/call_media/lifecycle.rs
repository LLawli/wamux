//! Who holds an answered call, and when it ends.

use std::time::Duration;

use bytes::Bytes;
use tonic::Code;
use wacore::voip_control::MediaCloseReason;
use wamux::proto::v1 as pb;
use wamux::proto::v1::call_media_event::Event as Wire;
use wamux::proto::v1::call_media_request::Part as Up;
use wamux::proto::v1::call_media_response::Part as Down;
use whatsapp_rust::voip::CallEvent;

use super::fake::Answered;
use super::harness::*;

async fn sequence_of_next_audio(media: &mut Media) -> u32 {
    match media.next().await {
        Down::Audio(frame) => frame.sequence_number,
        other => panic!("expected audio, got {other:?}"),
    }
}

async fn play(call: &Answered, sequence: u16) {
    call.audio_inbound
        .send(peer_audio(&[1], sequence))
        .await
        .expect("core reads audio");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_newer_stream_takes_the_call_over() {
    let mut f = fixture("a_newer_stream_takes_the_call_over").await;
    let mut call = f.answered_call(false, 1).await;
    let mut older = f.attach(true, false).await;
    let mut newer = f.attach(true, false).await;
    let status = older.end().await.expect_err("the older stream is told");
    assert_eq!(status.code(), Code::Aborted);
    drop(older);
    // Past the grace: the older stream's end must not start the timer.
    expect_still_up(&mut call, Duration::from_millis(1800)).await;
    play(&call, 5).await;
    assert_eq!(sequence_of_next_audio(&mut newer).await, 5);
    newer.send(Up::Audio(vec![3])).await;
    assert_eq!(
        recv(&call.audio_outbound, "audio from the newer stream").await,
        Bytes::from_static(&[3])
    );
    f.logged.cleanup().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_dropped_stream_can_come_back_within_the_grace() {
    let mut f = fixture("a_dropped_stream_can_come_back_within_the_grace").await;
    let mut call = f.answered_call(false, 30).await;
    let first = f.attach(true, false).await;
    drop(first);
    // not a sync point: lets the core notice the dropped stream before the peer speaks
    tokio::time::sleep(QUIET).await;
    // Nobody holds the call: this one is discarded, not kept for later.
    play(&call, 1).await;
    expect_still_up(&mut call, QUIET).await;
    let mut second = f.attach(true, false).await;
    play(&call, 2).await;
    assert_eq!(sequence_of_next_audio(&mut second).await, 2);
    f.logged.cleanup().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_call_ends_when_the_grace_runs_out() {
    let mut f = fixture("the_call_ends_when_the_grace_runs_out").await;
    let mut call = f.answered_call(false, 1).await;
    let media = f.attach(false, false).await;
    drop(media);
    expect_still_up(&mut call, QUIET).await;
    expect_terminate(&mut call).await;
    let part = f.attach_part(false, false);
    assert_eq!(f.open_error(part).await, Code::NotFound);
    f.logged.cleanup().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn coming_back_restarts_the_grace() {
    let mut f = fixture("coming_back_restarts_the_grace").await;
    let mut call = f.answered_call(false, 1).await;
    drop(f.attach(false, false).await);
    // not a sync point: lets the first drop be seen before coming back inside the grace
    tokio::time::sleep(QUIET).await;
    let held = f.attach(false, false).await;
    expect_still_up(&mut call, Duration::from_millis(1500)).await;
    drop(held);
    expect_still_up(&mut call, QUIET).await;
    expect_terminate(&mut call).await;
    f.logged.cleanup().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_call_nobody_attaches_to_ends_after_the_grace() {
    let mut f = fixture("a_call_nobody_attaches_to_ends_after_the_grace").await;
    let mut call = f.answered_call(false, 1).await;
    expect_still_up(&mut call, QUIET).await;
    expect_terminate(&mut call).await;
    f.logged.cleanup().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn zero_grace_ends_the_call_with_its_stream_but_waits_for_the_first() {
    let mut f = fixture("zero_grace_ends_the_call_with_its_stream").await;
    let mut call = f.answered_call(false, 0).await;
    expect_still_up(&mut call, QUIET).await;
    drop(f.attach(false, false).await);
    expect_terminate(&mut call).await;
    f.logged.cleanup().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn end_call_hangs_up_and_ends_the_stream_cleanly() {
    let mut f = fixture("end_call_hangs_up_and_ends_the_stream_cleanly").await;
    let mut call = f.answered_call(false, 30).await;
    let mut media = f.attach(false, false).await;
    f.end_call().await.expect("end");
    expect_terminate(&mut call).await;
    media.end().await.expect("a clean end");
    let gone = f.end_call().await.expect_err("already ended");
    assert_eq!(gone.code(), Code::NotFound);
    f.logged.cleanup().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_call_ended_by_the_far_side_closes_the_stream_after_the_event() {
    let mut f = fixture("a_call_ended_by_the_far_side").await;
    let call = f.answered_call(false, 30).await;
    let mut media = f.attach(false, false).await;
    call.end_from_far_side(CallEvent::Closed(MediaCloseReason::RelayDisconnected))
        .await;
    let closed = Down::Event(pb::CallMediaEvent {
        event: Some(Wire::Closed(pb::CallClosed {
            reason: pb::CallCloseReason::RelayDisconnected as i32,
            detail: String::new(),
        })),
    });
    assert_eq!(media.end().await.expect("a clean end"), vec![closed]);
    let part = f.attach_part(false, false);
    assert_eq!(f.open_error(part).await, Code::NotFound);
    f.logged.cleanup().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn disconnecting_the_account_ends_its_calls() {
    let mut f = fixture("disconnecting_the_account_ends_its_calls").await;
    let mut call = f.answered_call(false, 30).await;
    let mut media = f.attach(false, false).await;
    f.logged.registry.disconnect(&f.logged.handle).await;
    expect_terminate(&mut call).await;
    media.end().await.expect("a clean end");
    f.logged.cleanup().await;
}
