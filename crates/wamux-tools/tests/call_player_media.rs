//! #304: how `call_player_live` cuts what `ffmpeg` writes.

use wamux_tools::call_player_media::{
    H264AccessUnits, OggError, OggOpusPackets, audio_encoder_args, video_encoder_args,
};

const FRESH: u8 = 0;
const CONTINUED: u8 = 1;

/// One Ogg page with `segments` as its lacing and body.
fn page(flags: u8, segments: &[&[u8]]) -> Vec<u8> {
    let mut page = b"OggS".to_vec();
    page.extend([0, flags]);
    // Granule position, serial, sequence and checksum: not read.
    page.extend([0; 20]);
    page.push(u8::try_from(segments.len()).expect("few segments"));
    page.extend(
        segments
            .iter()
            .map(|s| u8::try_from(s.len()).expect("a segment")),
    );
    for segment in segments {
        page.extend_from_slice(segment);
    }
    page
}

#[test]
fn opus_headers_are_skipped_and_packets_come_out_whole() {
    let mut stream = page(FRESH, &[b"OpusHead rest"]);
    stream.extend(page(FRESH, &[b"OpusTags rest"]));
    stream.extend(page(FRESH, &[&[1, 2], &[3]]));
    let packets = OggOpusPackets::default().push(&stream).expect("ogg");
    assert_eq!(packets, vec![vec![1, 2], vec![3]]);
}

#[test]
fn a_page_fed_byte_by_byte_yields_the_same_packet_once() {
    let mut reader = OggOpusPackets::default();
    let mut packets = Vec::new();
    for byte in page(FRESH, &[&[7, 8, 9]]) {
        packets.extend(reader.push(&[byte]).expect("ogg"));
    }
    assert_eq!(packets, vec![vec![7, 8, 9]]);
}

#[test]
fn a_packet_laced_across_two_pages_is_joined() {
    let full = [5u8; 255];
    let mut reader = OggOpusPackets::default();
    assert!(reader.push(&page(FRESH, &[&full])).expect("ogg").is_empty());
    let packets = reader.push(&page(CONTINUED, &[&[6]])).expect("ogg");
    assert_eq!(packets.len(), 1);
    assert_eq!(packets[0].len(), 256);
    assert_eq!(packets[0].last(), Some(&6));
}

#[test]
fn bytes_that_are_not_a_page_are_refused() {
    let refused = OggOpusPackets::default().push(&[0; 40]);
    assert_eq!(refused, Err(OggError::NotAPage));
}

#[test]
fn access_units_are_cut_at_their_delimiters() {
    let first: &[u8] = &[0, 0, 0, 1, 0x09, 0xf0, 0, 0, 0, 1, 0x65, 0x88, 0x84];
    let second: &[u8] = &[0, 0, 0, 1, 0x09, 0xf0, 0, 0, 0, 1, 0x41, 0x9a, 0x02];
    let stream = [first, second].concat();
    let mut reader = H264AccessUnits::default();
    let mut units = Vec::new();
    for chunk in stream.chunks(3) {
        units.extend(reader.push(chunk));
    }
    units.extend(reader.finish());
    assert_eq!(units, vec![first.to_vec(), second.to_vec()]);
}

#[test]
fn ffmpeg_is_asked_for_what_call_media_takes() {
    let audio = audio_encoder_args("in.mp4").join(" ");
    for want in [
        "-ar 16000",
        "-ac 1",
        "-frame_duration 60",
        "-page_duration 60000",
        // One SILK frame per packet, the only shape heard live (#304).
        "-application voip",
        "-b:a 16k",
    ] {
        assert!(audio.contains(want), "{want} in {audio}");
    }
    let video = video_encoder_args("in.mp4").join(" ");
    for want in ["-profile:v baseline", "fps=15", "-g 15", "aud=insert"] {
        assert!(video.contains(want), "{want} in {video}");
    }
}
