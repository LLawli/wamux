//! A chat's shared theme was set or cleared (#320).

use wacore::types::chat_theme::{ChatTheme, ChatWallpaper};
use wacore::types::events::ChatThemeUpdate;
use wamux_types::relay_lib_jid;

use crate::proto::v1 as pb;
use crate::proto::v1::chat_wallpaper::Kind;

/// Every field the library carries, the custom wallpaper's `media_key`
/// included: the same key already rides in the carrying message's
/// `raw_message`.
pub fn chat_theme_update_of(update: &ChatThemeUpdate) -> pb::ChatThemeUpdate {
    pb::ChatThemeUpdate {
        chat: relay_lib_jid(&update.chat),
        sender: relay_lib_jid(&update.sender),
        message_id: update.message_id.to_string(),
        timestamp: update.timestamp.as_millis(),
        setting_timestamp_ms: update.setting_timestamp_ms,
        clear_theme: update.clear_theme,
        theme: update.theme.as_ref().map(chat_theme_of),
        is_from_me: update.is_from_me,
    }
}

fn chat_theme_of(theme: &ChatTheme) -> pb::ChatTheme {
    pb::ChatTheme {
        color_scheme_id: theme.color_scheme_id.clone(),
        wallpaper: theme.wallpaper.as_ref().map(|wallpaper| pb::ChatWallpaper {
            kind: Some(wallpaper_kind_of(wallpaper)),
        }),
    }
}

fn wallpaper_kind_of(wallpaper: &ChatWallpaper) -> Kind {
    match wallpaper {
        ChatWallpaper::Default { doodle_enabled } => Kind::DefaultWallpaper(pb::DefaultWallpaper {
            doodle_enabled: *doodle_enabled,
        }),
        ChatWallpaper::Solid {
            background_light_argb,
            background_dark_argb,
            doodle_enabled,
            doodle_light_argb,
            doodle_dark_argb,
        } => Kind::Solid(pb::SolidWallpaper {
            background_light_argb: *background_light_argb,
            background_dark_argb: *background_dark_argb,
            doodle_enabled: *doodle_enabled,
            doodle_light_argb: *doodle_light_argb,
            doodle_dark_argb: *doodle_dark_argb,
        }),
        ChatWallpaper::Stock {
            stock_image_id,
            dim_level,
        } => Kind::Stock(pb::StockWallpaper {
            stock_image_id: stock_image_id.clone(),
            dim_level: *dim_level,
        }),
        ChatWallpaper::Custom {
            direct_path,
            media_key,
            file_enc_sha256,
            file_sha256,
            dim_level,
        } => Kind::Custom(pb::CustomWallpaper {
            direct_path: direct_path.clone(),
            media_key: media_key.clone(),
            file_enc_sha256: file_enc_sha256.clone(),
            file_sha256: file_sha256.clone(),
            dim_level: *dim_level,
        }),
        ChatWallpaper::Animated {
            animated_wallpaper_id,
            dim_level,
        } => Kind::Animated(pb::AnimatedWallpaper {
            animated_wallpaper_id: animated_wallpaper_id.clone(),
            dim_level: *dim_level,
        }),
        other => Kind::Unmapped(variant_name_of(other)),
    }
}

/// The variant name only: a variant this build does not know may carry key
/// material, so everything after the name is cut from its `Debug` form.
fn variant_name_of(wallpaper: &ChatWallpaper) -> String {
    let debug: String = format!("{wallpaper:?}");
    debug
        .split(|c: char| !c.is_alphanumeric() && c != '_')
        .next()
        .unwrap_or_default()
        .to_owned()
}

#[cfg(test)]
#[path = "chat_theme_event_tests.rs"]
mod tests;
