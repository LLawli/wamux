//! One `ffmpeg` per medium, paced in real time into a `CallMedia` stream. The
//! tasks and their children die with the `JoinSet` that holds them.

use std::process::Stdio;
use std::time::Duration;

use anyhow::Context;
use tokio::io::AsyncReadExt;
use tokio::process::{Child, ChildStdout, Command};
use tokio::sync::mpsc;
use tokio::task::JoinSet;
use tokio::time::MissedTickBehavior;
use wamux::proto::v1 as pb;
use wamux::proto::v1::call_media_request::Part;
use wamux_tools::call_player_media::{
    AUDIO_PACKET_MILLIS, H264AccessUnits, OggOpusPackets, VIDEO_UNITS_PER_SECOND, audio_args_for,
    packet_for, video_encoder_args,
};

/// Units read ahead of the pacer; `ffmpeg` waits on the pipe past it.
const READ_AHEAD: usize = 8;
const READ_CHUNK: usize = 16 * 1024;

#[derive(Clone, Copy)]
pub enum Medium {
    /// Audio in the packet shape the call named in `attached`.
    Audio(pb::CallAudioFormat),
    Video,
}

impl Medium {
    fn interval(self) -> Duration {
        match self {
            Self::Audio(_) => Duration::from_millis(AUDIO_PACKET_MILLIS),
            Self::Video => Duration::from_micros(1_000_000 / VIDEO_UNITS_PER_SECOND),
        }
    }
}

/// Start playing `file` as `medium` into `stream`.
pub fn play_into(
    tasks: &mut JoinSet<()>,
    medium: Medium,
    file: &str,
    stream: mpsc::Sender<pb::CallMediaRequest>,
) -> anyhow::Result<()> {
    let args = match medium {
        Medium::Audio(format) => audio_args_for(file, format),
        Medium::Video => video_encoder_args(file),
    };
    let (child, stdout) = spawn_ffmpeg(&args)?;
    let (units, read) = mpsc::channel(READ_AHEAD);
    tasks.spawn(async move {
        // Owned here so `kill_on_drop` stays armed while the pipe is read.
        let _child = child;
        if let Err(error) = read_units(medium, stdout, units).await {
            eprintln!("ffmpeg output: {error:#}");
        }
    });
    tasks.spawn(pace(medium, read, stream));
    Ok(())
}

fn spawn_ffmpeg(args: &[String]) -> anyhow::Result<(Child, ChildStdout)> {
    let mut child = Command::new("ffmpeg")
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .context("spawning ffmpeg (is it on PATH?)")?;
    let stdout = child.stdout.take().context("ffmpeg has no stdout pipe")?;
    Ok((child, stdout))
}

async fn read_units(
    medium: Medium,
    mut stdout: ChildStdout,
    units: mpsc::Sender<Vec<u8>>,
) -> anyhow::Result<()> {
    let mut packets = OggOpusPackets::default();
    let mut access_units = H264AccessUnits::default();
    let mut chunk = vec![0u8; READ_CHUNK];
    loop {
        let read = stdout.read(&mut chunk).await?;
        if read == 0 {
            return Ok(());
        }
        let cut = match medium {
            Medium::Audio(format) => packets
                .push(&chunk[..read])?
                .into_iter()
                .map(|packet| packet_for(format, packet))
                .collect::<Result<Vec<_>, _>>()?,
            Medium::Video => access_units.push(&chunk[..read]),
        };
        for unit in cut {
            if units.send(unit).await.is_err() {
                return Ok(());
            }
        }
    }
}

async fn pace(
    medium: Medium,
    mut units: mpsc::Receiver<Vec<u8>>,
    stream: mpsc::Sender<pb::CallMediaRequest>,
) {
    let mut ticks = tokio::time::interval(medium.interval());
    // A late tick is not made up with a burst: the call is real time.
    ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
    while let Some(unit) = units.recv().await {
        ticks.tick().await;
        let part = match medium {
            Medium::Audio(_) => Part::Audio(unit),
            Medium::Video => Part::Video(unit),
        };
        let request = pb::CallMediaRequest { part: Some(part) };
        if stream.send(request).await.is_err() {
            return;
        }
    }
}
