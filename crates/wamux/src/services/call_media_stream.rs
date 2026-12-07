//! The server side of one `CallMedia` stream (#304): the first message picks
//! the call, a task then carries out the stream's commands until the client
//! leaves, the call lets it go, or the daemon shuts down.

use std::sync::Arc;

use tokio::sync::{mpsc, oneshot};
use tonic::{Status, Streaming};

use crate::domain::call_engine::UpgradeToken;
use crate::error::WamuxError;
use crate::proto::v1 as pb;
use crate::proto::v1::call_media_request::Part as Up;
use crate::proto::v1::call_media_response::Part as Down;
use crate::state::call_holder::{CallMediaItem, Revocation, offer_to};
use crate::state::live_call::LiveCallSession;
use crate::transport::shutdown::Shutdown;

/// The `attach` that must open the stream.
pub(super) async fn first_attach(
    requests: &mut Streaming<pb::CallMediaRequest>,
) -> Result<pb::CallAttach, Status> {
    let first = requests.message().await?.and_then(|message| message.part);
    match first {
        Some(Up::Attach(attach)) => Ok(attach),
        _ => {
            let reason = "the first CallMedia message must be attach";
            Err(WamuxError::InvalidArgument(reason.into()).into())
        }
    }
}

/// One stream holding a call.
pub(super) struct HoldingStream {
    pub(super) session: Arc<LiveCallSession>,
    pub(super) holder: u64,
    pub(super) requests: Streaming<pb::CallMediaRequest>,
    pub(super) outbox: mpsc::Sender<CallMediaItem>,
    pub(super) revoked: oneshot::Receiver<Revocation>,
    pub(super) shutdown: Shutdown,
}

impl HoldingStream {
    /// Runs until the stream stops holding the call. Dropping `outbox` on
    /// return is what ends the response stream.
    pub(super) async fn run(mut self) {
        // A client may half-close its side and keep listening: that is not the
        // end of the stream.
        let mut sending = true;
        loop {
            tokio::select! {
                // A superseded stream's queued commands must not run.
                biased;
                revoked = &mut self.revoked => return self.let_go(revoked).await,
                () = self.shutdown.triggered() => break,
                () = self.outbox.closed() => break,
                message = self.requests.message(), if sending => match message {
                    Ok(Some(message)) => self.carry_out(message.part).await,
                    Ok(None) => sending = false,
                    Err(_) => break,
                },
            }
        }
        self.session.release(self.holder);
    }

    /// The call let this stream go: a takeover is an error to the older
    /// stream, the call's end a clean one.
    async fn let_go(&self, revoked: Result<Revocation, oneshot::error::RecvError>) {
        if revoked == Ok(Revocation::TakenOver) {
            let reason = "a newer CallMedia stream took the call over";
            // Fails only if this client already left.
            let _ = self
                .outbox
                .send(Err(WamuxError::Aborted(reason.into())))
                .await;
        }
    }

    async fn carry_out(&self, part: Option<Up>) {
        let Some(part) = part else {
            return;
        };
        let command = command_name(&part);
        if let Err(err) = self.run_command(part).await {
            // The text a `Status` would carry: safe for a client, with the
            // internal cause logged by the conversion.
            let reason = Status::from(err).message().to_string();
            let failed = pb::CallCommandFailed {
                command: command.to_string(),
                reason,
            };
            offer_to(&self.outbox, Down::CommandFailed(failed));
        }
    }

    async fn run_command(&self, part: Up) -> Result<(), WamuxError> {
        let call = &self.session;
        match part {
            Up::Attach(_) => Err(WamuxError::FailedPrecondition(
                "this stream is already attached".into(),
            )),
            Up::Audio(packet) => call.send_audio(packet),
            Up::Video(access_unit) => call.send_video(access_unit),
            Up::StartVideo(_) => call.start_video().await,
            Up::AcceptVideoUpgrade(token) => {
                let token = UpgradeToken {
                    generation: token.generation,
                    epoch: token.epoch,
                };
                call.accept_video(token).await
            }
            Up::StopVideo(_) => call.stop_video().await,
            Up::RequestKeyframe(request) => {
                call.request_keyframe(request.immediate);
                Ok(())
            }
        }
    }
}

/// The `CallMediaRequest` field a command came in.
fn command_name(part: &Up) -> &'static str {
    match part {
        Up::Attach(_) => "attach",
        Up::Audio(_) => "audio",
        Up::Video(_) => "video",
        Up::StartVideo(_) => "start_video",
        Up::AcceptVideoUpgrade(_) => "accept_video_upgrade",
        Up::StopVideo(_) => "stop_video",
        Up::RequestKeyframe(_) => "request_keyframe",
    }
}
