//! CallService: call control (#200) and the media of answered calls (#304).

use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use futures::{Stream, StreamExt};
use tokio_stream::wrappers::ReceiverStream;
use tonic::{Request, Response, Status, Streaming};
use wamux_types::{AccountRef, Jid};

use super::call_media_stream::{HoldingStream, first_attach};
use super::{account_of, missing_field};
use crate::domain::call_engine::{CallEngine, LibraryCallEngine};
use crate::domain::calls;
use crate::error::WamuxError;
use crate::proto::v1 as pb;
use crate::proto::v1::call_service_server::CallService;
use crate::state::call_holder::{Attachment, Listening};
use crate::state::{AccountHandle, AccountRegistry, AnswerRequest};
use crate::transport::shutdown::Shutdown;

pub struct CallSvc {
    registry: Arc<AccountRegistry>,
    engine: Arc<dyn CallEngine>,
    shutdown: Shutdown,
}

impl CallSvc {
    pub fn new(registry: Arc<AccountRegistry>) -> Self {
        Self {
            registry,
            engine: Arc::new(LibraryCallEngine),
            shutdown: Shutdown::new(),
        }
    }

    pub fn with_engine(mut self, engine: Arc<dyn CallEngine>) -> Self {
        self.engine = engine;
        self
    }

    /// `CallMedia` streams end when this fires, so the server can drain.
    pub fn with_shutdown(mut self, shutdown: Shutdown) -> Self {
        self.shutdown = shutdown;
        self
    }

    /// The account a call RPC names. No live client is asked for: an answered
    /// call is either there or not.
    fn call_account(
        &self,
        account: Option<&pb::AccountRef>,
    ) -> Result<Arc<AccountHandle>, WamuxError> {
        self.registry.resolve(&AccountRef::from_proto(account)?)
    }

    /// Put a new stream on the call `attach` names; any older one is let go.
    fn hold_call(
        &self,
        attach: pb::CallAttach,
        requests: Streaming<pb::CallMediaRequest>,
    ) -> Result<MediaResponses, WamuxError> {
        let handle = self.call_account(attach.account.as_ref())?;
        let session = handle
            .calls
            .answered_call(required_call_id(&attach.call_id)?)?;
        let Attachment {
            id,
            outbox,
            responses,
            revoked,
        } = session.attach(Listening {
            audio: attach.receive_audio,
            video: attach.receive_video,
        })?;
        let holding = HoldingStream {
            session,
            holder: id,
            requests,
            outbox,
            revoked,
            shutdown: self.shutdown.clone(),
        };
        tokio::spawn(holding.run());
        let responses = ReceiverStream::new(responses).map(|item| item.map_err(Status::from));
        Ok(Box::pin(responses))
    }
}

type MediaResponses =
    Pin<Box<dyn Stream<Item = Result<pb::CallMediaResponse, Status>> + Send + 'static>>;

fn required_call_id(call_id: &str) -> Result<&str, WamuxError> {
    if call_id.is_empty() {
        return Err(missing_field("call_id"));
    }
    Ok(call_id)
}

/// `AcceptCall` as the domain takes it.
fn answer_request(req: pb::AcceptCallRequest) -> Result<AnswerRequest, WamuxError> {
    required_call_id(&req.call_id)?;
    let call_creator = Jid::from_required_wire(req.call_creator)?;
    let grace = req
        .reconnect_grace_seconds
        .ok_or_else(|| missing_field("reconnect_grace_seconds"))?;
    Ok(AnswerRequest {
        call_id: req.call_id,
        call_creator,
        video: req.video,
        grace: Duration::from_secs(u64::from(grace)),
    })
}

#[tonic::async_trait]
impl CallService for CallSvc {
    type CallMediaStream = MediaResponses;

    async fn reject_call(
        &self,
        request: Request<pb::RejectCallRequest>,
    ) -> Result<Response<pb::Empty>, Status> {
        let req = request.into_inner();
        let (handle, client) = account_of(&self.registry, req.account.as_ref()).await?;
        let peer = Jid::from_required_wire(req.peer)?;
        let call_creator = Jid::from_required_wire(req.call_creator)?;
        calls::reject_call(&client, &req.call_id, &peer, &call_creator).await?;
        handle.calls.forget_offer(&req.call_id);
        Ok(Response::new(pb::Empty {}))
    }

    async fn accept_call(
        &self,
        request: Request<pb::AcceptCallRequest>,
    ) -> Result<Response<pb::Empty>, Status> {
        let req = request.into_inner();
        let (handle, client) = account_of(&self.registry, req.account.as_ref()).await?;
        let answer = answer_request(req)?;
        handle
            .calls
            .answer(self.engine.as_ref(), client, answer)
            .await?;
        Ok(Response::new(pb::Empty {}))
    }

    async fn call_media(
        &self,
        request: Request<Streaming<pb::CallMediaRequest>>,
    ) -> Result<Response<Self::CallMediaStream>, Status> {
        let mut requests = request.into_inner();
        let attach = first_attach(&mut requests).await?;
        Ok(Response::new(self.hold_call(attach, requests)?))
    }

    async fn end_call(
        &self,
        request: Request<pb::EndCallRequest>,
    ) -> Result<Response<pb::Empty>, Status> {
        let req = request.into_inner();
        let handle = self.call_account(req.account.as_ref())?;
        let call_id = required_call_id(&req.call_id)?;
        handle.calls.end_call(call_id).await?;
        Ok(Response::new(pb::Empty {}))
    }
}
