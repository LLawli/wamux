//! The call as `call_player_live` sees it: the offer, the answer, and the
//! stream that holds it.

use std::time::Duration;

use anyhow::Context;
use tokio::sync::mpsc;
use tokio::task::JoinSet;
use tokio::time::Instant;
use tokio_stream::wrappers::ReceiverStream;
use tonic::Streaming;
use tonic::transport::Channel;
use wamux::proto::v1 as pb;
use wamux::proto::v1::call_media_request::Part as Up;
use wamux::proto::v1::call_media_response::Part as Down;
use wamux::proto::v1::call_service_client::CallServiceClient;
use wamux_tools::live_env::{bare_jid, jid_text_of};
use wamux_tools::report::Report;

use crate::options::PlayerOptions;
use crate::play::{Medium, play_into};

const TALLY_EVERY: Duration = Duration::from_secs(5);
const SEND_QUEUE: usize = 16;
/// How long a group camera notice is given before our video starts: the
/// group's `av_upgrade` update lands just after it, and until then the library
/// refuses `start_video` ("group media mode does not allow a video upgrade").
const GROUP_VIDEO_SETTLE: Duration = Duration::from_secs(2);

pub struct Offer {
    pub call_id: String,
    pub call_creator: Option<pb::Jid>,
    pub is_video: bool,
}

/// The offer `envelope` carries, if it is one from `caller`. A caller shows as
/// a phone number or a LID depending on the signaling, so every identity the
/// offer names is compared.
fn offer_from(envelope: pb::EventEnvelope, caller: &str) -> Option<Offer> {
    let Some(pb::event_envelope::Event::Call(call)) = envelope.event else {
        return None;
    };
    let Some(pb::call_event::Action::Offer(offer)) = &call.action else {
        return None;
    };
    let named = [
        &call.from,
        &call.call_creator,
        &call.participant,
        &offer.caller_pn,
    ];
    let from_caller = named
        .iter()
        .any(|jid| bare_jid(jid_text_of(jid)) == bare_jid(caller));
    if call.offline || !from_caller {
        println!(
            "ignoring an offer from {} (offline={})",
            jid_text_of(&call.from),
            call.offline
        );
        return None;
    }
    println!(
        "offer: call {} video={} group={}",
        call.call_id,
        offer.is_video,
        jid_text_of(&offer.group_jid)
    );
    Some(Offer {
        call_id: call.call_id,
        call_creator: call.call_creator,
        is_video: offer.is_video,
    })
}

pub async fn wait_for_offer(
    events: &mut Streaming<pb::EventEnvelope>,
    caller: &str,
) -> anyhow::Result<Offer> {
    while let Some(envelope) = events.message().await? {
        if let Some(offer) = offer_from(envelope, caller) {
            return Ok(offer);
        }
    }
    anyhow::bail!("the event stream ended before a call from {caller}")
}

pub async fn accept_call(
    calls: &mut CallServiceClient<Channel>,
    account: &pb::AccountRef,
    offer: &Offer,
    video: bool,
    grace_secs: u32,
) -> anyhow::Result<()> {
    let request = pb::AcceptCallRequest {
        account: Some(account.clone()),
        call_id: offer.call_id.clone(),
        call_creator: offer.call_creator.clone(),
        video,
        reconnect_grace_seconds: Some(grace_secs),
    };
    calls.accept_call(request).await.context("AcceptCall")?;
    println!("answered (video={video}, grace={grace_secs}s)");
    Ok(())
}

#[derive(Default)]
pub struct Tally {
    audio: u64,
    video: u64,
    keyframes: u64,
    failed_commands: u64,
}

impl Tally {
    fn line(&self) -> String {
        format!(
            "received audio={} video={} (keyframes={}), failed commands={}",
            self.audio, self.video, self.keyframes, self.failed_commands
        )
    }

    pub fn judge(&self, report: &mut Report) {
        report.verify("Call.CallMedia received media", self.audio > 0, self.line());
    }
}

/// How one holding of the stream finished.
#[derive(PartialEq, Eq)]
enum Held {
    /// This client dropped it, to come back.
    Dropped,
    CallOver,
}

pub struct AnsweredCall {
    calls: CallServiceClient<Channel>,
    account: pb::AccountRef,
    call_id: String,
    /// Whether the call has our video.
    video: bool,
    pub tally: Tally,
}

/// One open `CallMedia` stream with its players.
struct OpenStream {
    send: mpsc::Sender<pb::CallMediaRequest>,
    responses: Streaming<pb::CallMediaResponse>,
    audio_format: pb::CallAudioFormat,
    audio_player: JoinSet<()>,
    /// Apart from the audio, so a refused video can be stopped alone.
    video_player: JoinSet<()>,
    /// When to start our video, after a camera came on in a group call.
    video_due: Option<Instant>,
}

impl OpenStream {
    fn play_video(&mut self, file: &str) -> anyhow::Result<()> {
        let send = self.send.clone();
        play_into(&mut self.video_player, Medium::Video, file, send)
    }
}

/// The first response of a stream, which names the call's packet shape.
async fn read_attached(
    responses: &mut Streaming<pb::CallMediaResponse>,
) -> anyhow::Result<pb::CallAudioFormat> {
    let first = responses.message().await.context("CallMedia stream")?;
    match first.and_then(|response| response.part) {
        Some(Down::Attached(attached)) => Ok(attached.audio_format()),
        other => anyhow::bail!("CallMedia opened with {other:?} instead of `attached`"),
    }
}

impl AnsweredCall {
    pub fn new(
        calls: CallServiceClient<Channel>,
        account: pb::AccountRef,
        call_id: String,
        video: bool,
    ) -> Self {
        Self {
            calls,
            account,
            call_id,
            video,
            tally: Tally::default(),
        }
    }

    pub async fn hold_until_it_ends(&mut self, options: &PlayerOptions) -> anyhow::Result<()> {
        let mut reattach_after = options.reattach_after;
        loop {
            let stream = self.open(options).await?;
            if self.relay(stream, options, reattach_after.take()).await? == Held::CallOver {
                println!("call over; {}", self.tally.line());
                return Ok(());
            }
            println!("dropped the stream; back in {:?}", options.reattach_pause);
            tokio::time::sleep(options.reattach_pause).await;
        }
    }

    async fn open(&mut self, options: &PlayerOptions) -> anyhow::Result<OpenStream> {
        let (send, requests) = mpsc::channel(SEND_QUEUE);
        let attach = pb::CallAttach {
            account: Some(self.account.clone()),
            call_id: self.call_id.clone(),
            receive_audio: true,
            receive_video: options.video,
        };
        send_part(&send, Up::Attach(attach)).await?;
        let mut responses = self
            .calls
            .call_media(ReceiverStream::new(requests))
            .await
            .context("CallMedia")?
            .into_inner();
        let audio_format = read_attached(&mut responses).await?;
        println!("attached; audio format {}", audio_format.as_str_name());
        let mut stream = OpenStream {
            send,
            responses,
            audio_format,
            audio_player: JoinSet::new(),
            video_player: JoinSet::new(),
            video_due: None,
        };
        self.start_players(&mut stream, &options.media).await?;
        Ok(stream)
    }

    async fn start_players(&self, stream: &mut OpenStream, file: &str) -> anyhow::Result<()> {
        let audio = Medium::Audio(stream.audio_format);
        play_into(&mut stream.audio_player, audio, file, stream.send.clone())?;
        if !self.video {
            return Ok(());
        }
        stream.play_video(file)?;
        let keyframe = pb::CallRequestKeyframe { immediate: false };
        send_part(&stream.send, Up::RequestKeyframe(keyframe)).await
    }

    /// Read the stream until the call ends it, or until `drop_after`.
    async fn relay(
        &mut self,
        mut stream: OpenStream,
        options: &PlayerOptions,
        drop_after: Option<Duration>,
    ) -> anyhow::Result<Held> {
        let leave = tokio::time::sleep(drop_after.unwrap_or_default());
        tokio::pin!(leave);
        let mut tallies = tokio::time::interval(TALLY_EVERY);
        loop {
            let video_due = stream.video_due;
            tokio::select! {
                () = tokio::time::sleep_until(video_due.unwrap_or_else(Instant::now)),
                    if video_due.is_some() => self.start_group_video(&mut stream, options).await?,
                () = &mut leave, if drop_after.is_some() => return Ok(Held::Dropped),
                _ = tallies.tick() => println!("{}", self.tally.line()),
                response = stream.responses.message() => {
                    let Some(response) = response.context("CallMedia stream")? else {
                        return Ok(Held::CallOver);
                    };
                    self.take_response(response.part, &mut stream, options).await?;
                }
            }
        }
    }

    async fn take_response(
        &mut self,
        part: Option<Down>,
        stream: &mut OpenStream,
        options: &PlayerOptions,
    ) -> anyhow::Result<()> {
        match part {
            Some(Down::Attached(_)) => println!("attached again, which no stream expects"),
            Some(Down::Audio(_)) => self.tally.audio += 1,
            Some(Down::Video(frame)) => {
                self.tally.video += 1;
                self.tally.keyframes += u64::from(frame.keyframe);
            }
            Some(Down::CommandFailed(failed)) => {
                let start_refused = failed.command == "start_video";
                if start_refused {
                    // The next camera notice gets another try.
                    stream.video_player = JoinSet::new();
                    self.video = false;
                }
                // Video refused while the relay is still connecting repeats.
                if start_refused || self.tally.failed_commands == 0 {
                    println!("command {} failed: {}", failed.command, failed.reason);
                }
                self.tally.failed_commands += 1;
            }
            Some(Down::Event(event)) => self.take_event(event, stream, options).await?,
            None => {}
        }
        Ok(())
    }

    /// Print the event, and add our video when the far side turns to video: a
    /// direct call asks with a token to accept, a group call only says that a
    /// camera is on.
    async fn take_event(
        &mut self,
        event: pb::CallMediaEvent,
        stream: &mut OpenStream,
        options: &PlayerOptions,
    ) -> anyhow::Result<()> {
        use pb::call_media_event::Event;
        // RTCP reports arrive every few seconds and would drown the rest.
        if !matches!(event.event, Some(Event::RtcpReceived(_))) {
            println!("event: {:?}", event.event);
        }
        let Some(Event::PeerVideoState(state)) = event.event else {
            return Ok(());
        };
        if !options.video || self.video {
            return Ok(());
        }
        if let Some(token) = state.upgrade_token {
            println!("accepting the caller's video request");
            send_part(&stream.send, Up::AcceptVideoUpgrade(token)).await?;
            self.video = true;
            return stream.play_video(&options.media);
        }
        let in_group = stream.audio_format == pb::CallAudioFormat::OpusInMlow;
        if in_group && state.state() == pb::CallVideoStateKind::Enabled {
            // Waited for in the select loop, which keeps reading meanwhile.
            stream
                .video_due
                .get_or_insert_with(|| Instant::now() + GROUP_VIDEO_SETTLE);
        }
        Ok(())
    }

    async fn start_group_video(
        &mut self,
        stream: &mut OpenStream,
        options: &PlayerOptions,
    ) -> anyhow::Result<()> {
        stream.video_due = None;
        println!("a camera is on in the group call; starting our video");
        send_part(&stream.send, Up::StartVideo(pb::CallStartVideo {})).await?;
        self.video = true;
        stream.play_video(&options.media)
    }
}

async fn send_part(send: &mpsc::Sender<pb::CallMediaRequest>, part: Up) -> anyhow::Result<()> {
    send.send(pb::CallMediaRequest { part: Some(part) })
        .await
        .context("the CallMedia request stream closed")
}
