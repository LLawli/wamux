//! Assemble the tonic server: register all services + (optional) reflection.

use std::sync::Arc;

use tonic::transport::Server;
use tonic::transport::server::Router;
use tower::layer::util::{Identity, Stack};

use crate::config::Config;
use crate::domain::call_engine::{CallEngine, LibraryCallEngine};
use crate::observe::{KnownMethods, RequestObserveLayer};
use crate::proto::v1::account_service_server::AccountServiceServer;
use crate::proto::v1::admin_service_server::AdminServiceServer;
use crate::proto::v1::call_service_server::CallServiceServer;
use crate::proto::v1::contact_service_server::ContactServiceServer;
use crate::proto::v1::event_service_server::EventServiceServer;
use crate::proto::v1::group_service_server::GroupServiceServer;
use crate::proto::v1::media_service_server::MediaServiceServer;
use crate::proto::v1::messaging_service_server::MessagingServiceServer;
use crate::proto::v1::newsletter_service_server::NewsletterServiceServer;
use crate::services::account_service::AccountSvc;
use crate::services::admin_service::AdminSvc;
use crate::services::call_service::CallSvc;
use crate::services::contact_service::ContactSvc;
use crate::services::event_service::EventSvc;
use crate::services::group_service::GroupSvc;
use crate::services::media_service::MediaSvc;
use crate::services::messaging_service::MessagingSvc;
use crate::services::newsletter_service::NewsletterSvc;
use crate::spool::MediaSpool;
use crate::state::AccountRegistry;
use crate::transport::peer_allowlist::{PeerAllowlist, PeerAllowlistLayer};
use crate::transport::shutdown::Shutdown;

/// The router carries the cross-cutting layers (per-request observability,
/// then the peer allowlist, #77); the type names them so callers can store the
/// router.
pub type ObservedRouter = Router<Stack<PeerAllowlistLayer, Stack<RequestObserveLayer, Identity>>>;

/// `shutdown` ends every event subscription and pairing stream when it fires,
/// which is what lets the server drain at all (#35, #247).
pub fn build_router(
    registry: Arc<AccountRegistry>,
    config: &Config,
    shutdown: Shutdown,
) -> ObservedRouter {
    build_router_with_calls(registry, config, shutdown, Arc::new(LibraryCallEngine))
}

/// `build_router` with the engine that answers calls (#304): the socket suites
/// pass a fake one.
pub fn build_router_with_calls(
    registry: Arc<AccountRegistry>,
    config: &Config,
    shutdown: Shutdown,
    call_engine: Arc<dyn CallEngine>,
) -> ObservedRouter {
    // Render handle for AdminService.GetMetrics; also installs the global
    // recorder the observability layer below feeds.
    let prometheus = crate::observe::prometheus_handle();
    // No I/O here: the directory was prepared at startup (#79).
    let spool = MediaSpool::new(&config.media_spool_dir, config.media_spool_max_bytes);
    let mut router = Server::builder()
        .layer(RequestObserveLayer::new(KnownMethods::wamux()))
        .layer(PeerAllowlistLayer::new(PeerAllowlist::new(
            config.allowed_uids.clone(),
            config.allowed_gids.clone(),
        )))
        .add_service(AccountServiceServer::new(
            AccountSvc::new(registry.clone()).with_shutdown(shutdown.clone()),
        ))
        .add_service(EventServiceServer::new(
            EventSvc::new(registry.clone()).with_shutdown(shutdown.clone()),
        ))
        .add_service(MessagingServiceServer::new(MessagingSvc::new(
            registry.clone(),
            config.media_max_bytes,
            spool.clone(),
        )))
        .add_service(MediaServiceServer::new(MediaSvc::new(
            registry.clone(),
            spool,
            config.media_max_bytes,
        )))
        .add_service(GroupServiceServer::new(GroupSvc::new(registry.clone())))
        .add_service(NewsletterServiceServer::new(NewsletterSvc::new(
            registry.clone(),
        )))
        .add_service(ContactServiceServer::new(ContactSvc::new(registry.clone())))
        .add_service(CallServiceServer::new(
            CallSvc::new(registry.clone())
                .with_engine(call_engine)
                .with_shutdown(shutdown),
        ))
        .add_service(AdminServiceServer::new(AdminSvc::new(
            registry.clone(),
            prometheus,
        )));

    if config.enable_reflection {
        // Startup invariant: the descriptor is generated from our own protos.
        let reflection = tonic_reflection::server::Builder::configure()
            .register_encoded_file_descriptor_set(crate::proto::FILE_DESCRIPTOR_SET)
            .build_v1()
            .expect("valid embedded file descriptor set");
        router = router.add_service(reflection);
    }

    router
}

/// How a shutdown ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Drained {
    /// Every connection closed on its own after `shutdown` fired.
    Clean,
    /// The grace elapsed first; the remaining connections were dropped.
    GraceElapsed,
}

/// Serve on `incoming` until `shutdown` fires, then drain for at most `grace`
/// (#35). The one serving path: `main` and the shutdown test both call it.
pub async fn serve_until_shutdown(
    router: ObservedRouter,
    incoming: tokio_stream::wrappers::UnixListenerStream,
    shutdown: Shutdown,
    grace: std::time::Duration,
) -> Result<Drained, tonic::transport::Error> {
    let signal = {
        let shutdown = shutdown.clone();
        async move { shutdown.triggered().await }
    };
    let serve = router.serve_with_incoming_shutdown(incoming, signal);
    match crate::transport::shutdown::drain_or_deadline(serve, &shutdown, grace).await {
        Some(served) => served.map(|()| Drained::Clean),
        None => Ok(Drained::GraceElapsed),
    }
}
