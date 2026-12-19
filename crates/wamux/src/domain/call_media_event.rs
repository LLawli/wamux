//! The media plane's values as the contract's (#304): one wire event per
//! library `CallEvent`, and the peer's frames by value. Pure.

use wacore::voip_control::{
    MediaAudioCodec, MediaCloseReason, MediaCodecDecisionSource, MediaGroupControlKind,
    MediaRtcpFeedback, MediaRtcpReportBlock, MediaSilenceReason, MediaVideoUpgradeToken,
};
use wamux_types::call_enums::video_state_of;
use wamux_types::{relay_lib_jid, relay_optional_lib_jid};
use whatsapp_rust::Jid;
use whatsapp_rust::voip::{CallEvent, EncodedAudioFrame, VideoFrame, VideoState};

use super::call_event::{group_update, screen_share_payload, waiting_room};
use crate::proto::v1 as pb;
use crate::proto::v1::call_media_event::Event as Wire;

/// One library event of an answered call. Nothing is filtered.
pub fn media_event_of(event: &CallEvent) -> pb::CallMediaEvent {
    pb::CallMediaEvent {
        event: Some(relay_event(event)),
    }
}

/// One packet the peer sent.
pub fn audio_frame_of(frame: &EncodedAudioFrame) -> pb::CallAudioFrame {
    pb::CallAudioFrame {
        data: frame.data.to_vec(),
        codec: codec_kind(frame.codec) as i32,
        payload_type: u32::from(frame.payload_type),
        sequence_number: u32::from(frame.sequence_number),
        timestamp: frame.timestamp,
        marker: frame.marker,
        sender: relay_optional_lib_jid(frame.sender.as_ref()),
        device: relay_optional_lib_jid(frame.device.as_ref()),
        pid: frame.pid,
    }
}

/// One access unit the peer sent.
pub fn video_frame_of(frame: VideoFrame) -> pb::CallVideoFrame {
    pb::CallVideoFrame {
        sender: relay_optional_lib_jid(frame.sender.as_ref()),
        device: relay_optional_lib_jid(frame.device.as_ref()),
        pid: frame.pid,
        keyframe: frame.keyframe,
        orientation: u32::from(frame.orientation),
        timestamp: frame.timestamp,
        data: frame.data,
    }
}

/// The match is split across four functions, each handing what it does not
/// know to the next; the last one owns the wildcard.
fn relay_event(event: &CallEvent) -> Wire {
    let empty = pb::Empty {};
    match event {
        CallEvent::RelayAllocated => Wire::RelayAllocated(empty),
        CallEvent::MediaConnected => Wire::MediaConnected(empty),
        CallEvent::RelayAllocateFailed(code) => {
            Wire::RelayAllocateFailed(pb::CallRelayAllocateFailed {
                error_code: u32::from(*code),
            })
        }
        CallEvent::RelayAllocateTimedOut => Wire::RelayAllocateTimedOut(empty),
        CallEvent::MediaSetupFailed(reason) => Wire::MediaSetupFailed(pb::CallMediaSetupFailed {
            reason: reason.clone(),
        }),
        CallEvent::RelayReconnectTimedOut => Wire::RelayReconnectTimedOut(empty),
        CallEvent::VideoKeyframeNeeded => Wire::VideoKeyframeNeeded(empty),
        CallEvent::Closed(reason) => Wire::Closed(closed(reason)),
        _ => participant_event(event),
    }
}

fn participant_event(event: &CallEvent) -> Wire {
    let empty = pb::Empty {};
    match event {
        CallEvent::PeerVideoStateChanged {
            source,
            call_creator,
            state,
            orientation,
            upgrade_token,
        } => Wire::PeerVideoState(peer_video_state(
            (source, call_creator),
            *state,
            *orientation,
            *upgrade_token,
        )),
        CallEvent::GroupUpdated(update) => Wire::GroupUpdated(group_update(update)),
        CallEvent::WaitingRoomUpdated(room) => Wire::WaitingRoomUpdated(waiting_room(room)),
        CallEvent::WaitingRoomHeartbeatFailed => Wire::WaitingRoomHeartbeatFailed(empty),
        CallEvent::GroupControlRejected { control } => {
            Wire::GroupControlRejected(pb::CallGroupControlRejected {
                control: control_kind(*control) as i32,
            })
        }
        CallEvent::GroupRekeyFailed => Wire::GroupRekeyFailed(empty),
        CallEvent::HandRaised {
            participant,
            raised,
        } => Wire::HandRaised(pb::CallHandRaised {
            participant: relay_lib_jid(participant),
            raised: *raised,
        }),
        CallEvent::ScreenShareChanged {
            participant,
            screen_share,
        } => Wire::ScreenShareChanged(pb::CallScreenShareChanged {
            participant: relay_lib_jid(participant),
            screen_share: Some(screen_share_payload(screen_share)),
        }),
        _ => report_event(event),
    }
}

fn report_event(event: &CallEvent) -> Wire {
    match event {
        CallEvent::Reaction {
            participant,
            device,
            pid,
            emoji,
            removed,
        } => Wire::Reaction(pb::CallReaction {
            participant: relay_lib_jid(participant),
            device: relay_lib_jid(device),
            pid: *pid,
            emoji: emoji.clone(),
            removed: *removed,
        }),
        CallEvent::RtcpReceived {
            packet_types,
            sender_ssrc,
            referenced_ssrcs,
            reports_audio,
            reports_video,
            report_blocks,
            feedback,
        } => Wire::RtcpReceived(pb::CallRtcpReceived {
            packet_types: packet_types.clone(),
            sender_ssrc: *sender_ssrc,
            referenced_ssrcs: referenced_ssrcs.clone(),
            reports_audio: *reports_audio,
            reports_video: *reports_video,
            report_blocks: report_blocks.iter().map(report_block).collect(),
            feedback: feedback.iter().map(rtcp_feedback).collect(),
        }),
        CallEvent::OutboundMediaDropped {
            video_access_units,
            packets,
        } => Wire::OutboundMediaDropped(pb::CallOutboundMediaDropped {
            video_access_units: *video_access_units,
            packets: *packets,
        }),
        CallEvent::PeerMuteChanged { participant, muted } => {
            Wire::PeerMuteChanged(peer_mute_changed(participant, *muted))
        }
        _ => audio_health_event(event),
    }
}

fn peer_mute_changed(participant: &Jid, muted: bool) -> pb::CallPeerMuteChanged {
    pb::CallPeerMuteChanged {
        participant: relay_lib_jid(participant),
        muted,
    }
}

fn audio_health_event(event: &CallEvent) -> Wire {
    match event {
        CallEvent::ForeignAudio(data) => Wire::ForeignAudio(data.to_vec()),
        CallEvent::ForeignGroupAudio(frame) => Wire::ForeignGroupAudio(audio_frame_of(frame)),
        CallEvent::AudioFormatMismatch {
            expected_rate,
            received_rates,
        } => Wire::AudioFormatMismatch(pb::CallAudioFormatMismatch {
            expected_rate: *expected_rate,
            received_rates: received_rates.clone(),
        }),
        CallEvent::AudioSilent {
            silent_for_ms,
            rtp_received,
            frames_produced,
            dominant_reason,
        } => Wire::AudioSilent(pb::CallAudioSilent {
            silent_for_ms: *silent_for_ms,
            rtp_received: *rtp_received,
            frames_produced: *frames_produced,
            dominant_reason: silence_reason(*dominant_reason) as i32,
        }),
        CallEvent::AudioCodecSwitched {
            from,
            to,
            source,
            packets_observed,
        } => Wire::AudioCodecSwitched(pb::CallAudioCodecSwitched {
            from: codec_kind(*from) as i32,
            to: codec_kind(*to) as i32,
            source: decision_source(*source) as i32,
            packets_observed: *packets_observed,
        }),
        CallEvent::AudioCodecSourceIsFixed {
            sending,
            peer_expects,
            source,
        } => Wire::AudioCodecSourceIsFixed(pb::CallAudioCodecSourceIsFixed {
            sending: codec_kind(*sending) as i32,
            peer_expects: codec_kind(*peer_expects) as i32,
            source: decision_source(*source) as i32,
        }),
        CallEvent::AudioReceptionStalled { silent_for_ms } => {
            Wire::AudioReceptionStalled(pb::CallAudioReceptionStalled {
                silent_for_ms: *silent_for_ms,
            })
        }
        // `CallEvent` is #[non_exhaustive]: a variant the library adds later
        // still reaches the client, by name.
        other => Wire::Unmapped(unmapped_name(other)),
    }
}

/// The variant's name and nothing of its payload, as `RawEvent.kind` names an
/// unknown account event.
fn unmapped_name(event: &CallEvent) -> String {
    let debug = format!("{event:?}");
    let name = debug.split(['(', '{', ' ']).next().unwrap_or_default();
    name.to_string()
}

fn peer_video_state(
    (source, call_creator): (&Jid, &Jid),
    state: VideoState,
    orientation: Option<u8>,
    upgrade_token: Option<MediaVideoUpgradeToken>,
) -> pb::CallPeerVideoState {
    let (kind, state_code) = video_state_of(state);
    pb::CallPeerVideoState {
        source: relay_lib_jid(source),
        call_creator: relay_lib_jid(call_creator),
        state: kind as i32,
        state_code,
        orientation: orientation.map(u32::from),
        upgrade_token: upgrade_token.map(|token| pb::CallAcceptVideoUpgrade {
            generation: token.generation,
            epoch: token.epoch,
        }),
    }
}

fn closed(reason: &MediaCloseReason) -> pb::CallClosed {
    use pb::CallCloseReason as Kind;
    let (kind, detail) = match reason {
        MediaCloseReason::Local => (Kind::Local, String::new()),
        MediaCloseReason::RelayDisconnected => (Kind::RelayDisconnected, String::new()),
        MediaCloseReason::SendFailed(detail) => (Kind::SendFailed, detail.clone()),
        MediaCloseReason::SetupFailed(detail) => (Kind::SetupFailed, detail.clone()),
        _ => (Kind::Unknown, String::new()),
    };
    pb::CallClosed {
        reason: kind as i32,
        detail,
    }
}

fn codec_kind(codec: MediaAudioCodec) -> pb::CallAudioCodecKind {
    match codec {
        MediaAudioCodec::Mlow => pb::CallAudioCodecKind::Mlow,
        MediaAudioCodec::Opus => pb::CallAudioCodecKind::Opus,
        _ => pb::CallAudioCodecKind::Unknown,
    }
}

fn control_kind(control: MediaGroupControlKind) -> pb::CallGroupControlKind {
    match control {
        MediaGroupControlKind::Update => pb::CallGroupControlKind::Update,
        MediaGroupControlKind::Epoch => pb::CallGroupControlKind::Epoch,
        MediaGroupControlKind::Reaction => pb::CallGroupControlKind::Reaction,
        _ => pb::CallGroupControlKind::Unknown,
    }
}

fn silence_reason(reason: MediaSilenceReason) -> pb::CallSilenceReason {
    use pb::CallSilenceReason as Kind;
    match reason {
        MediaSilenceReason::NoDecoderForNegotiatedCodec => Kind::NoDecoderForNegotiatedCodec,
        MediaSilenceReason::AuthenticationFailing => Kind::AuthenticationFailing,
        MediaSilenceReason::UnexpectedPayloadType => Kind::UnexpectedPayloadType,
        MediaSilenceReason::CodecRejectingFrames => Kind::CodecRejectingFrames,
        MediaSilenceReason::CodecFlapping => Kind::CodecFlapping,
        _ => Kind::Unknown,
    }
}

fn decision_source(source: MediaCodecDecisionSource) -> pb::CallCodecDecisionSource {
    match source {
        MediaCodecDecisionSource::Negotiated => pb::CallCodecDecisionSource::Negotiated,
        MediaCodecDecisionSource::Content => pb::CallCodecDecisionSource::Content,
        _ => pb::CallCodecDecisionSource::Unknown,
    }
}

fn report_block(block: &MediaRtcpReportBlock) -> pb::CallRtcpReportBlock {
    pb::CallRtcpReportBlock {
        ssrc: block.ssrc,
        fraction_lost: u32::from(block.fraction_lost),
        cumulative_lost: block.cumulative_lost,
        extended_highest_sequence: block.extended_highest_sequence,
        jitter: block.jitter,
        last_sender_report: block.last_sender_report,
        delay_since_last_sender_report: block.delay_since_last_sender_report,
        profile_extension: block.profile_extension.clone(),
    }
}

fn rtcp_feedback(feedback: &MediaRtcpFeedback) -> pb::CallRtcpFeedback {
    pb::CallRtcpFeedback {
        packet_type: u32::from(feedback.packet_type),
        fmt: u32::from(feedback.fmt),
        sender_ssrc: feedback.sender_ssrc,
        media_ssrc: feedback.media_ssrc,
        fci: feedback.fci.clone(),
    }
}

#[cfg(test)]
#[path = "call_media_event_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "call_media_event_mute_tests.rs"]
mod mute_tests;
