//! #320: `PeerMuteChanged` has its own wire case instead of `unmapped`.

use whatsapp_rust::Jid;
use whatsapp_rust::voip::CallEvent;

use super::*;
use crate::proto::v1::call_media_event::Event as Wire;

const PEER: &str = "100000000000001@lid";

fn mute(muted: bool) -> Option<Wire> {
    let participant: Jid = PEER.parse().expect("test jid parses");
    media_event_of(&CallEvent::PeerMuteChanged { participant, muted }).event
}

#[test]
fn a_peer_mute_and_unmute_each_carry_the_participant() {
    for muted in [true, false] {
        assert_eq!(
            mute(muted),
            Some(Wire::PeerMuteChanged(pb::CallPeerMuteChanged {
                participant: Some(pb::Jid {
                    value: PEER.to_string()
                }),
                muted,
            })),
            "muted = {muted}"
        );
    }
}
