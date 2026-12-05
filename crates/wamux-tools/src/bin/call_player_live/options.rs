//! The environment `call_player_live` reads, validated before the socket.

use std::time::Duration;

use anyhow::Context;
use wamux_tools::live_env::{
    EnvLookup, account_ref_from, live_dest_from, required_from, socket_path_from,
};

const MEDIA_VAR: &str = "WAMUX_CALL_MEDIA";
const VIDEO_VAR: &str = "WAMUX_CALL_VIDEO";
const GRACE_VAR: &str = "WAMUX_CALL_GRACE_SECS";
const REATTACH_VAR: &str = "WAMUX_CALL_REATTACH_SECS";
const PAUSE_VAR: &str = "WAMUX_CALL_REATTACH_PAUSE_SECS";
const DEFAULT_GRACE_SECS: u32 = 300;
const DEFAULT_PAUSE_SECS: u32 = 5;

pub struct PlayerOptions {
    pub account: String,
    pub caller: String,
    pub socket: String,
    pub media: String,
    pub video: bool,
    pub grace_secs: u32,
    /// Drop the stream once after this long.
    pub reattach_after: Option<Duration>,
    pub reattach_pause: Duration,
}

impl PlayerOptions {
    pub fn from_env(lookup: EnvLookup) -> anyhow::Result<Self> {
        let account = account_ref_from(lookup)?;
        let caller = live_dest_from(lookup)?;
        let media = required_from(lookup, MEDIA_VAR, "the media file to play into the call")?;
        Ok(Self {
            account,
            caller,
            socket: socket_path_from(lookup)?,
            media,
            video: lookup(VIDEO_VAR).as_deref() == Some("1"),
            grace_secs: seconds(lookup, GRACE_VAR)?.unwrap_or(DEFAULT_GRACE_SECS),
            reattach_after: seconds(lookup, REATTACH_VAR)?.map(duration),
            reattach_pause: duration(seconds(lookup, PAUSE_VAR)?.unwrap_or(DEFAULT_PAUSE_SECS)),
        })
    }
}

fn seconds(lookup: EnvLookup, var: &str) -> anyhow::Result<Option<u32>> {
    lookup(var)
        .map(|raw| {
            raw.parse::<u32>()
                .with_context(|| format!("{var}={raw:?} is not a whole number of seconds"))
        })
        .transpose()
}

fn duration(secs: u32) -> Duration {
    Duration::from_secs(u64::from(secs))
}
