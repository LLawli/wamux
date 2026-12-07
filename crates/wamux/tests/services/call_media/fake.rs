//! A `CallEngine` the test drives: it hands the core's media ports and every
//! command back to the test, and lets the test play the peer.

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use bytes::Bytes;
use tokio::sync::{mpsc, watch};
use wacore::types::call::IncomingCall;
use wamux::domain::call_engine::{AnswerPorts, CallEngine, LiveCall, UpgradeToken, VideoPorts};
use wamux::error::WamuxError;
use wamux::proto::v1 as pb;
use whatsapp_rust::Client;
use whatsapp_rust::voip::{CallEvent, EncodedAudioFrame};

pub enum Command {
    StartVideo(VideoPorts),
    AcceptVideo(UpgradeToken, VideoPorts),
    StopVideo,
    Keyframe { immediate: bool },
    Terminate,
}

/// One call the core asked the engine to answer.
pub struct Answered {
    pub offer: IncomingCall,
    /// What the core was given to send to the peer.
    pub audio_outbound: async_channel::Receiver<Bytes>,
    /// Where the test plays the peer's audio.
    pub audio_inbound: async_channel::Sender<EncodedAudioFrame>,
    pub video: Option<VideoPorts>,
    pub events: async_channel::Sender<CallEvent>,
    pub commands: mpsc::UnboundedReceiver<Command>,
    ended: watch::Sender<bool>,
}

impl Answered {
    /// The peer or the relay ended the call: the event, then the media task.
    pub async fn end_from_far_side(&self, event: CallEvent) {
        self.events.send(event).await.expect("core reads events");
        let _ = self.ended.send(true);
    }
}

struct FakeCall {
    audio_format: pb::CallAudioFormat,
    events: Mutex<Option<async_channel::Receiver<CallEvent>>>,
    commands: mpsc::UnboundedSender<Command>,
    ended: watch::Sender<bool>,
    fail_video: bool,
}

impl FakeCall {
    fn record(&self, command: Command) -> Result<(), WamuxError> {
        let _ = self.commands.send(command);
        if self.fail_video {
            return Err(WamuxError::FailedPrecondition("video refused".into()));
        }
        Ok(())
    }
}

#[async_trait]
impl LiveCall for FakeCall {
    fn audio_format(&self) -> pb::CallAudioFormat {
        self.audio_format
    }

    fn events(&self) -> Option<async_channel::Receiver<CallEvent>> {
        self.events.lock().expect("events lock").take()
    }

    async fn start_video(&self, ports: VideoPorts) -> Result<(), WamuxError> {
        self.record(Command::StartVideo(ports))
    }

    async fn accept_video(&self, token: UpgradeToken, ports: VideoPorts) -> Result<(), WamuxError> {
        self.record(Command::AcceptVideo(token, ports))
    }

    async fn stop_video(&self) -> Result<(), WamuxError> {
        self.record(Command::StopVideo)
    }

    fn request_keyframe(&self, immediate: bool) {
        let _ = self.commands.send(Command::Keyframe { immediate });
    }

    async fn wait_ended(&self) {
        let mut ended = self.ended.subscribe();
        let _ = ended.wait_for(|done| *done).await;
    }

    async fn terminate(&self) {
        let _ = self.commands.send(Command::Terminate);
        let _ = self.ended.send(true);
    }
}

pub struct FakeEngine {
    answered: mpsc::UnboundedSender<Answered>,
    pub refuse_answer: bool,
    pub refuse_video: bool,
}

impl FakeEngine {
    pub fn new(
        refuse_answer: bool,
        refuse_video: bool,
    ) -> (Arc<Self>, mpsc::UnboundedReceiver<Answered>) {
        let (answered, calls) = mpsc::unbounded_channel();
        let engine = Self {
            answered,
            refuse_answer,
            refuse_video,
        };
        (Arc::new(engine), calls)
    }
}

#[async_trait]
impl CallEngine for FakeEngine {
    async fn answer(
        &self,
        _client: Arc<Client>,
        offer: &IncomingCall,
        ports: AnswerPorts,
    ) -> Result<Arc<dyn LiveCall>, WamuxError> {
        if self.refuse_answer {
            return Err(WamuxError::FailedPrecondition("answer refused".into()));
        }
        let (events, events_rx) = async_channel::bounded(64);
        let (commands, commands_rx) = mpsc::unbounded_channel();
        let ended = watch::Sender::new(false);
        let _ = self.answered.send(Answered {
            offer: offer.clone(),
            audio_outbound: ports.audio_outbound,
            audio_inbound: ports.audio_inbound,
            video: ports.video,
            events,
            commands: commands_rx,
            ended: ended.clone(),
        });
        // The real engine's choice has its own unit tests; here the core only
        // has to relay what the call says.
        let audio_format = if offer.group.is_some() {
            pb::CallAudioFormat::OpusInMlow
        } else {
            pb::CallAudioFormat::StandardOpus
        };
        Ok(Arc::new(FakeCall {
            audio_format,
            events: Mutex::new(Some(events_rx)),
            commands,
            ended,
            fail_video: self.refuse_video,
        }))
    }
}
