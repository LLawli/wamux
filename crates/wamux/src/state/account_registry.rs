//! The single shared `Arc<AccountRegistry>` injected into every service: owns
//! the storage engine (whichever backend the DSN selected) and all per-account
//! handles. Nothing here is engine-aware: account persistence and the
//! per-account `Backend` both come from `StorageEngine`.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use dashmap::DashMap;
use tokio::sync::broadcast;
use uuid::Uuid;
use wamux_types::AccountRef;
use whatsapp_rust::DeregistrationOutcome;

use super::shutdown_report::log_shutdown_report;
use whatsapp_rust::pair_code::PairCodeOptions;

use crate::config::DEFAULT_REPLAY_MAX_EVENT_BYTES;
use crate::domain::bot_factory::build_bot;
use crate::error::{WamuxError, client_err};
use crate::proto::v1 as pb;
use crate::state::account_handle::{ClientOptions, RunningBot};
use crate::state::{AccountHandle, EventRing};
use crate::storage::{AccountRow, CreateAccountError, StorageEngine};

/// Deployment-tunable runtime knobs, injected once from `Config`. Bins/tests use
/// `Default` and override only what they care about.
#[derive(Debug, Clone)]
pub struct RegistryTuning {
    pub ring_capacity: usize,
    pub broadcast_capacity: usize,
    pub replay_max_event_bytes: u64,
    pub max_connected_accounts: usize,
    pub graceful_stop_timeout: Duration,
    /// Override the upstream WebSocket URL (e.g. `ws://127.0.0.1:PORT` for the
    /// stress mock). `None` = the real WhatsApp endpoint. Transport injection,
    /// not policy.
    pub ws_url_override: Option<String>,
}

impl Default for RegistryTuning {
    fn default() -> Self {
        Self {
            ring_capacity: 256,
            broadcast_capacity: 1024,
            replay_max_event_bytes: DEFAULT_REPLAY_MAX_EVENT_BYTES,
            max_connected_accounts: 0,
            graceful_stop_timeout: Duration::from_millis(3000),
            ws_url_override: None,
        }
    }
}

impl RegistryTuning {
    /// Convenience for bins/tests that only care about the ring size.
    pub fn with_ring(ring_capacity: usize) -> Self {
        Self {
            ring_capacity,
            ..Self::default()
        }
    }
}

/// Decide whether one more connection fits the budget. `cap == 0` is unlimited.
fn within_connection_budget(current: usize, cap: usize) -> bool {
    cap == 0 || current < cap
}

/// A failed create as the boundary sees it: a taken ref is `ALREADY_EXISTS`,
/// which the edge reads as "adopt it" (#269); anything else stays internal.
fn account_create_failure(err: CreateAccountError) -> WamuxError {
    match err {
        CreateAccountError::ExternalRefTaken(taken) => WamuxError::AlreadyExists(format!(
            "account with external_ref '{taken}' already exists"
        )),
        CreateAccountError::Store(source) => WamuxError::Store(source),
    }
}

/// One slot of the connection budget, held by a supervisor task. The drop
/// returns it, so it comes back on a normal exit and on an abort alike.
struct ConnectionSlot(Arc<AtomicUsize>);

impl Drop for ConnectionSlot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

pub struct AccountRegistry {
    storage: Arc<dyn StorageEngine>,
    tuning: RegistryTuning,
    /// Count of accounts with a live supervisor (incremented on a successful
    /// connect, decremented once when the run loop exits). Single-owner so it
    /// can't double-count across stop vs. terminal exit.
    connected: Arc<AtomicUsize>,
    handles: DashMap<Uuid, Arc<AccountHandle>>,
    by_external: DashMap<String, Uuid>,
    /// Fan-out of newly inserted handles so all-accounts event subscriptions can
    /// attach a forwarder dynamically. Capacity 64 is plenty: account creation
    /// is a rare, edge-driven action, never a hot path.
    created_tx: broadcast::Sender<Arc<AccountHandle>>,
}

impl AccountRegistry {
    pub fn new(storage: Arc<dyn StorageEngine>, tuning: RegistryTuning) -> Self {
        let (created_tx, _) = broadcast::channel(64);
        Self {
            storage,
            tuning,
            connected: Arc::new(AtomicUsize::new(0)),
            handles: DashMap::new(),
            by_external: DashMap::new(),
            created_tx,
        }
    }

    /// The storage engine backing this registry (account CRUD + `Backend`
    /// factory). Services use it instead of reaching for a driver-specific pool.
    pub fn storage(&self) -> &Arc<dyn StorageEngine> {
        &self.storage
    }

    fn insert_handle(&self, row: &AccountRow) -> Arc<AccountHandle> {
        let handle = Arc::new(AccountHandle::new(
            row,
            self.tuning.ring_capacity,
            self.tuning.broadcast_capacity,
            self.tuning.graceful_stop_timeout,
            self.tuning.replay_max_event_bytes,
        ));
        if let Some(external) = &handle.external_ref {
            self.by_external.insert(external.clone(), handle.uuid);
        }
        self.handles.insert(handle.uuid, handle.clone());
        // Notify AFTER registering, so a receiver can immediately resolve the
        // handle. No receivers is the normal case (no all-accounts subscriber).
        let _ = self.created_tx.send(handle.clone());
        handle
    }

    /// Load all persisted accounts into handles. Does NOT connect: connect is
    /// entirely edge-driven (the edge calls `Connect` for the accounts it wants
    /// live, including after a daemon restart). No always-on policy in the core.
    pub async fn load_existing(self: &Arc<Self>) -> Result<(), WamuxError> {
        for row in self.storage.list_accounts().await? {
            self.insert_handle(&row);
        }
        Ok(())
    }

    pub async fn create_account(
        &self,
        external_ref: Option<&str>,
    ) -> Result<Arc<AccountHandle>, WamuxError> {
        let row = self
            .storage
            .create_account(external_ref)
            .await
            .map_err(account_create_failure)?;
        Ok(self.insert_handle(&row))
    }

    pub fn get(&self, uuid: &Uuid) -> Option<Arc<AccountHandle>> {
        self.handles.get(uuid).map(|h| h.clone())
    }

    pub fn list(&self) -> Vec<Arc<AccountHandle>> {
        self.handles.iter().map(|h| h.clone()).collect()
    }

    /// Watch handles inserted after this call. All-accounts event subscriptions
    /// combine this with `list()` to get dynamic membership.
    pub fn subscribe_created(&self) -> broadcast::Receiver<Arc<AccountHandle>> {
        self.created_tx.subscribe()
    }

    /// The handle `account` names. Shape errors ("missing account ref", "bad
    /// uuid") are the caller's: `AccountRef::from_proto` raises them at the
    /// boundary (#114), so this only answers `AccountNotFound`.
    pub fn resolve(&self, account: &AccountRef) -> Result<Arc<AccountHandle>, WamuxError> {
        match account {
            AccountRef::Id(id) => self
                .get(id.as_uuid())
                .ok_or_else(|| WamuxError::AccountNotFound(id.to_string())),
            AccountRef::External(external) => {
                let id = self
                    .by_external
                    .get(external.as_str())
                    .map(|v| *v)
                    .ok_or_else(|| WamuxError::AccountNotFound(external.to_string()))?;
                self.get(&id)
                    .ok_or_else(|| WamuxError::AccountNotFound(external.to_string()))
            }
        }
    }

    /// Build + run the bot for an account (idempotent if already running).
    ///
    /// `skip_history` is the relay-pure default (true). Pass `false` (via
    /// `ConnectAccountRequest.backfill_history`) to let the phone's history dump
    /// flow through as `HistorySyncEvent`s. Takes effect at build time, so a
    /// no-op when the account is already running.
    pub async fn connect(
        &self,
        handle: &Arc<AccountHandle>,
        pair_code: Option<PairCodeOptions>,
        skip_history: bool,
    ) -> Result<(), WamuxError> {
        if handle.is_running().await {
            return Ok(());
        }
        // fd/resource budget (soft): a small check-then-increment TOCTOU window is
        // acceptable for a self-protection cap. The edge owns connect policy.
        if !within_connection_budget(
            self.connected.load(Ordering::SeqCst),
            self.tuning.max_connected_accounts,
        ) {
            return Err(WamuxError::ResourceExhausted(format!(
                "connection budget reached ({})",
                self.tuning.max_connected_accounts
            )));
        }
        // Restore the exact prior state on failure, not a literal Disconnected:
        // connect overwrites LoggedOut/Banned, and those are terminal.
        let before = handle.current_state();
        let options = ClientOptions::of(pair_code.as_ref(), skip_history);
        let _ = handle.state_tx.send(pb::ConnectionState::Connecting);
        let bot = build_bot(
            self.storage.device_backend(handle.device_id),
            handle.publisher.clone(),
            pair_code,
            skip_history,
            self.tuning.ws_url_override.as_deref(),
        )
        .await
        .map_err(|err| {
            let _ = handle.state_tx.send(before);
            client_err(err)
        })?;
        handle.set_client(bot.client()).await;
        // `Bot::run()` blocks the calling task and is infallible; `spawn()`
        // is the background form and consumes the Bot, so there is no
        // Bot value for the supervisor to hold alive.
        let bot_handle = bot.spawn();

        self.connected.fetch_add(1, Ordering::SeqCst);
        // Supervisor: own the BotHandle for the connection's lifetime and await
        // the run loop's terminal exit (the library reconnects transient drops
        // itself, so this resolves only when it has given up). Then mark the
        // account down and release the budget slot — exactly once per connect.
        //
        // The handle must stay owned by THIS task: dropping a BotHandle aborts
        // the bot. `AccountHandle::stop` still stops gracefully because it calls
        // `client.shutdown()` first and only then awaits this task.
        let supervised = handle.clone();
        let connected = self.connected.clone();
        let supervisor = tokio::spawn(async move {
            // Released by drop, not by a statement after the await: an aborted
            // task (`stop` timing out, #252) never reaches the end of its body.
            let _slot = ConnectionSlot(connected);
            bot_handle.await;
            supervised.on_bot_exited().await;
        });
        handle
            .set_running(RunningBot {
                supervisor,
                options,
            })
            .await;
        Ok(())
    }

    /// Connect for a pairing call (#291). A stopped account connects with
    /// `options`. A running one is joined when it was built with the same
    /// options (a second stream on the pairing in progress, #250), and refused
    /// with FailedPrecondition naming DisconnectAccount when not: the library
    /// reads the options at build time only, so they could not apply.
    pub async fn connect_for_pairing(
        &self,
        handle: &Arc<AccountHandle>,
        options: ClientOptions,
    ) -> Result<(), WamuxError> {
        match handle.running_options().await {
            Some(running) if running == options => Ok(()),
            Some(_) => Err(WamuxError::FailedPrecondition(
                "the account is already pairing with other options: DisconnectAccount first"
                    .to_owned(),
            )),
            None => {
                self.connect(handle, options.pair_code_options(), options.skip_history)
                    .await
            }
        }
    }

    /// Whether the stored device holds a `pn`, the library's own rule for login
    /// (present) versus registration (absent): a `lid` alone does not lead to
    /// login. Read from the store because LOGGED_OUT lives only in memory, so
    /// after a daemon restart the same account reads DISCONNECTED. A store
    /// error fails the call; it must not read as "not paired" (#253).
    pub async fn has_stored_pn(&self, handle: &AccountHandle) -> Result<bool, WamuxError> {
        let backend = self.storage.device_backend(handle.device_id);
        let device = backend.load().await?;
        Ok(device.is_some_and(|device| device.pn.is_some()))
    }

    pub async fn disconnect(&self, handle: &Arc<AccountHandle>) {
        handle.stop().await;
    }

    /// Stop every account at shutdown (#35), concurrently, each through the
    /// same bounded graceful stop `disconnect` uses: the library flushes and
    /// closes its transport instead of dying mid-write with the process.
    pub async fn stop_all(&self) {
        futures::future::join_all(self.list().iter().map(|handle| handle.stop())).await;
    }

    /// Real device unlink: send the server-side RemoveCompanionDevice IQ, then
    /// stop the bot. Keeps the `accounts` row and the stored identity, which
    /// still holds a `pn`: the next connect tries to log in and the server
    /// answers 401, so the account cannot pair again (use `delete`, then create
    /// a new one with the same `external_ref`; the edge composes that, #255).
    /// The library only emits the IQ while connected, so we require a live
    /// connection and surface `NotConnected` otherwise — the edge decides
    /// whether to connect first.
    pub async fn logout(&self, handle: &Arc<AccountHandle>) -> Result<(), WamuxError> {
        let client = handle.client().await.ok_or(WamuxError::NotConnected)?;
        if !client.is_socket_connected() {
            return Err(WamuxError::NotConnected);
        }
        // Before the unlink, which closes the session the hang-up goes out on.
        handle.end_calls().await;
        // The report is observation, not an error: the deregistration IQ is
        // best-effort and the local session is torn down whatever it says, so
        // the RPC succeeds either way. A failed IQ means the server may still
        // list this device as linked, which the operator needs to see. The
        // `is_socket_connected` guard above is what still gives the edge a
        // `NotConnected` instead of a silent no-op.
        let report = client.logout().await;
        if let DeregistrationOutcome::Failed { source } = &report.deregistration {
            tracing::warn!(account = %handle.uuid, error = %source, "logout deregistration failed");
        }
        log_shutdown_report(handle.uuid, &report.shutdown);
        handle.stop().await;
        Ok(())
    }

    /// Stop the bot and delete the account (cascade removes all scoped rows).
    pub async fn delete(&self, handle: &Arc<AccountHandle>) -> Result<(), WamuxError> {
        handle.stop().await;
        self.storage.delete_account(handle.uuid).await?;
        if let Some(external) = &handle.external_ref {
            self.by_external.remove(external);
        }
        self.handles.remove(&handle.uuid);
        Ok(())
    }

    pub fn ring_capacity(&self) -> usize {
        self.tuning.ring_capacity
    }

    /// Accounts currently held connected (live supervisor). For metrics/tests.
    pub fn connected_count(&self) -> usize {
        self.connected.load(Ordering::SeqCst)
    }
}

/// Re-export for callers that build handles directly in tests.
pub use crate::state::account_handle::AccountHandle as Handle;
pub type Ring = EventRing;

#[cfg(test)]
mod tests {
    use super::within_connection_budget;

    #[test]
    fn budget_zero_is_unlimited() {
        assert!(within_connection_budget(0, 0));
        assert!(within_connection_budget(10_000, 0));
    }

    #[test]
    fn budget_rejects_at_or_above_cap() {
        assert!(within_connection_budget(0, 2));
        assert!(within_connection_budget(1, 2));
        assert!(!within_connection_budget(2, 2));
        assert!(!within_connection_budget(3, 2));
    }
}
