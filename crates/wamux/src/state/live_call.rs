//! One answered call (#304): the ports its media crosses and the commands a
//! stream may give it. Payloads are relayed as they come; nothing is queued
//! beyond the bounded ports, and a full port drops.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use async_channel::TrySendError;
use bytes::Bytes;
use whatsapp_rust::voip::{CallEvent, EncodedAudioFrame, VideoFrame};

use super::call_holder::{Attachment, HolderSeat, Listening};
use crate::domain::call_engine::{AnswerPorts, LiveCall, UpgradeToken, VideoPorts};
use crate::error::WamuxError;
use crate::proto::v1 as pb;

/// Outbound Opus packets waiting for the library: 480 ms, past which a client
/// is not pacing and the audio would be late anyway.
const AUDIO_OUTBOUND_QUEUE: usize = 8;
/// Outbound access units waiting for the library, which queues four more.
const VIDEO_OUTBOUND_QUEUE: usize = 4;
const AUDIO_INBOUND_QUEUE: usize = 32;
const VIDEO_INBOUND_QUEUE: usize = 8;

/// The core's receiving ends, drained by the call's pump.
pub(super) struct PeerMedia {
    pub(super) audio: async_channel::Receiver<EncodedAudioFrame>,
    pub(super) video: async_channel::Receiver<VideoFrame>,
}

/// The core's sending ends, kept while the call lives.
pub(super) struct CallPorts {
    audio_outbound: async_channel::Sender<Bytes>,
    /// Cloned into every video attachment, so one receiver serves the call
    /// through video stopping and starting.
    video_inbound: async_channel::Sender<VideoFrame>,
    /// `None` while the call has no outbound video.
    video_outbound: Mutex<Option<async_channel::Sender<Vec<u8>>>>,
}

/// The ports of a call about to be answered: the engine's half, the half the
/// call keeps to send with, and the half its pump reads.
pub(super) fn open_ports(video: bool) -> (AnswerPorts, CallPorts, PeerMedia) {
    let (audio_outbound, audio_source) = async_channel::bounded(AUDIO_OUTBOUND_QUEUE);
    let (audio_sink, audio) = async_channel::bounded(AUDIO_INBOUND_QUEUE);
    let (video_inbound, peer_video) = async_channel::bounded(VIDEO_INBOUND_QUEUE);
    let (video_outbound, video_ports) = if video {
        let (sender, ports) = video_ports(&video_inbound);
        (Some(sender), Some(ports))
    } else {
        (None, None)
    };
    let engine = AnswerPorts {
        audio_outbound: audio_source,
        audio_inbound: audio_sink,
        video: video_ports,
    };
    let kept = CallPorts {
        audio_outbound,
        video_inbound,
        video_outbound: Mutex::new(video_outbound),
    };
    let peer = PeerMedia {
        audio,
        video: peer_video,
    };
    (engine, kept, peer)
}

/// A fresh outbound video channel and the engine's ports around it.
fn video_ports(
    inbound: &async_channel::Sender<VideoFrame>,
) -> (async_channel::Sender<Vec<u8>>, VideoPorts) {
    let (sender, outbound) = async_channel::bounded(VIDEO_OUTBOUND_QUEUE);
    let ports = VideoPorts {
        outbound,
        inbound: inbound.clone(),
    };
    (sender, ports)
}

pub struct LiveCallSession {
    call_id: String,
    call: Arc<dyn LiveCall>,
    pub(super) seat: HolderSeat,
    ports: CallPorts,
}

impl LiveCallSession {
    pub(super) fn new(
        call_id: String,
        call: Arc<dyn LiveCall>,
        ports: CallPorts,
        grace: Duration,
    ) -> Self {
        let mut attached = pb::CallAttached::default();
        attached.set_audio_format(call.audio_format());
        Self {
            call_id,
            call,
            seat: HolderSeat::new(grace).announcing(attached),
            ports,
        }
    }

    pub fn call_id(&self) -> &str {
        &self.call_id
    }

    pub(super) fn events(&self) -> Option<async_channel::Receiver<CallEvent>> {
        self.call.events()
    }

    pub(super) async fn wait_ended(&self) {
        self.call.wait_ended().await;
    }

    /// Take over the call's stream; `NotFound` once the call is ending.
    pub fn attach(&self, listening: Listening) -> Result<Attachment, WamuxError> {
        self.seat
            .attach(listening)
            .ok_or_else(|| no_such_call(&self.call_id))
    }

    /// The stream `holder` ended.
    pub fn release(&self, holder: u64) {
        self.seat.release(holder);
    }

    /// End the call: no new stream, tell the peer, tear the media down. The
    /// pump closes the holding stream once the call reports its end.
    pub(super) async fn hang_up(&self) {
        self.seat.seal();
        self.call.terminate().await;
    }

    /// A full port drops the packet in silence: audio is loss tolerant.
    pub fn send_audio(&self, packet: Vec<u8>) -> Result<(), WamuxError> {
        match self.ports.audio_outbound.try_send(Bytes::from(packet)) {
            Ok(()) | Err(TrySendError::Full(_)) => Ok(()),
            Err(TrySendError::Closed(_)) => Err(WamuxError::FailedPrecondition(
                "the call no longer takes audio".into(),
            )),
        }
    }

    /// A dropped access unit is reported, unlike audio: every later delta
    /// refers to it, and only the client can make the keyframe that recovers.
    pub fn send_video(&self, access_unit: Vec<u8>) -> Result<(), WamuxError> {
        let mut outbound = self.video_outbound();
        let refused = |reason: &str| Err(WamuxError::FailedPrecondition(reason.into()));
        let Some(sender) = outbound.as_ref() else {
            return refused("the call has no outbound video");
        };
        match sender.try_send(access_unit) {
            Ok(()) => Ok(()),
            Err(TrySendError::Full(_)) => {
                refused("the outbound video queue is full: the access unit was dropped")
            }
            Err(TrySendError::Closed(_)) => {
                *outbound = None;
                refused("the call stopped taking video")
            }
        }
    }

    pub async fn start_video(&self) -> Result<(), WamuxError> {
        let (sender, ports) = video_ports(&self.ports.video_inbound);
        self.call.start_video(ports).await?;
        *self.video_outbound() = Some(sender);
        Ok(())
    }

    pub async fn accept_video(&self, token: UpgradeToken) -> Result<(), WamuxError> {
        let (sender, ports) = video_ports(&self.ports.video_inbound);
        self.call.accept_video(token, ports).await?;
        *self.video_outbound() = Some(sender);
        Ok(())
    }

    /// Outbound video is closed first, whatever the signaling then answers:
    /// the client asked to stop sending.
    pub async fn stop_video(&self) -> Result<(), WamuxError> {
        *self.video_outbound() = None;
        self.call.stop_video().await
    }

    pub fn request_keyframe(&self, immediate: bool) {
        self.call.request_keyframe(immediate);
    }

    fn video_outbound(&self) -> std::sync::MutexGuard<'_, Option<async_channel::Sender<Vec<u8>>>> {
        self.ports
            .video_outbound
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

pub(super) fn no_such_call(call_id: &str) -> WamuxError {
    WamuxError::NotFound(format!("no answered call '{call_id}'"))
}
