//! The seam between the call RPCs and the media stack (#304). `AccountCalls`
//! and `CallService` only see these traits: the socket suites answer calls with
//! a fake engine, since a real relay needs WhatsApp on the other end, and
//! production uses `LibraryCallEngine` over `client.voip()`.

use std::sync::{Arc, Mutex, PoisonError};

use async_trait::async_trait;
use bytes::Bytes;
use wacore::types::call::IncomingCall;
use wacore::voip_control::MediaVideoUpgradeToken;
use whatsapp_rust::voip::{
    AudioFormat, CallEvent, CallEvents, CallHandle, CallTermination, EncodedAudioFrame,
    KeyframeUrgency, VideoFrame,
};
use whatsapp_rust::{CallError, Client};

use crate::error::{WamuxError, client_err};
use crate::proto::v1 as pb;

/// The core's ends of a call's video: access units to send, and the peer's.
pub struct VideoPorts {
    pub outbound: async_channel::Receiver<Vec<u8>>,
    pub inbound: async_channel::Sender<VideoFrame>,
}

/// The core's ends of a call's media, handed to the engine when it answers.
pub struct AnswerPorts {
    /// One 60 ms Opus packet per item, in the call's `CallAudioFormat`.
    pub audio_outbound: async_channel::Receiver<Bytes>,
    pub audio_inbound: async_channel::Sender<EncodedAudioFrame>,
    /// `None` answers without video.
    pub video: Option<VideoPorts>,
}

/// An upgrade token as it crosses the socket.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UpgradeToken {
    pub generation: u64,
    pub epoch: u64,
}

/// How an offer has to be answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AnswerPlan {
    /// The offer invites into a group call and carries nothing to dial: the
    /// invitation is accepted on its own first, which is what brings the relay.
    pub accept_invitation_first: bool,
    /// The shape of the audio packets the call will carry, both ways.
    pub audio: pb::CallAudioFormat,
}

/// The plan for `offer`.
///
/// A group call carries Opus inside MLow's framing: answered in standard Opus,
/// the phones in a group play nothing (measured live). A direct call carries
/// standard Opus.
pub fn answer_plan(offer: &IncomingCall) -> AnswerPlan {
    let Some(group) = offer.group.as_deref() else {
        return AnswerPlan {
            accept_invitation_first: false,
            audio: pb::CallAudioFormat::StandardOpus,
        };
    };
    AnswerPlan {
        accept_invitation_first: offer.media().is_none() && group.relay.is_none(),
        audio: pb::CallAudioFormat::OpusInMlow,
    }
}

/// The library's name for a planned packet shape.
fn library_audio_format(planned: pb::CallAudioFormat) -> AudioFormat {
    match planned {
        pb::CallAudioFormat::OpusInMlow => AudioFormat::OPUS_MLOW_16KHZ_60MS,
        // `answer_plan` never leaves the format unspecified.
        pb::CallAudioFormat::StandardOpus | pb::CallAudioFormat::Unspecified => {
            AudioFormat::OPUS_16KHZ_60MS
        }
    }
}

/// Accept a group invitation on its own, ahead of the media answer. Measured
/// live on an invitation with no media block and no relay: answered through
/// `accept` alone, the server never acknowledged the library's accept (the one
/// carrying capability and voip_settings), no relay came and the call timed out.
/// Nothing waits here: `accept` itself waits for the relay, within the
/// library's own bound.
async fn accept_invitation(client: &Client, offer: &IncomingCall) -> Result<(), WamuxError> {
    let voip = client.voip();
    voip.preaccept_group_invite(offer)
        .await
        .map_err(call_failure)?;
    voip.accept_group_invite(offer).await.map_err(call_failure)
}

/// Answers a ringing offer.
#[async_trait]
pub trait CallEngine: Send + Sync + 'static {
    async fn answer(
        &self,
        client: Arc<Client>,
        offer: &IncomingCall,
        ports: AnswerPorts,
    ) -> Result<Arc<dyn LiveCall>, WamuxError>;
}

/// One answered call.
#[async_trait]
pub trait LiveCall: Send + Sync + 'static {
    /// The shape of the audio packets this call carries.
    fn audio_format(&self) -> pb::CallAudioFormat;
    /// The call's event stream; the engine hands it out once.
    fn events(&self) -> Option<async_channel::Receiver<CallEvent>>;
    async fn start_video(&self, ports: VideoPorts) -> Result<(), WamuxError>;
    async fn accept_video(&self, token: UpgradeToken, ports: VideoPorts) -> Result<(), WamuxError>;
    async fn stop_video(&self) -> Result<(), WamuxError>;
    /// Ask the peer for a keyframe.
    fn request_keyframe(&self, immediate: bool);
    /// Resolves once the media task has finished, whatever ended it.
    async fn wait_ended(&self);
    /// Hang up: tell the peer and tear the media down.
    async fn terminate(&self);
}

/// The production engine: `client.voip()` with encoded audio, so no codec runs
/// in the core.
pub struct LibraryCallEngine;

#[async_trait]
impl CallEngine for LibraryCallEngine {
    /// One builder answers both kinds of offer: the library takes the direct or
    /// the group path from the offer itself, and a group offer needs the
    /// ringing generation the library stamped on the event, which the retained
    /// clone keeps.
    async fn answer(
        &self,
        client: Arc<Client>,
        offer: &IncomingCall,
        ports: AnswerPorts,
    ) -> Result<Arc<dyn LiveCall>, WamuxError> {
        let plan = answer_plan(offer);
        if plan.accept_invitation_first {
            accept_invitation(&client, offer).await?;
        }
        let voip = client.voip();
        // Opus on both kinds of call. On a direct call the library refuses to
        // answer when the peer's capability selects another codec than the one
        // declared here, and standard Opus is never overridden that way. It
        // makes no such call-wide choice for a group.
        let mut answer = voip.accept(offer).encoded_audio(
            library_audio_format(plan.audio),
            ports.audio_outbound,
            ports.audio_inbound,
        );
        if let Some(video) = ports.video {
            answer = answer.video(video.outbound, video.inbound);
        }
        let handle = answer.start().await.map_err(call_failure)?;
        Ok(Arc::new(LibraryCall::over(handle, plan.audio)))
    }
}

/// A library call behind the seam.
struct LibraryCall {
    handle: CallHandle,
    /// The packet shape negotiated when the call was answered.
    audio: pb::CallAudioFormat,
    events: Mutex<Option<async_channel::Receiver<CallEvent>>>,
}

impl LibraryCall {
    fn over(handle: CallHandle, audio: pb::CallAudioFormat) -> Self {
        let events = handle.take_events().map(forwarded_events);
        Self {
            handle,
            audio,
            events: Mutex::new(events),
        }
    }

    /// Whether the peer's direction is video already. The library then refuses
    /// an upgrade request (`start_video`) and takes `resume_video` instead.
    fn peer_sends_video(&self) -> bool {
        self.handle
            .video_states()
            .is_some_and(|(_, peer)| !peer.is_inactive_for_call_mode())
    }
}

/// The library hands its event queue out as an owned reader, not as a channel,
/// so one task forwards it. The channel holds one event: whatever backs up
/// stays in the library's bounded queue, under the library's overflow policy.
fn forwarded_events(mut events: CallEvents) -> async_channel::Receiver<CallEvent> {
    let (forward, forwarded) = async_channel::bounded(1);
    tokio::spawn(async move {
        loop {
            tokio::select! {
                () = forward.closed() => break,
                event = events.recv() => {
                    let Ok(event) = event else { break };
                    if forward.send(event).await.is_err() {
                        break;
                    }
                }
            }
        }
    });
    forwarded
}

#[async_trait]
impl LiveCall for LibraryCall {
    fn audio_format(&self) -> pb::CallAudioFormat {
        self.audio
    }

    fn events(&self) -> Option<async_channel::Receiver<CallEvent>> {
        self.events
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }

    /// Turning our video on is two library operations, told apart by what the
    /// call already is.
    async fn start_video(&self, ports: VideoPorts) -> Result<(), WamuxError> {
        let started = if self.peer_sends_video() {
            self.handle
                .resume_video(ports.outbound, ports.inbound)
                .await
        } else {
            self.handle.start_video(ports.outbound, ports.inbound).await
        };
        started.map_err(call_failure)
    }

    async fn accept_video(&self, token: UpgradeToken, ports: VideoPorts) -> Result<(), WamuxError> {
        let request = MediaVideoUpgradeToken::from_parts(token.generation, token.epoch);
        self.handle
            .accept_video(request, ports.outbound, ports.inbound)
            .await
            .map_err(call_failure)
    }

    async fn stop_video(&self) -> Result<(), WamuxError> {
        self.handle.stop_video().await.map_err(call_failure)
    }

    fn request_keyframe(&self, immediate: bool) {
        let urgency = if immediate {
            KeyframeUrgency::Immediate
        } else {
            KeyframeUrgency::Coalesced
        };
        self.handle.request_peer_keyframe(urgency);
    }

    async fn wait_ended(&self) {
        self.handle.wait_ended().await;
    }

    /// Dropping a `CallHandle` leaves the call running, so this is the only way
    /// the core ends one.
    async fn terminate(&self) {
        match self.handle.terminate().await {
            CallTermination::PeerNotified | CallTermination::AlreadyEnded => {}
            other => tracing::warn!(
                call_id = %self.handle.call_id(),
                outcome = ?other,
                "call ended locally; the peer may not have been told"
            ),
        }
    }
}

/// A refusal about the offer or the call's state keeps the library's own text,
/// which names no internal state; anything about transport or crypto stays an
/// opaque client error.
fn call_failure(err: CallError) -> WamuxError {
    match err {
        CallError::EmptyCallId => WamuxError::InvalidArgument(err.to_string()),
        CallError::NotAnOffer
        | CallError::AudioFormatNotOffered(_)
        | CallError::EncodedAudioCodecNotNegotiated { .. }
        | CallError::VideoNotOffered
        | CallError::CallEndedDuringSetup
        | CallError::VideoUpgradeExpired
        | CallError::Media(_) => WamuxError::FailedPrecondition(err.to_string()),
        other => client_err(other),
    }
}

#[cfg(test)]
#[path = "call_engine_tests.rs"]
mod tests;
