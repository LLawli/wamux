//! #304: one wire case per library call event, none dropped.

use bytes::Bytes;
use wacore::types::call::VideoState;
use wacore::types::group_call::{
    CallLinkMedia, GroupCallUpdate, ScreenShare, ScreenShareState, WaitingRoom,
};
use wacore::voip_control::{
    MediaAudioCodec, MediaAudioFormat, MediaCloseReason, MediaCodecDecisionSource,
    MediaEncodedFrame, MediaGroupControlKind, MediaRtcpFeedback, MediaRtcpReportBlock,
    MediaSilenceReason, MediaVideoUpgradeToken,
};
use whatsapp_rust::Jid;
use whatsapp_rust::voip::CallEvent;

use super::*;
use crate::proto::v1::call_media_event::Event as Wire;

const PEER: &str = "100000000000001@lid";
const DEVICE: &str = "100000000000001:4@lid";

fn lib(value: &str) -> Jid {
    value.parse().expect("test jid parses")
}

fn wire(value: &str) -> Option<pb::Jid> {
    Some(pb::Jid {
        value: value.to_string(),
    })
}

fn check(event: CallEvent, want: Wire) {
    assert_eq!(media_event_of(&event).event, Some(want), "{event:?}");
}

#[test]
fn events_without_a_payload_keep_their_own_case() {
    let empty = pb::Empty {};
    check(CallEvent::RelayAllocated, Wire::RelayAllocated(empty));
    check(CallEvent::MediaConnected, Wire::MediaConnected(empty));
    check(
        CallEvent::RelayAllocateTimedOut,
        Wire::RelayAllocateTimedOut(empty),
    );
    check(
        CallEvent::RelayReconnectTimedOut,
        Wire::RelayReconnectTimedOut(empty),
    );
    check(
        CallEvent::VideoKeyframeNeeded,
        Wire::VideoKeyframeNeeded(empty),
    );
    check(
        CallEvent::WaitingRoomHeartbeatFailed,
        Wire::WaitingRoomHeartbeatFailed(empty),
    );
    check(CallEvent::GroupRekeyFailed, Wire::GroupRekeyFailed(empty));
}

#[test]
fn setup_and_format_failures_carry_their_values() {
    check(
        CallEvent::RelayAllocateFailed(401),
        Wire::RelayAllocateFailed(pb::CallRelayAllocateFailed { error_code: 401 }),
    );
    check(
        CallEvent::MediaSetupFailed("no relay".to_string()),
        Wire::MediaSetupFailed(pb::CallMediaSetupFailed {
            reason: "no relay".to_string(),
        }),
    );
    check(
        CallEvent::AudioFormatMismatch {
            expected_rate: 16000,
            received_rates: vec![8000, 48000],
        },
        Wire::AudioFormatMismatch(pb::CallAudioFormatMismatch {
            expected_rate: 16000,
            received_rates: vec![8000, 48000],
        }),
    );
}

#[test]
fn foreign_audio_crosses_whole() {
    check(
        CallEvent::ForeignAudio(Bytes::from_static(&[1, 2])),
        Wire::ForeignAudio(vec![1, 2]),
    );
    let frame = MediaEncodedFrame::builder()
        .format(MediaAudioFormat::OPUS_16KHZ_60MS)
        .codec(MediaAudioCodec::Mlow)
        .data(Bytes::from_static(&[3]))
        .payload_type(120)
        .sequence_number(2)
        .timestamp(1920)
        .marker(false)
        .device(lib(DEVICE))
        .build();
    check(
        CallEvent::ForeignGroupAudio(frame),
        Wire::ForeignGroupAudio(pb::CallAudioFrame {
            data: vec![3],
            codec: pb::CallAudioCodecKind::Mlow as i32,
            payload_type: 120,
            sequence_number: 2,
            timestamp: 1920,
            marker: false,
            sender: None,
            device: wire(DEVICE),
            pid: None,
        }),
    );
}

#[test]
fn a_video_upgrade_request_carries_the_token_to_accept_it() {
    check(
        CallEvent::PeerVideoStateChanged {
            source: lib(DEVICE),
            call_creator: lib(PEER),
            state: VideoState::UpgradeRequestV2,
            orientation: Some(3),
            upgrade_token: Some(MediaVideoUpgradeToken::from_parts(5, 6)),
        },
        Wire::PeerVideoState(pb::CallPeerVideoState {
            source: wire(DEVICE),
            call_creator: wire(PEER),
            state: pb::CallVideoStateKind::UpgradeRequestV2 as i32,
            state_code: 0,
            orientation: Some(3),
            upgrade_token: Some(pb::CallAcceptVideoUpgrade {
                generation: 5,
                epoch: 6,
            }),
        }),
    );
}

#[test]
fn group_snapshots_cross() {
    let update = GroupCallUpdate::builder()
        .call_id("CALL-304".to_string())
        .call_creator(lib(PEER))
        .transaction_id(4)
        .media("audio".to_string())
        .connected_limit(32)
        .joinable(true)
        .av_upgradable(false)
        .rekey_requested(false)
        .participants(Vec::new())
        .build();
    let Some(Wire::GroupUpdated(got)) =
        media_event_of(&CallEvent::GroupUpdated(Box::new(update))).event
    else {
        panic!("expected group_updated");
    };
    assert_eq!((got.call_id.as_str(), got.transaction_id), ("CALL-304", 4));
    let room = WaitingRoom::builder()
        .call_id("CALL-304".to_string())
        .call_creator(lib(PEER))
        .link_token("token".to_string())
        .media(CallLinkMedia::Audio)
        .enabled(true)
        .is_admin(false)
        .users(Vec::new())
        .build();
    let Some(Wire::WaitingRoomUpdated(got)) =
        media_event_of(&CallEvent::WaitingRoomUpdated(Box::new(room))).event
    else {
        panic!("expected waiting_room_updated");
    };
    assert_eq!(got.link_token, "token");
}

#[test]
fn participant_actions_cross() {
    check(
        CallEvent::GroupControlRejected {
            control: MediaGroupControlKind::Reaction,
        },
        Wire::GroupControlRejected(pb::CallGroupControlRejected {
            control: pb::CallGroupControlKind::Reaction as i32,
        }),
    );
    check(
        CallEvent::HandRaised {
            participant: lib(PEER),
            raised: true,
        },
        Wire::HandRaised(pb::CallHandRaised {
            participant: wire(PEER),
            raised: true,
        }),
    );
    check(
        CallEvent::ScreenShareChanged {
            participant: lib(PEER),
            screen_share: ScreenShare::new(ScreenShareState::Started, Some(2)),
        },
        Wire::ScreenShareChanged(pb::CallScreenShareChanged {
            participant: wire(PEER),
            screen_share: Some(pb::CallScreenShare {
                state: pb::ScreenShareState::Started as i32,
                version: ScreenShare::new(ScreenShareState::Started, Some(2)).version,
                screen_share_id: Some(2),
            }),
        }),
    );
    check(
        CallEvent::Reaction {
            participant: lib(PEER),
            device: lib(DEVICE),
            pid: Some(1),
            emoji: Some("🎵".to_string()),
            removed: false,
        },
        Wire::Reaction(pb::CallReaction {
            participant: wire(PEER),
            device: wire(DEVICE),
            pid: Some(1),
            emoji: Some("🎵".to_string()),
            removed: false,
        }),
    );
}

#[test]
fn rtcp_reports_cross_field_by_field() {
    let block = MediaRtcpReportBlock::builder()
        .ssrc(1)
        .fraction_lost(2)
        .cumulative_lost(-3)
        .extended_highest_sequence(4)
        .jitter(5)
        .last_sender_report(6)
        .delay_since_last_sender_report(7)
        .profile_extension(vec![8])
        .build();
    let feedback = MediaRtcpFeedback::builder()
        .packet_type(206)
        .fmt(1)
        .sender_ssrc(9)
        .media_ssrc(10)
        .fci(vec![11])
        .build();
    check(
        CallEvent::RtcpReceived {
            packet_types: vec![200, 206],
            sender_ssrc: 12,
            referenced_ssrcs: vec![13],
            reports_audio: true,
            reports_video: false,
            report_blocks: vec![block],
            feedback: vec![feedback],
        },
        Wire::RtcpReceived(pb::CallRtcpReceived {
            packet_types: vec![200, 206],
            sender_ssrc: 12,
            referenced_ssrcs: vec![13],
            reports_audio: true,
            reports_video: false,
            report_blocks: vec![pb::CallRtcpReportBlock {
                ssrc: 1,
                fraction_lost: 2,
                cumulative_lost: -3,
                extended_highest_sequence: 4,
                jitter: 5,
                last_sender_report: 6,
                delay_since_last_sender_report: 7,
                profile_extension: vec![8],
            }],
            feedback: vec![pb::CallRtcpFeedback {
                packet_type: 206,
                fmt: 1,
                sender_ssrc: 9,
                media_ssrc: 10,
                fci: vec![11],
            }],
        }),
    );
}

#[test]
fn media_health_events_keep_their_numbers_and_reasons() {
    check(
        CallEvent::OutboundMediaDropped {
            video_access_units: 2,
            packets: 30,
        },
        Wire::OutboundMediaDropped(pb::CallOutboundMediaDropped {
            video_access_units: 2,
            packets: 30,
        }),
    );
    check(
        CallEvent::AudioSilent {
            silent_for_ms: 4000,
            rtp_received: 3,
            frames_produced: 0,
            dominant_reason: MediaSilenceReason::AuthenticationFailing,
        },
        Wire::AudioSilent(pb::CallAudioSilent {
            silent_for_ms: 4000,
            rtp_received: 3,
            frames_produced: 0,
            dominant_reason: pb::CallSilenceReason::AuthenticationFailing as i32,
        }),
    );
    check(
        CallEvent::AudioCodecSwitched {
            from: MediaAudioCodec::Mlow,
            to: MediaAudioCodec::Opus,
            source: MediaCodecDecisionSource::Content,
            packets_observed: 8,
        },
        Wire::AudioCodecSwitched(pb::CallAudioCodecSwitched {
            from: pb::CallAudioCodecKind::Mlow as i32,
            to: pb::CallAudioCodecKind::Opus as i32,
            source: pb::CallCodecDecisionSource::Content as i32,
            packets_observed: 8,
        }),
    );
    check(
        CallEvent::AudioCodecSourceIsFixed {
            sending: MediaAudioCodec::Opus,
            peer_expects: MediaAudioCodec::Mlow,
            source: MediaCodecDecisionSource::Negotiated,
        },
        Wire::AudioCodecSourceIsFixed(pb::CallAudioCodecSourceIsFixed {
            sending: pb::CallAudioCodecKind::Opus as i32,
            peer_expects: pb::CallAudioCodecKind::Mlow as i32,
            source: pb::CallCodecDecisionSource::Negotiated as i32,
        }),
    );
    check(
        CallEvent::AudioReceptionStalled { silent_for_ms: 900 },
        Wire::AudioReceptionStalled(pb::CallAudioReceptionStalled { silent_for_ms: 900 }),
    );
}

#[test]
fn every_close_reason_crosses_with_the_library_text() {
    let cases = [
        (MediaCloseReason::Local, pb::CallCloseReason::Local, ""),
        (
            MediaCloseReason::RelayDisconnected,
            pb::CallCloseReason::RelayDisconnected,
            "",
        ),
        (
            MediaCloseReason::SendFailed("pipe".to_string()),
            pb::CallCloseReason::SendFailed,
            "pipe",
        ),
        (
            MediaCloseReason::SetupFailed("dtls".to_string()),
            pb::CallCloseReason::SetupFailed,
            "dtls",
        ),
    ];
    for (reason, kind, detail) in cases {
        check(
            CallEvent::Closed(reason),
            Wire::Closed(pb::CallClosed {
                reason: kind as i32,
                detail: detail.to_string(),
            }),
        );
    }
}
