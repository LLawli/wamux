//! What crosses a `CallMedia` stream, both ways.

use bytes::Bytes;
use tonic::Code;
use wamux::proto::v1 as pb;
use wamux::proto::v1::call_media_event::Event as Wire;
use wamux::proto::v1::call_media_request::Part as Up;
use wamux::proto::v1::call_media_response::Part as Down;
use whatsapp_rust::voip::CallEvent;

use super::fake::Command;
use super::harness::*;

fn event(wire: Wire) -> Down {
    Down::Event(pb::CallMediaEvent { event: Some(wire) })
}

fn failed_command(part: Down) -> String {
    match part {
        Down::CommandFailed(failed) => failed.command,
        other => panic!("expected command_failed, got {other:?}"),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_first_message_must_attach() {
    let mut f = fixture("the_first_message_must_attach").await;
    let _call = f.answered_call(false, 30).await;
    let first = Up::Audio(vec![1]);
    assert_eq!(f.open_error(first).await, Code::InvalidArgument);
    f.logged.cleanup().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn attaching_to_an_unanswered_call_is_not_found() {
    let mut f = fixture("attaching_to_an_unanswered_call_is_not_found").await;
    f.ring(offer(CALL_ID, false));
    let part = f.attach_part(true, true);
    assert_eq!(f.open_error(part).await, Code::NotFound);
    f.logged.cleanup().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn client_audio_reaches_the_call_verbatim_and_in_order() {
    let mut f = fixture("client_audio_reaches_the_call_verbatim_and_in_order").await;
    let call = f.answered_call(false, 30).await;
    let media = f.attach(false, false).await;
    media.send(Up::Audio(vec![1, 2, 3])).await;
    media.send(Up::Audio(vec![4])).await;
    for want in [Bytes::from_static(&[1, 2, 3]), Bytes::from_static(&[4])] {
        assert_eq!(recv(&call.audio_outbound, "outbound audio").await, want);
    }
    f.logged.cleanup().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn peer_audio_reaches_the_client_with_its_metadata() {
    let mut f = fixture("peer_audio_reaches_the_client_with_its_metadata").await;
    let call = f.answered_call(false, 30).await;
    let mut media = f.attach(true, false).await;
    call.audio_inbound
        .send(peer_audio(&[9, 8, 7], 41))
        .await
        .expect("core reads audio");
    let want = pb::CallAudioFrame {
        data: vec![9, 8, 7],
        codec: pb::CallAudioCodecKind::Opus as i32,
        payload_type: 120,
        sequence_number: 41,
        timestamp: 960,
        marker: true,
        sender: jid(CALLER),
        device: None,
        pid: Some(2),
    };
    assert_eq!(media.next().await, Down::Audio(want));
    f.logged.cleanup().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_client_that_does_not_listen_gets_events_but_no_media() {
    let mut f = fixture("a_client_that_does_not_listen_gets_events_but_no_media").await;
    let call = f.answered_call(true, 30).await;
    let mut media = f.attach(false, false).await;
    let video = call.video.as_ref().expect("video ports");
    call.audio_inbound
        .send(peer_audio(&[1], 1))
        .await
        .expect("audio is still drained");
    video
        .inbound
        .send(peer_picture(&[2]))
        .await
        .expect("video is still drained");
    // not a sync point: time for the core to drain and discard what nobody asked for
    tokio::time::sleep(QUIET).await;
    call.events
        .send(CallEvent::MediaConnected)
        .await
        .expect("events");
    assert_eq!(
        media.next().await,
        event(Wire::MediaConnected(pb::Empty {}))
    );
    f.logged.cleanup().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn video_crosses_both_ways() {
    let mut f = fixture("video_crosses_both_ways").await;
    let call = f.answered_call(true, 30).await;
    let video = call.video.as_ref().expect("video ports");
    let mut media = f.attach(false, true).await;
    media.send(Up::Video(vec![0, 0, 0, 1, 0x65])).await;
    assert_eq!(
        recv(&video.outbound, "outbound video").await,
        vec![0, 0, 0, 1, 0x65]
    );
    video
        .inbound
        .send(peer_picture(&[0, 0, 0, 1, 0x67]))
        .await
        .expect("core reads video");
    let want = pb::CallVideoFrame {
        data: vec![0, 0, 0, 1, 0x67],
        keyframe: true,
        orientation: 1,
        timestamp: 3000,
        sender: None,
        device: None,
        pid: None,
    };
    assert_eq!(media.next().await, Down::Video(want));
    f.logged.cleanup().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn video_on_a_call_without_video_fails_the_command_only() {
    let mut f = fixture("video_on_a_call_without_video_fails_the_command_only").await;
    let call = f.answered_call(false, 30).await;
    let mut media = f.attach(false, false).await;
    media.send(Up::Video(vec![1])).await;
    assert_eq!(failed_command(media.next().await), "video");
    media.send(Up::Audio(vec![5])).await;
    assert_eq!(
        recv(&call.audio_outbound, "audio after the failure").await,
        Bytes::from_static(&[5])
    );
    f.logged.cleanup().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn video_starts_and_stops_during_a_call() {
    let mut f = fixture("video_starts_and_stops_during_a_call").await;
    let mut call = f.answered_call(false, 30).await;
    let mut media = f.attach(false, true).await;
    media.send(Up::StartVideo(pb::CallStartVideo {})).await;
    let Command::StartVideo(ports) = next_command(&mut call).await else {
        panic!("expected start_video");
    };
    media.send(Up::Video(vec![7])).await;
    assert_eq!(recv(&ports.outbound, "new video").await, vec![7]);
    ports
        .inbound
        .send(peer_picture(&[8]))
        .await
        .expect("inbound");
    assert!(matches!(media.next().await, Down::Video(frame) if frame.data == [8]));
    media.send(Up::StopVideo(pb::CallStopVideo {})).await;
    assert!(matches!(next_command(&mut call).await, Command::StopVideo));
    media.send(Up::Video(vec![9])).await;
    assert_eq!(failed_command(media.next().await), "video");
    f.logged.cleanup().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_peers_upgrade_request_is_accepted_with_its_token() {
    let mut f = fixture("a_peers_upgrade_request_is_accepted_with_its_token").await;
    let mut call = f.answered_call(false, 30).await;
    let media = f.attach(false, true).await;
    let token = pb::CallAcceptVideoUpgrade {
        generation: 3,
        epoch: 9,
    };
    media.send(Up::AcceptVideoUpgrade(token)).await;
    let Command::AcceptVideo(got, ports) = next_command(&mut call).await else {
        panic!("expected accept_video");
    };
    assert_eq!((got.generation, got.epoch), (3, 9));
    media.send(Up::Video(vec![6])).await;
    assert_eq!(recv(&ports.outbound, "upgraded video").await, vec![6]);
    f.logged.cleanup().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_refused_video_start_fails_the_command_only() {
    let mut f = fixture_refusing("a_refused_video_start_fails_the_command_only", false, true).await;
    let _call = f.answered_call(false, 30).await;
    let mut media = f.attach(false, true).await;
    media.send(Up::StartVideo(pb::CallStartVideo {})).await;
    assert_eq!(failed_command(media.next().await), "start_video");
    media.send(Up::Video(vec![1])).await;
    assert_eq!(failed_command(media.next().await), "video");
    f.logged.cleanup().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_keyframe_request_reaches_the_call() {
    let mut f = fixture("a_keyframe_request_reaches_the_call").await;
    let mut call = f.answered_call(true, 30).await;
    let media = f.attach(false, true).await;
    media
        .send(Up::RequestKeyframe(pb::CallRequestKeyframe {
            immediate: true,
        }))
        .await;
    assert!(matches!(
        next_command(&mut call).await,
        Command::Keyframe { immediate: true }
    ));
    f.logged.cleanup().await;
}
