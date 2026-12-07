//! #304: what `call_player_live` asks of `ffmpeg`, and does to its packets, for
//! each audio format a call can name.

use wamux::proto::v1::CallAudioFormat;
use wamux_tools::call_player_media::{audio_args_for, audio_encoder_args, packet_for};
use whatsapp_rust::voip::packetize_opus_for_mlow;

/// Three CELT frames of 20 ms (TOC config 23, code 3), as `ffmpeg` writes them
/// in low delay.
const CELT: [u8; 8] = [0xbb, 0x03, 0x17, 0x5f, 0x74, 0x8e, 0x21, 0x42];
/// One SILK wideband frame of 60 ms.
const SILK: [u8; 6] = [0x58, 0xe0, 0x4e, 0x2f, 0x4a, 0x27];

#[test]
fn standard_opus_keeps_the_one_silk_frame_arguments() {
    let args = audio_args_for("in.mp4", CallAudioFormat::StandardOpus);
    assert_eq!(args, audio_encoder_args("in.mp4"));
}

#[test]
fn opus_in_mlow_asks_ffmpeg_for_celt() {
    let args = audio_args_for("in.mp4", CallAudioFormat::OpusInMlow).join(" ");
    for want in ["-application lowdelay", "-b:a 24k", "-frame_duration 60"] {
        assert!(args.contains(want), "{want} in {args}");
    }
}

#[test]
fn only_a_group_calls_packets_take_the_mlow_header() {
    let standard = packet_for(CallAudioFormat::StandardOpus, SILK.to_vec());
    assert_eq!(standard.expect("untouched"), SILK);
    let mut want = CELT.to_vec();
    packetize_opus_for_mlow(&mut want).expect("CELT");
    let escaped = packet_for(CallAudioFormat::OpusInMlow, CELT.to_vec());
    assert_eq!(escaped.expect("rewritten"), want);
    assert_ne!(want, CELT);
    assert!(packet_for(CallAudioFormat::OpusInMlow, SILK.to_vec()).is_err());
}
