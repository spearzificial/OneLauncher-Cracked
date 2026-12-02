use bytes::Bytes;
use freya::query::{QueriesStorage, Query, QueryCapability, UseQuery, use_query};
use oneclient_common::paths::{shared_minecraft_dir, skin_file_path, skin_meta_path, skins_dir};
use serde::{Deserialize, Serialize};
use std::time::Duration;

use crate::AppAssets;

const SKIN_STALE: Duration = Duration::from_secs(5 * 60);
const SKIN_CLEAN: Duration = Duration::from_secs(30 * 60);

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct CustomSkinKeys {
    pub uuid: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CustomSkinData {
    pub uuid: String,
    pub has_custom: bool,
    pub bytes: Option<Bytes>,
    pub is_slim: bool,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
struct SkinMetadata {
    pub is_slim: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CustomSkinQuery;

impl QueryCapability for CustomSkinQuery {
    type Ok = CustomSkinData;
    type Err = String;
    type Keys = CustomSkinKeys;

    async fn run(&self, keys: &Self::Keys) -> Result<Self::Ok, Self::Err> {
        let uuid = &keys.uuid;
        if uuid.is_empty() {
            return Ok(CustomSkinData {
                uuid: String::new(),
                has_custom: false,
                bytes: None,
                is_slim: false,
            });
        }

        let skin_path = skin_file_path(uuid).map_err(|e| e.to_string())?;
        let meta_path = skin_meta_path(uuid).map_err(|e| e.to_string())?;

        if !skin_path.exists() {
            return Ok(CustomSkinData {
                uuid: uuid.clone(),
                has_custom: false,
                bytes: None,
                is_slim: false,
            });
        }

        let bytes = polyio::read(&skin_path)
            .await
            .map_err(|e| format!("Failed to read custom skin: {e}"))?;

        let is_slim = if meta_path.exists() {
            polyio::read_to_string(&meta_path)
                .await
                .ok()
                .and_then(|s| serde_json::from_str::<SkinMetadata>(&s).ok())
                .map(|m| m.is_slim)
                .unwrap_or(false)
        } else {
            false
        };

        Ok(CustomSkinData {
            uuid: uuid.clone(),
            has_custom: true,
            bytes: Some(Bytes::from(bytes)),
            is_slim,
        })
    }
}

pub fn use_custom_skin(uuid: String) -> UseQuery<CustomSkinQuery> {
    use_query(
        Query::new(CustomSkinKeys { uuid }, CustomSkinQuery)
            .stale_time(SKIN_STALE)
            .clean_time(SKIN_CLEAN),
    )
}

pub async fn invalidate_skin_queries(uuid: Option<&str>) {
    if let Some(uuid) = uuid {
        QueriesStorage::<CustomSkinQuery>::invalidate_matching(CustomSkinKeys {
            uuid: uuid.to_string(),
        })
        .await;
    } else {
        QueriesStorage::<CustomSkinQuery>::invalidate_all().await;
    }
}

pub fn use_player_skin(uuid: String) -> (Bytes, bool) {
    let custom_query = use_custom_skin(uuid.clone());
    let custom_data = crate::hooks::settled_or_loading(&custom_query);

    let profile = super::use_player_profile(uuid.clone(), None::<String>);

    let (skin_url, is_slim) = crate::hooks::settled_or_loading(&profile)
        .map_or((None, false), |profile| (profile.skin_url, profile.is_slim));

    let skin_query = super::use_cached_image(skin_url.clone(), 256);

    let default_slim = (java_string_hash(&uuid) & 1) == 1;

    if let Some((bytes, is_slim)) = custom_data
        .filter(|c| c.has_custom)
        .and_then(|c| c.bytes.map(|b| (b, c.is_slim)))
    {
        return (bytes, is_slim);
    }

    match crate::hooks::loaded_image(skin_url.as_deref(), &skin_query) {
        Some((_, bytes)) => (bytes, is_slim),
        None if default_slim => (default_skin(true), true),
        None => (default_skin(false), false),
    }
}

/// Bundled Steve/Alex skin. `Bytes` clones share one buffer, which keeps the
/// pointer-keyed head cache in `Avatar` valid across renders.
pub(crate) fn default_skin(slim: bool) -> Bytes {
    static STEVE: std::sync::LazyLock<Bytes> =
        std::sync::LazyLock::new(|| AppAssets::get_bytes("steve.png").unwrap_or_default());
    static ALEX: std::sync::LazyLock<Bytes> =
        std::sync::LazyLock::new(|| AppAssets::get_bytes("alex.png").unwrap_or_default());
    if slim { ALEX.clone() } else { STEVE.clone() }
}

pub fn java_string_hash(s: &str) -> i32 {
    let mut h: i32 = 0;
    for c in s.encode_utf16() {
        h = h.wrapping_mul(31).wrapping_add(c as i32);
    }
    h
}

pub async fn save_account_skin(
    uuid: &str,
    username: Option<&str>,
    skin_bytes: &[u8],
    is_slim: bool,
) -> Result<(), String> {
    let skins_folder = skins_dir().map_err(|e| e.to_string())?;
    polyio::create_dir_all(&skins_folder)
        .await
        .map_err(|e| e.to_string())?;

    let img = image::load_from_memory(skin_bytes)
        .map_err(|e| format!("Invalid image format: {e}"))?
        .to_rgba8();

    let (w, h) = (img.width(), img.height());

    let normalized_img = if w == 64 && h == 32 {
        upgrade_legacy_skin(&img)
    } else if w == 64 && h == 64 {
        img
    } else {
        return Err(format!(
            "Invalid Minecraft skin dimensions: {w}x{h}. Must be 64x64 or 64x32."
        ));
    };

    let mut png_bytes = Vec::new();
    let mut cursor = std::io::Cursor::new(&mut png_bytes);
    normalized_img
        .write_to(&mut cursor, image::ImageFormat::Png)
        .map_err(|e| format!("Failed to encode PNG: {e}"))?;

    let meta = SkinMetadata { is_slim };
    let meta_json = serde_json::to_string_pretty(&meta)
        .map_err(|e| format!("Failed to serialize metadata: {e}"))?;

    for dir in oneclient_common::paths::all_skins_dirs() {
        let _ = polyio::create_dir_all(&dir).await;
        let _ = polyio::write(&dir.join(format!("{uuid}.png")), &png_bytes).await;
        let _ = polyio::write(&dir.join(format!("{uuid}.json")), meta_json.as_bytes()).await;
        let _ = polyio::write(&dir.join(format!("{uuid}.meta.json")), meta_json.as_bytes()).await;
        if let Some(uname) = username.filter(|u| !u.is_empty()) {
            let _ = polyio::write(&dir.join(format!("{uname}.png")), &png_bytes).await;
            let _ = polyio::write(&dir.join(format!("{uname}.json")), meta_json.as_bytes()).await;
        }
    }

    if let Some(uname) = username.filter(|u| !u.is_empty()) {
        let _ = sync_custom_skin_loader(uname, &png_bytes).await;
    }

    invalidate_skin_queries(Some(uuid)).await;

    Ok(())
}

/// Turns a 64x32 skin into the 64x64 layout the way Minecraft does: the
/// missing left arm and leg are mirrored copies of the right ones
pub(crate) fn upgrade_legacy_skin(legacy: &image::RgbaImage) -> image::RgbaImage {
    let mut skin = image::RgbaImage::new(64, 64);
    image::imageops::overlay(&mut skin, legacy, 0, 0);

    // (x, y, dx, dy, width, height) from Minecraft's processLegacySkin, all mirrored on x
    const COPIES: [(u32, u32, i32, i32, u32, u32); 12] = [
        (4, 16, 16, 32, 4, 4),
        (8, 16, 16, 32, 4, 4),
        (0, 20, 24, 32, 4, 12),
        (4, 20, 16, 32, 4, 12),
        (8, 20, 8, 32, 4, 12),
        (12, 20, 16, 32, 4, 12),
        (44, 16, -8, 32, 4, 4),
        (48, 16, -8, 32, 4, 4),
        (40, 20, 0, 32, 4, 12),
        (44, 20, -8, 32, 4, 12),
        (48, 20, -16, 32, 4, 12),
        (52, 20, -8, 32, 4, 12),
    ];
    for (x, y, dx, dy, width, height) in COPIES {
        for i in 0..width {
            for j in 0..height {
                let pixel = *legacy.get_pixel(x + i, y + j);
                let to_x = (x as i32 + dx) as u32 + (width - 1 - i);
                let to_y = (y as i32 + dy) as u32 + j;
                skin.put_pixel(to_x, to_y, pixel);
            }
        }
    }
    skin
}

pub const ELY_BY_SKIN_SYSTEM: &str = "https://skinsystem.ely.by";

/// Reads `/textures/{name}` from the Ely.by skin system: the skin URL and
/// whether it uses the slim model
pub(crate) fn parse_ely_by_textures(body: &str) -> Option<(String, bool)> {
    let textures: serde_json::Value = serde_json::from_str(body).ok()?;
    let skin = textures.get("SKIN")?;
    let url = skin.get("url")?.as_str()?.to_string();
    let slim = skin
        .pointer("/metadata/model")
        .and_then(serde_json::Value::as_str)
        == Some("slim");
    Some((url, slim))
}

/// `None` when Ely.by has no skin for that name
pub async fn fetch_ely_by_skin(username: &str) -> Result<Option<(Vec<u8>, bool)>, String> {
    let username = username.trim().to_string();
    if username.is_empty() {
        return Ok(None);
    }
    let http = crate::launcher::state()
        .map_err(|e| e.to_string())?
        .services
        .requester
        .http()
        .clone();
    crate::launcher::off_ui(async move {
        let response = http
            .get(format!("{ELY_BY_SKIN_SYSTEM}/textures/{username}"))
            .send()
            .await
            .map_err(|e| format!("Could not reach Ely.by: {e}"))?;
        if response.status() == reqwest::StatusCode::NO_CONTENT
            || response.status() == reqwest::StatusCode::NOT_FOUND
        {
            return Ok(None);
        }
        let body = response
            .error_for_status()
            .map_err(|e| format!("Ely.by skin lookup failed: {e}"))?
            .text()
            .await
            .map_err(|e| e.to_string())?;
        let Some((url, slim)) = parse_ely_by_textures(&body) else {
            return Ok(None);
        };
        let png = http
            .get(&url)
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(|e| format!("Could not download the Ely.by skin: {e}"))?
            .bytes()
            .await
            .map_err(|e| e.to_string())?;
        Ok(Some((png.to_vec(), slim)))
    })
    .await
}

/// Copies an Ely.by player's skin onto a launcher account
pub async fn import_ely_by_skin(
    uuid: &str,
    account_username: &str,
    ely_username: &str,
) -> Result<(), String> {
    match fetch_ely_by_skin(ely_username).await? {
        Some((png, slim)) => save_account_skin(uuid, Some(account_username), &png, slim).await,
        None => Err(format!("Ely.by has no skin for \"{}\".", ely_username.trim())),
    }
}

/// Keeps the launcher's copy of an Ely.by account's own skin current
pub async fn refresh_ely_by_account_skin(uuid: &str, username: &str) -> Result<(), String> {
    match fetch_ely_by_skin(username).await? {
        Some((png, slim)) => save_account_skin(uuid, Some(username), &png, slim).await,
        None => delete_account_skin(uuid, Some(username)).await,
    }
}

pub async fn delete_account_skin(uuid: &str, username: Option<&str>) -> Result<(), String> {
    for dir in oneclient_common::paths::all_skins_dirs() {
        let _ = polyio::remove_file(&dir.join(format!("{uuid}.png"))).await;
        let _ = polyio::remove_file(&dir.join(format!("{uuid}.json"))).await;
        let _ = polyio::remove_file(&dir.join(format!("{uuid}.meta.json"))).await;
        if let Some(uname) = username.filter(|u| !u.is_empty()) {
            let _ = polyio::remove_file(&dir.join(format!("{uname}.png"))).await;
            let _ = polyio::remove_file(&dir.join(format!("{uname}.json"))).await;
        }
    }

    if let Some(uname) = username.filter(|u| !u.is_empty()) {
        let _ = remove_custom_skin_loader(uname).await;
    }

    invalidate_skin_queries(Some(uuid)).await;

    Ok(())
}

async fn sync_custom_skin_loader(username: &str, skin_png: &[u8]) -> Result<(), String> {
    if let Ok(mc_dir) = shared_minecraft_dir() {
        let cached_dir = mc_dir.join("cachedImages").join("skins");
        let _ = polyio::create_dir_all(&cached_dir).await;
        let _ = polyio::write(&cached_dir.join(format!("{username}.png")), skin_png).await;

        let cfg_dir = mc_dir.join("config").join("offlineskins");
        let _ = polyio::create_dir_all(&cfg_dir).await;
        let _ = polyio::write(&cfg_dir.join(format!("{username}.png")), skin_png).await;
    }
    Ok(())
}

async fn remove_custom_skin_loader(username: &str) -> Result<(), String> {
    if let Ok(mc_dir) = shared_minecraft_dir() {
        let target1 = mc_dir
            .join("cachedImages")
            .join("skins")
            .join(format!("{username}.png"));
        if target1.exists() {
            let _ = polyio::remove_file(&target1).await;
        }
        let target2 = mc_dir
            .join("config")
            .join("offlineskins")
            .join(format!("{username}.png"));
        if target2.exists() {
            let _ = polyio::remove_file(&target2).await;
        }
    }
    Ok(())
}

#[cfg(test)]
mod default_skin_tests {
    use super::default_skin;

    // The avatar caches its composed head by the skin buffer's address, so the
    // bundled default skin has to come back as the same allocation every time.
    // A fresh copy per render invalidated that cache and rendered in a loop.
    #[test]
    fn the_default_skin_is_one_shared_buffer() {
        for slim in [false, true] {
            let first = default_skin(slim);
            let second = default_skin(slim);
            assert!(!first.is_empty(), "the bundled default skin should load");
            assert_eq!(
                first.as_ptr(),
                second.as_ptr(),
                "default skin must not be reallocated per call (slim={slim})"
            );
        }
    }
}

#[cfg(test)]
mod skin_import_tests {
    use super::{parse_ely_by_textures, upgrade_legacy_skin};

    fn legacy_skin() -> image::RgbaImage {
        let mut img = image::RgbaImage::new(64, 32);
        // Right leg front face lives at (4,20)-(8,32); right arm front at (44,20)-(48,32)
        for (x, y) in (4..8).flat_map(|x| (20..32).map(move |y| (x, y))) {
            img.put_pixel(x, y, image::Rgba([x as u8 * 10, 200, 0, 255]));
        }
        for (x, y) in (44..48).flat_map(|x| (20..32).map(move |y| (x, y))) {
            img.put_pixel(x, y, image::Rgba([0, x as u8, 200, 255]));
        }
        img
    }

    // A 64x32 skin has no left arm or leg; Minecraft mirrors the right ones.
    // Pasting it into the top half alone left those limbs invisible in game.
    #[test]
    fn legacy_skins_get_mirrored_left_limbs() {
        let upgraded = upgrade_legacy_skin(&legacy_skin());

        assert_eq!(upgraded.dimensions(), (64, 64));
        // Left leg front (20..24, 52..64) mirrors right leg front (4..8, 20..32)
        for i in 0..4 {
            for j in 0..12 {
                assert_eq!(
                    upgraded.get_pixel(20 + i, 52 + j),
                    legacy_skin().get_pixel(4 + (3 - i), 20 + j),
                    "left leg pixel ({i},{j})"
                );
                assert_eq!(
                    upgraded.get_pixel(36 + i, 52 + j),
                    legacy_skin().get_pixel(44 + (3 - i), 20 + j),
                    "left arm pixel ({i},{j})"
                );
            }
        }
        // The top half is kept as is
        assert_eq!(upgraded.get_pixel(5, 25), legacy_skin().get_pixel(5, 25));
    }

    #[test]
    fn ely_by_textures_give_the_skin_url_and_model() {
        assert_eq!(
            parse_ely_by_textures(r#"{"SKIN":{"url":"http://ely.by/storage/skins/a.png"}}"#),
            Some(("http://ely.by/storage/skins/a.png".to_string(), false))
        );
        assert_eq!(
            parse_ely_by_textures(
                r#"{"SKIN":{"url":"http://ely.by/s.png","metadata":{"model":"slim"}},"CAPE":{"url":"x"}}"#
            ),
            Some(("http://ely.by/s.png".to_string(), true))
        );
        assert_eq!(parse_ely_by_textures(r#"{"CAPE":{"url":"x"}}"#), None);
        assert_eq!(parse_ely_by_textures(""), None);
    }
}
