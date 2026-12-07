//! Shared client code for the wamux live and validation binaries (#64).
//!
//! Every binary in `src/bin/` reaches the daemon, reads its configuration and
//! reports its checks through this crate, so a fix to any of those lands once.
//! The env contract every binary follows lives in `live_env`; the runbook is
//! `crates/wamux-tools/README.md`.

pub mod call_player_media;
pub mod commit_bench;
pub mod delivery;
pub mod inproc;
pub mod live_env;
pub mod logout_check;
pub mod media_kit;
pub mod post_pairing;
pub mod profile;
pub mod proto_schema;
pub mod qr;
pub mod report;
pub mod socket_client;
pub mod store_decode_audit;
