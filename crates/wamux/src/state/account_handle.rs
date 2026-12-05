//! Per-account runtime handle: holds the live `Client`, the running bot, the
//! event broadcast channel, the replay ring, and the connection-state watch.

use std::sync::Arc;
use std::sync::atomic::AtomicI64;
use std::time::Duration;

use tokio::sync::{Mutex, RwLock, broadcast, watch};
use tokio::task::JoinHandle;
use uuid::Uuid;
use whatsapp_rust::Client;
use whatsapp_rust::pair_code::PairCodeOptions;

use super::account_calls::AccountCalls;
use super::event_bridge::EventCtx;
use super::event_publisher::EventPublisher;
use super::event_ring::EventRing;
use super::shutdown_report::log_shutdown_report;
use crate::proto::v1::{ConnectionState, EventEnvelope};
use crate::storage::AccountRow;

/// The supervisor task for a running bot: it owns the `BotHandle` (dropping
/// that aborts the bot; `Bot::spawn` consumed the `Bot`), awaits the run
/// loop's terminal exit (the library handles transient reconnects internally,
/// so this resolves only when the library has given up), then marks the account
/// down truthfully. `stop` aborts it when the grace period runs out.
pub struct RunningBot {
    pub supervisor: JoinHandle<()>,
    /// What the bot was built with. The library reads both at build time
    /// only, so a later pairing call with other options cannot reach a running
    /// bot and is refused rather than silently ignored (#291).
    pub options: ClientOptions,
}

/// The build-time options of an account's client: how it pairs, and whether
/// the phone's history dump is skipped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientOptions {
    pub pairing: PairingMode,
    pub skip_history: bool,
}

/// How an unpaired client links. A client started by ConnectAccount is `Qr`:
/// the library shows a QR whenever no pair code was configured.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PairingMode {
    Qr,
    Code {
        phone_number: String,
        custom_code: Option<String>,
    },
}

impl ClientOptions {
    /// The options of a client built with `pair_code` and `skip_history`.
    pub fn of(pair_code: Option<&PairCodeOptions>, skip_history: bool) -> Self {
        let pairing = pair_code.map_or(PairingMode::Qr, |options| PairingMode::Code {
            phone_number: options.phone_number.clone(),
            custom_code: options.custom_code.clone(),
        });
        Self {
            pairing,
            skip_history,
        }
    }

    /// The library's pair code options for this mode; `None` pairs by QR.
    pub fn pair_code_options(&self) -> Option<PairCodeOptions> {
        let PairingMode::Code {
            phone_number,
            custom_code,
        } = &self.pairing
        else {
            return None;
        };
        Some(PairCodeOptions {
            phone_number: phone_number.clone(),
            custom_code: custom_code.clone(),
            ..Default::default()
        })
    }
}

pub struct AccountHandle {
    pub uuid: Uuid,
    pub external_ref: Option<String>,
    pub device_id: i32,
    pub push_name: Option<String>,
    /// Live event fan-out to subscribers.
    pub events_tx: broadcast::Sender<EventEnvelope>,
    /// Short replay buffer for quick reconnects.
    pub ring: Arc<EventRing>,
    /// Current connection state (writer shared into the event bridge).
    pub state_tx: Arc<watch::Sender<ConnectionState>>,
    pub state_rx: watch::Receiver<ConnectionState>,
    /// Monotonic per-account event sequence.
    pub seq: Arc<AtomicI64>,
    /// The one writer of this account's events (#213): every publish, from
    /// the library or the send echo, goes through it.
    pub publisher: EventPublisher,
    /// Ringing offers and answered calls (#304).
    pub calls: Arc<AccountCalls>,
    /// Grace period for `stop` before falling back to a hard abort of the supervisor.
    graceful_stop_timeout: Duration,
    client: RwLock<Option<Arc<Client>>>,
    running: Mutex<Option<RunningBot>>,
}

impl AccountHandle {
    pub fn new(
        row: &AccountRow,
        ring_capacity: usize,
        broadcast_capacity: usize,
        graceful_stop_timeout: Duration,
        replay_max_event_bytes: u64,
    ) -> Self {
        let (events_tx, _) = broadcast::channel(broadcast_capacity);
        let (state_tx, state_rx) = watch::channel(ConnectionState::Disconnected);
        let ring = Arc::new(EventRing::new(ring_capacity));
        let state_tx = Arc::new(state_tx);
        let seq = Arc::new(AtomicI64::new(0));
        let publisher = EventPublisher::spawn(
            EventCtx {
                uuid: row.uuid.to_string(),
                events_tx: events_tx.clone(),
                ring: ring.clone(),
                seq: seq.clone(),
                replay_max_event_bytes,
            },
            state_tx.clone(),
        );
        Self {
            uuid: row.uuid,
            external_ref: row.external_ref.clone(),
            device_id: row.device_id,
            push_name: row.push_name.clone(),
            events_tx,
            ring,
            state_tx,
            state_rx,
            seq,
            calls: publisher.calls(),
            publisher,
            graceful_stop_timeout,
            client: RwLock::new(None),
            running: Mutex::new(None),
        }
    }

    pub async fn set_client(&self, client: Arc<Client>) {
        *self.client.write().await = Some(client);
    }

    pub async fn client(&self) -> Option<Arc<Client>> {
        self.client.read().await.clone()
    }

    pub async fn set_running(&self, running: RunningBot) {
        // Defensive only: `connect` guards on `is_running`, so a live replace
        // shouldn't happen. If it did, aborting the previous supervisor drops
        // its `BotHandle`, which aborts that bot, and its drop guard returns
        // the budget slot, so nothing is orphaned.
        if let Some(previous) = self.running.lock().await.replace(running) {
            previous.supervisor.abort();
        }
    }

    pub async fn is_running(&self) -> bool {
        self.running.lock().await.is_some()
    }

    /// The options the running bot was built with; `None` when none runs.
    pub async fn running_options(&self) -> Option<ClientOptions> {
        let running = self.running.lock().await;
        running.as_ref().map(|bot| bot.options.clone())
    }

    /// Called by the supervisor when the run loop has terminally exited (the
    /// library stopped reconnecting). Clears the running slot + client and makes
    /// the connection state truthful, preserving a terminal state already set by
    /// an event (LoggedOut/Banned). Idempotent.
    pub async fn on_bot_exited(&self) {
        self.running.lock().await.take();
        *self.client.write().await = None;
        if !self.is_terminal_state() {
            let _ = self.state_tx.send(ConnectionState::Disconnected);
        }
    }

    /// Graceful stop: ask the library to exit its run loop (`shutdown` flushes
    /// outbound + closes the transport, flipping `is_running` off), then wait for
    /// the supervisor to observe the exit. On timeout we abort the supervisor and
    /// wait for the abort: a bot stuck in its handshake never sees `shutdown`, and
    /// detaching it would leave it alive after `stop` returns, still holding a
    /// budget slot and, once `on_bot_exited` finally ran, clearing the slot of a
    /// newer connect (#252). Dropping the supervisor's `BotHandle` aborts the bot.
    pub async fn stop(&self) {
        // Calls first: once the client shuts down the peer cannot be told.
        self.end_calls().await;
        let client = self.client().await;
        let supervisor = self.running.lock().await.take().map(|r| r.supervisor);

        if let Some(client) = &client {
            let report = client.shutdown().await;
            log_shutdown_report(self.uuid, &report);
        }
        if let Some(supervisor) = supervisor {
            self.await_or_abort(supervisor).await;
        }

        *self.client.write().await = None;
        if !self.is_terminal_state() {
            let _ = self.state_tx.send(ConnectionState::Disconnected);
        }
    }

    /// Hang up every call of the account, within the graceful stop bound.
    pub async fn end_calls(&self) {
        self.calls.end_all(self.graceful_stop_timeout).await;
    }

    /// Waits `graceful_stop_timeout` for the supervisor, then aborts it and
    /// waits for the abort, so the bot is gone when this returns.
    async fn await_or_abort(&self, mut supervisor: JoinHandle<()>) {
        if tokio::time::timeout(self.graceful_stop_timeout, &mut supervisor)
            .await
            .is_ok()
        {
            return;
        }
        supervisor.abort();
        let _ = supervisor.await;
        tracing::warn!(
            uuid = %self.uuid,
            "graceful stop timed out; supervisor aborted"
        );
    }

    /// LOGGED_OUT and BANNED come from an event that already recorded the
    /// truth; a stop after a logout must not overwrite it with DISCONNECTED.
    fn is_terminal_state(&self) -> bool {
        super::event_bridge::is_terminal(self.current_state())
    }

    pub fn current_state(&self) -> ConnectionState {
        *self.state_rx.borrow()
    }

    pub fn subscribe(&self) -> broadcast::Receiver<EventEnvelope> {
        self.events_tx.subscribe()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fresh_account_handle() -> AccountHandle {
        let row = AccountRow {
            uuid: Uuid::new_v4(),
            external_ref: None,
            device_id: 1,
            push_name: None,
            created_at: 0,
        };
        AccountHandle::new(&row, 8, 16, Duration::from_millis(10), 0)
    }

    #[tokio::test]
    async fn on_bot_exited_makes_state_disconnected() {
        let h = fresh_account_handle();
        let _ = h.state_tx.send(ConnectionState::Connected);
        h.on_bot_exited().await;
        assert_eq!(h.current_state(), ConnectionState::Disconnected);
        assert!(!h.is_running().await);
    }

    #[tokio::test]
    async fn on_bot_exited_preserves_terminal_state() {
        let h = fresh_account_handle();
        let _ = h.state_tx.send(ConnectionState::LoggedOut);
        h.on_bot_exited().await;
        // A terminal state set by an event must survive the run-loop teardown.
        assert_eq!(h.current_state(), ConnectionState::LoggedOut);
    }
}
