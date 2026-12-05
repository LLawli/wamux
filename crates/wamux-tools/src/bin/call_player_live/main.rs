//! Live validation for issue #304: answer a call from one number, play a file
//! into it and count what the caller sends back.
//!
//! SAFETY: only a call from `WAMUX_LIVE_DEST` is answered, and the bin refuses
//! to run without it. Nothing else is accepted or rejected.
//!
//! Usage: call_player_live   (needs `ffmpeg` on PATH)
//! Env: WAMUX_REF                     the answering account (required)
//!      WAMUX_LIVE_DEST               the only caller answered (required)
//!      WAMUX_CALL_MEDIA              the file to play, looped (required)
//!      WAMUX_CALL_VIDEO=1            answer video calls with video, and accept
//!                                    the caller's request to add it
//!      WAMUX_CALL_GRACE_SECS         reconnect grace asked in AcceptCall (300)
//!      WAMUX_CALL_REATTACH_SECS      drop the stream after this long, once
//!      WAMUX_CALL_REATTACH_PAUSE_SECS  how long to stay away (5)
//!
//! It proves that AcceptCall answers and that frames arrive. Whether the file
//! is heard and seen is for the person on the phone to say.

mod options;
mod play;
mod session;

use std::process::ExitCode;
use std::time::Duration;

use wamux::proto::v1::account_service_client::AccountServiceClient;
use wamux::proto::v1::call_service_client::CallServiceClient;
use wamux_tools::live_env::process_env;
use wamux_tools::report::Report;
use wamux_tools::socket_client::{account_ref, connect_uds, subscribe_account, wait_connected};

use options::PlayerOptions;
use session::{AnsweredCall, accept_call, wait_for_offer};

const CONNECT_WITHIN: Duration = Duration::from_secs(30);

#[tokio::main]
async fn main() -> anyhow::Result<ExitCode> {
    let options = PlayerOptions::from_env(&process_env)?;
    let channel = connect_uds(&options.socket).await?;
    let account = account_ref(&options.account);
    let mut accounts = AccountServiceClient::new(channel.clone());
    // Subscribed before connecting, so an offer right after cannot be missed.
    let mut events = subscribe_account(channel.clone(), &account).await?;
    let own = wait_connected(&mut accounts, &account, CONNECT_WITHIN).await?;
    println!("connected as {own}; call it from {}", options.caller);
    let offer = wait_for_offer(&mut events, &options.caller).await?;
    let mut calls = CallServiceClient::new(channel);
    let video = options.video && offer.is_video;
    accept_call(&mut calls, &account, &offer, video, options.grace_secs).await?;
    let mut report = Report::new();
    report.accepted("Call.AcceptCall", format!("call {}", offer.call_id));
    let mut call = AnsweredCall::new(calls, account, offer.call_id, video);
    call.hold_until_it_ends(&options).await?;
    call.tally.judge(&mut report);
    Ok(report.finish())
}
