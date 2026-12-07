use super::*;

const BOTH: Listening = Listening {
    audio: true,
    video: true,
};

fn queued(attachment: &mut Attachment) -> Vec<Part> {
    let mut parts = Vec::new();
    while let Ok(item) = attachment.responses.try_recv() {
        parts.extend(item.expect("a response").part);
    }
    parts
}

#[tokio::test]
async fn a_flood_of_media_leaves_room_for_events() {
    let seat = HolderSeat::new(Duration::from_secs(30));
    let mut held = seat.attach(BOTH).expect("attach");
    for _ in 0..HOLDER_QUEUE * 2 {
        seat.deliver_audio(pb::CallAudioFrame::default);
    }
    seat.deliver_event(pb::CallMediaEvent::default());
    let parts = queued(&mut held);
    assert_eq!(parts.len(), HOLDER_QUEUE - EVENT_RESERVE + 1);
    assert!(matches!(parts.last(), Some(Part::Event(_))));
}

#[tokio::test]
async fn an_ending_call_takes_no_new_stream() {
    let seat = HolderSeat::new(Duration::from_secs(30));
    seat.seal();
    assert!(seat.attach(BOTH).is_none());
}

#[tokio::test(start_paused = true)]
async fn only_an_unheld_call_expires() {
    let seat = HolderSeat::new(Duration::from_secs(1));
    let held = seat.attach(BOTH).expect("attach");
    tokio::time::advance(Duration::from_secs(2)).await;
    assert!(!seat.seal_if_expired());
    seat.release(held.id);
    assert!(!seat.seal_if_expired());
    tokio::time::advance(Duration::from_secs(2)).await;
    assert!(seat.seal_if_expired());
}
