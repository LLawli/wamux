//! What a stream is told about the audio a call carries: a group call is not
//! heard unless its packets take another shape.

use wamux::proto::v1 as pb;

use super::harness::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn attached_names_standard_opus_on_a_direct_call() {
    let mut f = fixture("attached_names_standard_opus_on_a_direct_call").await;
    let _call = f.answered_call(false, 30).await;
    let (_media, format) = f.attach_told(true, false).await;
    assert_eq!(format, pb::CallAudioFormat::StandardOpus);
    f.logged.cleanup().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn attached_names_opus_in_mlow_on_a_group_call_to_every_stream() {
    let mut f = fixture("attached_names_opus_in_mlow_on_a_group_call").await;
    f.ring(group_offer(CALL_ID));
    f.accept(false, 30).await.expect("accept");
    let call = f.next_answered().await;
    assert!(call.offer.group.is_some(), "the roster reaches the engine");
    for _ in 0..2 {
        let (_media, format) = f.attach_told(true, false).await;
        assert_eq!(format, pb::CallAudioFormat::OpusInMlow);
    }
    f.logged.cleanup().await;
}
