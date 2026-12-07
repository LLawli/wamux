//! The fixture of the call suite and the `CallMedia` stream as a test sees it.

use std::str::FromStr;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use tokio::sync::mpsc;
use tokio_stream::wrappers::ReceiverStream;
use tonic::transport::Channel;
use tonic::{Code, Status, Streaming};
use wacore::types::call::{CallAction, IncomingCall};
use wacore::types::events::Event;
use wacore::types::group_call::GroupCallUpdate;
use wamux::config::Config;
use wamux::proto::v1 as pb;
use wamux::proto::v1::call_media_request::Part as Up;
use wamux::proto::v1::call_media_response::Part as Down;
use wamux::proto::v1::call_service_client::CallServiceClient;
use wamux::state::AccountRegistry;
use wamux::stress::MockWaServer;
use wamux::transport::shutdown::Shutdown;
use wamux::{server, transport};
use whatsapp_rust::Jid;
use whatsapp_rust::voip::{AudioCodec, AudioFormat, EncodedAudioFrame, VideoFrame};

use super::fake::{Answered, Command, FakeEngine};
use crate::common;
use common::mock_wire::account_ref;

pub const CALLER: &str = "169815004184633@lid";
pub const CALL_ID: &str = "CALL-304-A";
/// Long enough for anything the core does on its own.
const SOON: Duration = Duration::from_secs(5);
/// Long enough to say that nothing happened.
pub const QUIET: Duration = Duration::from_millis(500);

pub struct Fixture {
    /// Held for the account's connection.
    _mock: MockWaServer,
    pub logged: common::LoggedIn,
    pub calls: CallServiceClient<Channel>,
    pub account: pb::AccountRef,
    pub answered: mpsc::UnboundedReceiver<Answered>,
}

pub async fn fixture(test: &str) -> Fixture {
    fixture_refusing(test, false, false).await
}

pub async fn fixture_refusing(test: &str, answer: bool, video: bool) -> Fixture {
    let mock = MockWaServer::start().await.expect("start mock");
    let prefix = common::test_prefix("call_media", test);
    let logged = common::logged_in_client(&mock, &prefix).await;
    let (engine, answered) = FakeEngine::new(answer, video);
    let channel = serve_with_calls(logged.registry.clone(), engine).await;
    let account = account_ref(&logged.handle.uuid.to_string());
    Fixture {
        _mock: mock,
        logged,
        calls: CallServiceClient::new(channel),
        account,
        answered,
    }
}

/// `common::serve_registry` with the engine that answers calls.
async fn serve_with_calls(registry: Arc<AccountRegistry>, engine: Arc<FakeEngine>) -> Channel {
    // Leaked on purpose, like the common helper: the socket outlives the test.
    let dir = Box::leak(Box::new(tempfile::tempdir().expect("tempdir")));
    let socket = dir.path().join("wamux.sock");
    let socket_str = socket.to_str().expect("utf-8 socket path").to_string();
    let spool = dir.path().join("spool");
    std::fs::create_dir(&spool).expect("spool dir");
    let config = Config {
        socket_path: socket_str.clone(),
        enable_reflection: false,
        media_spool_dir: spool.to_str().expect("utf-8 spool path").to_string(),
        ..Config::default()
    };
    let stream = transport::uds_listener::bind(&socket_str, 0o660, None).expect("bind");
    let router = server::build_router_with_calls(registry, &config, Shutdown::new(), engine);
    tokio::spawn(async move {
        let _ = router.serve_with_incoming(stream).await;
    });
    common::uds_channel(&socket).await
}

pub fn lib_jid(value: &str) -> Jid {
    Jid::from_str(value).expect("test jid parses")
}

pub fn jid(value: &str) -> Option<pb::Jid> {
    Some(pb::Jid {
        value: value.to_string(),
    })
}

pub fn incoming(action: CallAction) -> IncomingCall {
    IncomingCall::builder()
        .from(lib_jid(CALLER))
        .stanza_id("STANZA-304".to_string())
        .timestamp(wacore::time::from_secs(1_796_000_000).expect("test instant"))
        .offline(false)
        .action(action)
        .build()
}

pub fn offer(call_id: &str, is_video: bool) -> IncomingCall {
    incoming(CallAction::Offer {
        call_id: call_id.to_string(),
        call_creator: lib_jid(CALLER),
        caller_pn: None,
        caller_country_code: None,
        device_class: None,
        joinable: false,
        is_video,
        audio: Vec::new(),
        group_jid: None,
    })
}

/// An invitation into a group call, as the library hands one out: the roster
/// and no relay.
pub fn group_offer(call_id: &str) -> IncomingCall {
    let roster = GroupCallUpdate::builder()
        .call_id(call_id.to_string())
        .call_creator(lib_jid(CALLER))
        .transaction_id(8)
        .media("audio".to_string())
        .connected_limit(32)
        .joinable(true)
        .av_upgradable(true)
        .rekey_requested(false)
        .participants(Vec::new())
        .build();
    let mut call = offer(call_id, false);
    call.group = Some(Box::new(roster));
    call
}

pub fn accept_request(account: &pb::AccountRef, video: bool, grace: u32) -> pb::AcceptCallRequest {
    pb::AcceptCallRequest {
        account: Some(account.clone()),
        call_id: CALL_ID.to_string(),
        call_creator: jid(CALLER),
        video,
        reconnect_grace_seconds: Some(grace),
    }
}

impl Fixture {
    /// Publish a library event the way the account's own client does.
    pub fn publish(&self, event: Event) {
        self.logged.handle.publisher.publish_lib(Arc::new(event));
    }

    pub fn ring(&self, call: IncomingCall) {
        self.publish(Event::IncomingCall(Box::new(call)));
    }

    pub async fn accept(&mut self, video: bool, grace: u32) -> Result<(), Status> {
        let request = accept_request(&self.account, video, grace);
        self.calls.accept_call(request).await.map(|_| ())
    }

    /// Ring, accept, and take what the engine got.
    pub async fn answered_call(&mut self, video: bool, grace: u32) -> Answered {
        self.ring(offer(CALL_ID, video));
        self.accept(video, grace).await.expect("accept");
        self.next_answered().await
    }

    pub async fn next_answered(&mut self) -> Answered {
        tokio::time::timeout(SOON, self.answered.recv())
            .await
            .expect("the engine is asked to answer")
            .expect("engine alive")
    }

    pub async fn end_call(&mut self) -> Result<(), Status> {
        let request = pb::EndCallRequest {
            account: Some(self.account.clone()),
            call_id: CALL_ID.to_string(),
        };
        self.calls.end_call(request).await.map(|_| ())
    }

    /// Open `CallMedia` with `first` as its first message.
    pub async fn open(&mut self, first: Up) -> Result<Media, Status> {
        let (tx, rx) = mpsc::channel(64);
        tx.send(pb::CallMediaRequest { part: Some(first) })
            .await
            .expect("first message");
        let rx = self.calls.call_media(ReceiverStream::new(rx)).await?;
        Ok(Media {
            tx,
            rx: rx.into_inner(),
        })
    }

    pub fn attach_part(&self, receive_audio: bool, receive_video: bool) -> Up {
        Up::Attach(pb::CallAttach {
            account: Some(self.account.clone()),
            call_id: CALL_ID.to_string(),
            receive_audio,
            receive_video,
        })
    }

    /// Attach and consume the `attached` acknowledgement.
    pub async fn attach(&mut self, receive_audio: bool, receive_video: bool) -> Media {
        let (media, format) = self.attach_told(receive_audio, receive_video).await;
        assert_eq!(format, pb::CallAudioFormat::StandardOpus);
        media
    }

    /// Attach, and take the audio format the acknowledgement names.
    pub async fn attach_told(
        &mut self,
        receive_audio: bool,
        receive_video: bool,
    ) -> (Media, pb::CallAudioFormat) {
        let part = self.attach_part(receive_audio, receive_video);
        let mut media = self.open(part).await.expect("attach");
        let Down::Attached(attached) = media.next().await else {
            panic!("the first response is `attached`");
        };
        (media, attached.audio_format())
    }

    /// The code `CallMedia` fails with, wherever tonic surfaces it.
    pub async fn open_error(&mut self, first: Up) -> Code {
        match self.open(first).await {
            Err(status) => status.code(),
            Ok(mut media) => media.end().await.expect_err("an error status").code(),
        }
    }
}

pub struct Media {
    tx: mpsc::Sender<pb::CallMediaRequest>,
    rx: Streaming<pb::CallMediaResponse>,
}

impl Media {
    pub async fn send(&self, part: Up) {
        self.tx
            .send(pb::CallMediaRequest { part: Some(part) })
            .await
            .expect("stream open");
    }

    pub async fn next(&mut self) -> Down {
        tokio::time::timeout(SOON, self.rx.message())
            .await
            .expect("a response in time")
            .expect("stream healthy")
            .expect("stream still open")
            .part
            .expect("a part")
    }

    /// Drain until the stream finishes: `Ok` for a clean end.
    pub async fn end(&mut self) -> Result<Vec<Down>, Status> {
        let mut seen = Vec::new();
        loop {
            let message = tokio::time::timeout(SOON, self.rx.message())
                .await
                .expect("the stream ends in time")?;
            match message {
                Some(response) => seen.extend(response.part),
                None => return Ok(seen),
            }
        }
    }
}

pub async fn next_command(call: &mut Answered) -> Command {
    tokio::time::timeout(SOON, call.commands.recv())
        .await
        .expect("a command in time")
        .expect("call alive")
}

pub async fn expect_terminate(call: &mut Answered) {
    assert!(
        matches!(next_command(call).await, Command::Terminate),
        "the core must hang up"
    );
}

pub async fn expect_still_up(call: &mut Answered, within: Duration) {
    let got = tokio::time::timeout(within, call.commands.recv()).await;
    assert!(got.is_err(), "the core must leave the call alone");
}

pub async fn recv<T>(channel: &async_channel::Receiver<T>, what: &str) -> T {
    tokio::time::timeout(SOON, channel.recv())
        .await
        .unwrap_or_else(|_| panic!("{what} in time"))
        .unwrap_or_else(|_| panic!("{what}: channel closed"))
}

pub fn peer_audio(data: &'static [u8], sequence: u16) -> EncodedAudioFrame {
    EncodedAudioFrame::builder()
        .format(AudioFormat::OPUS_16KHZ_60MS)
        .codec(AudioCodec::Opus)
        .data(Bytes::from_static(data))
        .payload_type(120)
        .sequence_number(sequence)
        .timestamp(960)
        .marker(true)
        .sender(lib_jid(CALLER))
        .pid(2)
        .build()
}

pub fn peer_picture(data: &[u8]) -> VideoFrame {
    VideoFrame::builder()
        .data(data.to_vec())
        .keyframe(true)
        .orientation(1)
        .timestamp(3000)
        .generation(1)
        .build()
}
