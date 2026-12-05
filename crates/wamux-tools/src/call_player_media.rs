//! The media files `call_player_live` plays into a call (#304): what `ffmpeg`
//! is asked for, and how its output is cut into the units `CallMedia` takes.
//! Pure.

use wacore::voip::AnnexBAuSplitter;
use wamux::proto::v1 as pb;
use whatsapp_rust::voip::{OpusMlowPacketError, packetize_opus_for_mlow};

/// `CallMedia` audio is one Opus packet per 60 ms.
pub const AUDIO_PACKET_MILLIS: u64 = 60;
/// The core's video clock assumes this many access units per second.
pub const VIDEO_UNITS_PER_SECOND: u64 = 15;

const PAGE_HEADER_BYTES: usize = 27;
const CONTINUED_PACKET: u8 = 0x01;
/// A segment of this length means the packet goes on.
const FULL_SEGMENT: u8 = 255;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum OggError {
    #[error("not an Ogg stream: expected a page starting with 'OggS' and version 0")]
    NotAPage,
}

/// Opus packets out of an Ogg stream fed in arbitrary chunks. The two Opus
/// header packets are skipped; page checksums are not verified, since the
/// bytes come straight from a pipe.
#[derive(Default)]
pub struct OggOpusPackets {
    unread: Vec<u8>,
    /// A packet that goes on in the next page.
    open_packet: Vec<u8>,
}

impl OggOpusPackets {
    pub fn push(&mut self, bytes: &[u8]) -> Result<Vec<Vec<u8>>, OggError> {
        self.unread.extend_from_slice(bytes);
        let mut packets = Vec::new();
        while let Some(length) = self.next_page_length()? {
            let page: Vec<u8> = self.unread.drain(..length).collect();
            self.cut_page(&page, &mut packets);
        }
        Ok(packets)
    }

    /// The length of the first page, once all of it has arrived.
    fn next_page_length(&self) -> Result<Option<usize>, OggError> {
        let Some(header) = self.unread.get(..PAGE_HEADER_BYTES) else {
            return Ok(None);
        };
        if &header[..4] != b"OggS" || header[4] != 0 {
            return Err(OggError::NotAPage);
        }
        let table_end = PAGE_HEADER_BYTES + usize::from(header[PAGE_HEADER_BYTES - 1]);
        let Some(table) = self.unread.get(PAGE_HEADER_BYTES..table_end) else {
            return Ok(None);
        };
        let body: usize = table.iter().map(|segment| usize::from(*segment)).sum();
        let length = table_end + body;
        Ok((self.unread.len() >= length).then_some(length))
    }

    fn cut_page(&mut self, page: &[u8], packets: &mut Vec<Vec<u8>>) {
        if page[5] & CONTINUED_PACKET == 0 {
            self.open_packet.clear();
        }
        let table_end = PAGE_HEADER_BYTES + usize::from(page[PAGE_HEADER_BYTES - 1]);
        let mut at = table_end;
        for segment in &page[PAGE_HEADER_BYTES..table_end] {
            let end = at + usize::from(*segment);
            self.open_packet.extend_from_slice(&page[at..end]);
            at = end;
            if *segment != FULL_SEGMENT {
                let packet = std::mem::take(&mut self.open_packet);
                if !is_opus_header(&packet) {
                    packets.push(packet);
                }
            }
        }
    }
}

fn is_opus_header(packet: &[u8]) -> bool {
    packet.starts_with(b"OpusHead") || packet.starts_with(b"OpusTags")
}

/// H.264 Annex-B access units out of a byte stream fed in arbitrary chunks,
/// cut by the library's own splitter.
#[derive(Default)]
pub struct H264AccessUnits {
    splitter: AnnexBAuSplitter,
}

impl H264AccessUnits {
    pub fn push(&mut self, bytes: &[u8]) -> Vec<Vec<u8>> {
        let mut units = Vec::new();
        self.splitter.push(bytes, &mut units);
        units
    }

    /// The unit still open when the stream ended.
    pub fn finish(&mut self) -> Option<Vec<u8>> {
        self.splitter.finish()
    }
}

/// `ffmpeg` arguments: `file`, looped, as Opus 16 kHz mono in 60 ms packets,
/// one Ogg page per packet, on stdout.
pub fn audio_encoder_args(file: &str) -> Vec<String> {
    // The phone plays one SILK frame per packet; at 24k libopus turns to three
    // CELT frames for music, which arrive and play as silence.
    ogg_opus_args(file, "voip", "16k")
}

/// `file`, looped, as Opus from libopus' `application` at `bit_rate`.
fn ogg_opus_args(file: &str, application: &str, bit_rate: &str) -> Vec<String> {
    let page_micros = (AUDIO_PACKET_MILLIS * 1000).to_string();
    let frame_millis = AUDIO_PACKET_MILLIS.to_string();
    let mut args = looped_input(file);
    args.extend(owned(&[
        "-vn",
        "-ac",
        "1",
        "-ar",
        "16000",
        "-c:a",
        "libopus",
        "-application",
        application,
        "-b:a",
        bit_rate,
        "-frame_duration",
        &frame_millis,
        "-page_duration",
        &page_micros,
        "-f",
        "ogg",
        "pipe:1",
    ]));
    args
}

/// `audio_encoder_args` for the packet shape the call named in `attached`.
pub fn audio_args_for(file: &str, format: pb::CallAudioFormat) -> Vec<String> {
    match format {
        // MLow's framing carries CELT only. Measured: in low delay at 24k every
        // packet libopus writes is CELT.
        pb::CallAudioFormat::OpusInMlow => ogg_opus_args(file, "lowdelay", "24k"),
        pb::CallAudioFormat::StandardOpus | pb::CallAudioFormat::Unspecified => {
            audio_encoder_args(file)
        }
    }
}

/// One packet as `ffmpeg` wrote it, made into what the call carries.
pub fn packet_for(
    format: pb::CallAudioFormat,
    mut packet: Vec<u8>,
) -> Result<Vec<u8>, OpusMlowPacketError> {
    if format == pb::CallAudioFormat::OpusInMlow {
        packetize_opus_for_mlow(&mut packet)?;
    }
    Ok(packet)
}

/// `ffmpeg` arguments: `file`, looped, as H.264 constrained baseline Annex-B at
/// the core's rate, on stdout. Every access unit opens with a delimiter, SPS
/// and PPS repeat on each IDR, and an IDR comes every second, since this
/// encoder cannot be asked for one.
pub fn video_encoder_args(file: &str) -> Vec<String> {
    let rate = VIDEO_UNITS_PER_SECOND.to_string();
    let filter = format!("scale=640:-2,fps={rate},format=yuv420p");
    let mut args = looped_input(file);
    args.extend(owned(&[
        "-an",
        "-vf",
        &filter,
        "-c:v",
        "libx264",
        "-profile:v",
        "baseline",
        "-level:v",
        "3.1",
        "-preset",
        "veryfast",
        "-tune",
        "zerolatency",
        "-g",
        &rate,
        "-keyint_min",
        &rate,
        "-sc_threshold",
        "0",
        "-b:v",
        "600k",
        "-maxrate",
        "600k",
        "-bufsize",
        "300k",
        "-x264-params",
        "repeat-headers=1:sliced-threads=0:threads=1",
        "-bsf:v",
        "h264_metadata=aud=insert",
        "-f",
        "h264",
        "pipe:1",
    ]));
    args
}

fn looped_input(file: &str) -> Vec<String> {
    owned(&[
        "-hide_banner",
        "-loglevel",
        "error",
        "-stream_loop",
        "-1",
        "-i",
        file,
    ])
}

fn owned(args: &[&str]) -> Vec<String> {
    args.iter().map(|arg| arg.to_string()).collect()
}
