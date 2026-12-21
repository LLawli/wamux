//! #320: `Event::ChatThemeUpdate`, routed through `map_event`, so each test
//! also proves the event no longer falls into the RawEvent catch-all.

use wacore::types::chat_theme::{ChatTheme, ChatWallpaper};
use wacore::types::events::{ChatThemeUpdate, Event};
use whatsapp_rust::Jid;

use crate::domain::event_mapping::map_event;
use crate::proto::v1 as pb;
use crate::proto::v1::chat_wallpaper::Kind;
use crate::proto::v1::event_envelope::Event as PbEvent;

const CHAT: &str = "120363041234567890@g.us";
const SENDER: &str = "5511999000320@s.whatsapp.net";
const MESSAGE_ID: &str = "3EB0THEME320";
const SENT_MS: i64 = 1_792_000_000_123;
const SETTING_MS: i64 = 1_792_000_000_456;

fn lib(value: &str) -> Jid {
    value.parse().expect("test jid parses")
}

fn update_with(theme: Option<ChatTheme>, clear: bool, from_me: bool) -> Event {
    Event::ChatThemeUpdate(Box::new(
        ChatThemeUpdate::builder()
            .chat(lib(CHAT))
            .sender(lib(SENDER))
            .message_id(MESSAGE_ID.into())
            .timestamp(wacore::time::from_millis_or_now(SENT_MS))
            .setting_timestamp_ms(SETTING_MS)
            .clear_theme(clear)
            .maybe_theme(theme)
            .is_from_me(from_me)
            .build(),
    ))
}

fn mapped(event: &Event) -> pb::ChatThemeUpdate {
    match map_event(event).as_slice() {
        [PbEvent::ChatTheme(update)] => update.clone(),
        other => panic!("expected one ChatThemeUpdate, got {other:?}"),
    }
}

fn wallpaper_of(wallpaper: ChatWallpaper) -> Kind {
    let theme = mapped(&update_with(
        Some(ChatTheme::wallpaper(wallpaper)),
        false,
        false,
    ))
    .theme
    .expect("a theme");
    theme
        .wallpaper
        .expect("a wallpaper")
        .kind
        .expect("a wallpaper kind")
}

#[test]
fn a_color_scheme_theme_crosses_with_the_envelope_fields() {
    let update = mapped(&update_with(
        Some(ChatTheme::color_scheme("scheme-1")),
        false,
        true,
    ));
    assert_eq!(update.chat.expect("chat").value, CHAT);
    assert_eq!(update.sender.expect("sender").value, SENDER);
    assert_eq!(update.message_id, MESSAGE_ID);
    assert_eq!(
        update.timestamp, SENT_MS,
        "the stanza time, in milliseconds"
    );
    assert_eq!(update.setting_timestamp_ms, Some(SETTING_MS));
    assert!(!update.clear_theme);
    assert!(update.is_from_me);
    let theme = update.theme.expect("a theme");
    assert_eq!(theme.color_scheme_id.as_deref(), Some("scheme-1"));
    assert!(theme.wallpaper.is_none(), "no wallpaper half was sent");
}

#[test]
fn a_cleared_theme_has_no_theme_and_says_so() {
    let update = mapped(&update_with(None, true, false));
    assert!(update.clear_theme);
    assert!(update.theme.is_none());
}

#[test]
fn an_omitted_setting_timestamp_stays_unset() {
    let event = Event::ChatThemeUpdate(Box::new(
        ChatThemeUpdate::builder()
            .chat(lib(CHAT))
            .sender(lib(SENDER))
            .message_id(MESSAGE_ID.into())
            .timestamp(wacore::time::from_millis_or_now(SENT_MS))
            .clear_theme(false)
            .is_from_me(false)
            .build(),
    ));
    assert_eq!(mapped(&event).setting_timestamp_ms, None);
}

#[test]
fn default_and_solid_wallpapers_cross_every_field() {
    assert_eq!(
        wallpaper_of(ChatWallpaper::Default {
            doodle_enabled: true
        }),
        Kind::DefaultWallpaper(pb::DefaultWallpaper {
            doodle_enabled: true
        })
    );
    assert_eq!(
        wallpaper_of(ChatWallpaper::Solid {
            background_light_argb: 0xFF11_2233,
            background_dark_argb: 0xFF44_5566,
            doodle_enabled: false,
            doodle_light_argb: Some(0xFF77_8899),
            doodle_dark_argb: None,
        }),
        Kind::Solid(pb::SolidWallpaper {
            background_light_argb: 0xFF11_2233,
            background_dark_argb: 0xFF44_5566,
            doodle_enabled: false,
            doodle_light_argb: Some(0xFF77_8899),
            doodle_dark_argb: None,
        })
    );
}

#[test]
fn stock_and_animated_wallpapers_keep_the_catalog_id_and_dim_level() {
    assert_eq!(
        wallpaper_of(ChatWallpaper::Stock {
            stock_image_id: "00002".to_string(),
            dim_level: Some(0.5),
        }),
        Kind::Stock(pb::StockWallpaper {
            stock_image_id: "00002".to_string(),
            dim_level: Some(0.5),
        })
    );
    assert_eq!(
        wallpaper_of(ChatWallpaper::Animated {
            animated_wallpaper_id: "anim-7".to_string(),
            dim_level: None,
        }),
        Kind::Animated(pb::AnimatedWallpaper {
            animated_wallpaper_id: "anim-7".to_string(),
            dim_level: None,
        })
    );
}

// The library never serializes the media key; the wire does, because the same
// key already travels in the carrying message's raw_message and a client that
// cannot decrypt the wallpaper cannot show it.
#[test]
fn a_custom_wallpaper_carries_its_media_key() {
    assert_eq!(
        wallpaper_of(ChatWallpaper::Custom {
            direct_path: "/v/t62/wall".to_string(),
            media_key: vec![9; 32],
            file_enc_sha256: vec![1; 32],
            file_sha256: vec![2; 32],
            dim_level: Some(0.25),
        }),
        Kind::Custom(pb::CustomWallpaper {
            direct_path: "/v/t62/wall".to_string(),
            media_key: vec![9; 32],
            file_enc_sha256: vec![1; 32],
            file_sha256: vec![2; 32],
            dim_level: Some(0.25),
        })
    );
}
