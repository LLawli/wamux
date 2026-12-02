//! #291: a pairing call on an account whose client already runs. The library
//! reads the pairing mode and the history switch when it builds the client, so
//! a call with other options cannot reach a running one. It is refused with
//! FAILED_PRECONDITION naming DisconnectAccount instead of answering ok and
//! dropping what it asked for. A call with the same options joins the pairing
//! in progress (#250), and ConnectAccount stays idempotent.
//!
//! The upstream accepts and never answers, so a client stays in its handshake
//! (running, unpaired) until the test stops it. Honors `WAMUX_TEST_ENGINE`.

use crate::common;
use std::net::TcpListener;
use std::sync::Arc;
use std::time::Duration;

use tokio_stream::StreamExt;
use tonic::transport::Channel;
use tonic::{Code, Status};
use wacore::types::events::{Event, PairingQrCode};
use wamux::proto::v1 as pb;
use wamux::proto::v1::account_service_client::AccountServiceClient;
use wamux::state::{AccountHandle, AccountRegistry, ClientOptions, PairingMode, RegistryTuning};

use common::mock_wire::account_ref;

/// Long enough for a loaded CI runner, short enough to fail fast.
const WAIT: Duration = Duration::from_secs(10);
const QR: &str = "2@pairing-running-client-qr";
const NUMBER: &str = "5511999999999";
const OTHER_NUMBER: &str = "5511988888888";

type Pairing = tonic::Streaming<pb::PairingUpdate>;

struct Fixture {
    _upstream: TcpListener,
    registry: Arc<AccountRegistry>,
    accounts: AccountServiceClient<Channel>,
    prefix: String,
}

async fn fixture(test: &str) -> Fixture {
    let upstream = TcpListener::bind("127.0.0.1:0").expect("bind the silent upstream");
    let port = upstream.local_addr().expect("upstream address").port();
    let engine = common::test_engine().await;
    let prefix = common::test_prefix("pairing_running_client", test);
    common::sweep_orphans(&engine, &prefix).await;
    let tuning = RegistryTuning {
        ws_url_override: Some(format!("ws://127.0.0.1:{port}")),
        ..RegistryTuning::default()
    };
    let registry = Arc::new(AccountRegistry::new(engine, tuning));
    let accounts = AccountServiceClient::new(common::serve_registry(registry.clone()).await);
    Fixture {
        _upstream: upstream,
        registry,
        accounts,
        prefix,
    }
}

fn account_of(handle: &AccountHandle) -> Option<pb::AccountRef> {
    Some(account_ref(&handle.uuid.to_string()))
}

impl Fixture {
    async fn new_account(&self) -> Arc<AccountHandle> {
        let name = format!("{}{}", self.prefix, uuid::Uuid::new_v4());
        let created = self.registry.create_account(Some(&name)).await;
        created.expect("create account")
    }

    /// A hang past `WAIT` is a failure of its own.
    async fn pair_with_qr(
        &mut self,
        handle: &AccountHandle,
        backfill: bool,
    ) -> Result<Pairing, Status> {
        let request = pb::PairWithQrRequest {
            account: account_of(handle),
            backfill_history: backfill,
        };
        let call = tokio::time::timeout(WAIT, self.accounts.pair_with_qr(request));
        let answer = call.await.expect("PairWithQr did not answer");
        answer.map(tonic::Response::into_inner)
    }

    async fn pair_with_code(
        &mut self,
        handle: &AccountHandle,
        number: &str,
    ) -> Result<Pairing, Status> {
        let request = pb::PairWithCodeRequest {
            account: account_of(handle),
            phone_number: number.to_string(),
            custom_code: None,
            backfill_history: false,
        };
        let call = tokio::time::timeout(WAIT, self.accounts.pair_with_code(request));
        let answer = call.await.expect("PairWithCode did not answer");
        answer.map(tonic::Response::into_inner)
    }

    async fn connect_account(&mut self, handle: &AccountHandle, backfill: bool) {
        let request = pb::ConnectAccountRequest {
            account: account_of(handle),
            backfill_history: backfill,
        };
        let call = tokio::time::timeout(WAIT, self.accounts.connect_account(request));
        let answer = call.await.expect("ConnectAccount did not answer");
        answer.expect("ConnectAccount on a running client stays idempotent");
    }

    async fn disconnect(&mut self, handle: &AccountHandle) {
        let reference = account_ref(&handle.uuid.to_string());
        let stopped = self.accounts.disconnect_account(reference).await;
        stopped.expect("DisconnectAccount");
    }

    async fn delete(&self, handle: &Arc<AccountHandle>) {
        let deleted = self.registry.delete(handle).await;
        deleted.expect("delete the account");
    }
}

fn qr_options(skip_history: bool) -> ClientOptions {
    ClientOptions {
        pairing: PairingMode::Qr,
        skip_history,
    }
}

fn code_options(number: &str) -> ClientOptions {
    ClientOptions {
        pairing: PairingMode::Code {
            phone_number: number.to_string(),
            custom_code: None,
        },
        skip_history: true,
    }
}

/// The refusal #291 asks for: the right code, a message naming the way out,
/// and the running client left as it was.
async fn assert_refused(
    answer: Result<Pairing, Status>,
    handle: &AccountHandle,
    kept: ClientOptions,
) {
    let status = match answer {
        Err(status) => status,
        Ok(_) => panic!("the call answered ok and its options were dropped"),
    };
    assert_eq!(status.code(), Code::FailedPrecondition, "{status:?}");
    assert!(
        status.message().contains("DisconnectAccount"),
        "the message does not say what to do: {:?}",
        status.message()
    );
    assert_eq!(
        handle.running_options().await,
        Some(kept),
        "the refusal touched the client"
    );
}

/// A second stream gets what the running client publishes.
async fn assert_joined(stream: &mut Pairing, handle: &AccountHandle) {
    handle.publisher.publish_lib(Arc::new(Event::PairingQrCode(
        PairingQrCode::builder()
            .code(QR.to_string())
            .timeout(Duration::from_secs(60))
            .build(),
    )));
    let update = tokio::time::timeout(WAIT, stream.next()).await;
    let update = update.expect("no QR within the wait");
    let update = update.expect("the stream ended before the QR");
    assert_eq!(
        update.expect("pairing stream").event,
        Some(pb::pairing_update::Event::QrCode(QR.to_string()))
    );
}

#[tokio::test]
async fn pair_with_code_after_pair_with_qr_is_refused() {
    let mut f = fixture("code_after_qr").await;
    let account = f.new_account().await;
    let _qr = f.pair_with_qr(&account, false).await.expect("QR stream");
    let answer = f.pair_with_code(&account, NUMBER).await;
    assert_refused(answer, &account, qr_options(true)).await;
    f.delete(&account).await;
}

#[tokio::test]
async fn pair_with_qr_after_pair_with_code_is_refused() {
    let mut f = fixture("qr_after_code").await;
    let account = f.new_account().await;
    let _code = f
        .pair_with_code(&account, NUMBER)
        .await
        .expect("code stream");
    let answer = f.pair_with_qr(&account, false).await;
    assert_refused(answer, &account, code_options(NUMBER)).await;
    f.delete(&account).await;
}

#[tokio::test]
async fn pair_with_code_with_another_number_is_refused() {
    let mut f = fixture("another_number").await;
    let account = f.new_account().await;
    let _code = f
        .pair_with_code(&account, NUMBER)
        .await
        .expect("code stream");
    let answer = f.pair_with_code(&account, OTHER_NUMBER).await;
    assert_refused(answer, &account, code_options(NUMBER)).await;
    f.delete(&account).await;
}

#[tokio::test]
async fn pair_with_qr_with_another_backfill_is_refused() {
    let mut f = fixture("another_backfill").await;
    let account = f.new_account().await;
    let _qr = f.pair_with_qr(&account, false).await.expect("QR stream");
    let answer = f.pair_with_qr(&account, true).await;
    assert_refused(answer, &account, qr_options(true)).await;
    f.delete(&account).await;
}

#[tokio::test]
async fn pair_with_code_with_the_same_number_joins_the_pairing() {
    let mut f = fixture("same_number").await;
    let account = f.new_account().await;
    let _first = f
        .pair_with_code(&account, NUMBER)
        .await
        .expect("first stream");
    let mut second = f
        .pair_with_code(&account, NUMBER)
        .await
        .expect("second stream");
    assert_joined(&mut second, &account).await;
    assert_eq!(account.running_options().await, Some(code_options(NUMBER)));
    f.delete(&account).await;
}

#[tokio::test]
async fn pair_with_qr_after_connect_account_joins_the_client() {
    let mut f = fixture("qr_after_connect").await;
    let account = f.new_account().await;
    f.connect_account(&account, false).await;
    let mut stream = f.pair_with_qr(&account, false).await.expect("QR stream");
    assert_joined(&mut stream, &account).await;
    assert_eq!(account.running_options().await, Some(qr_options(true)));
    f.delete(&account).await;
}

#[tokio::test]
async fn pair_with_code_after_connect_account_is_refused() {
    let mut f = fixture("code_after_connect").await;
    let account = f.new_account().await;
    f.connect_account(&account, false).await;
    let answer = f.pair_with_code(&account, NUMBER).await;
    assert_refused(answer, &account, qr_options(true)).await;
    f.delete(&account).await;
}

/// The way out the refusal names: once stopped, the account pairs with the
/// options of the new call.
#[tokio::test]
async fn pair_with_code_after_disconnect_starts_in_code_mode() {
    let mut f = fixture("code_after_disconnect").await;
    let account = f.new_account().await;
    let qr = f.pair_with_qr(&account, false).await.expect("QR stream");
    drop(qr);
    f.disconnect(&account).await;
    assert_eq!(
        account.running_options().await,
        None,
        "DisconnectAccount left a client"
    );
    let _code = f
        .pair_with_code(&account, NUMBER)
        .await
        .expect("code stream");
    assert_eq!(account.running_options().await, Some(code_options(NUMBER)));
    f.delete(&account).await;
}

/// ConnectAccount keeps its contract: calling it again never fails, and its
/// options apply only to a stopped client.
#[tokio::test]
async fn connect_account_on_a_running_client_stays_idempotent() {
    let mut f = fixture("connect_idempotent").await;
    let account = f.new_account().await;
    let _qr = f.pair_with_qr(&account, false).await.expect("QR stream");
    f.connect_account(&account, true).await;
    assert_eq!(account.running_options().await, Some(qr_options(true)));
    f.delete(&account).await;
}
