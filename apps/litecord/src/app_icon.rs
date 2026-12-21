//! The app icon you pick (Settings → Appearance → App Icon): LiteCord's ring
//! on a tile of any colour, or a picture of your own. The window, its
//! taskbar button and the tray icon show it; the .exe and its shortcuts keep
//! the built-in one.
//!
//! The choice is a string in prefs: empty for the built-in icon, `#rrggbb`
//! for a coloured tile, `custom` for the picture saved as [`CUSTOM_FILE`].

use image::RgbaImage;
use std::sync::{Arc, Mutex};

/// Your own picture, kept in the config folder as a 256 px PNG.
const CUSTOM_FILE: &str = "app-icon.png";
pub const CUSTOM: &str = "custom";
/// The size every icon is made at (and a picture of your own's smallest).
pub const SIZE: u32 = 256;
/// The largest picture file taken, and its longest side.
const MAX_BYTES: u64 = 5 * 1024 * 1024;
const MAX_SIDE: u32 = 4096;

/// The coloured tiles offered, Discord's colours.
pub const PRESETS: &[(&str, u32)] = &[
    ("Blurple", 0x5865F2),
    ("Red", 0xED4245),
    ("Orange", 0xF57731),
    ("Yellow", 0xFEE75C),
    ("Green", 0x57F287),
    ("Teal", 0x1ABC9C),
    ("Pink", 0xEB459E),
    ("Purple", 0x9B59B6),
    ("Dark", 0x1E1F22),
];

struct Current {
    choice: String,
    /// None: the built-in icon.
    picture: Option<Arc<RgbaImage>>,
}

static CURRENT: Mutex<Current> = Mutex::new(Current { choice: String::new(), picture: None });

/// A `#rrggbb` choice's colour.
pub fn colour_of(choice: &str) -> Option<u32> {
    let hex = choice.strip_prefix('#').filter(|h| h.len() == 6)?;
    u32::from_str_radix(hex, 16).ok()
}

/// The choice for a coloured tile.
pub fn colour_choice(colour: u32) -> String {
    format!("#{colour:06x}")
}

/// LiteCord's ring on a rounded tile of `colour`, as the built-in app icon
/// is drawn (`LiteCord-logos/ring_apply.py`): white ring, black on a light tile.
pub fn tile_svg(colour: u32) -> String {
    let path = include_str!("../assets/litecord.svg").split("d=\"").nth(1).and_then(|s| s.split('"').next()).unwrap_or_default();
    let [r, g, b] = [(colour >> 16) & 0xff, (colour >> 8) & 0xff, colour & 0xff].map(|c| c as f32);
    let ring = if 0.299 * r + 0.587 * g + 0.114 * b > 160.0 { "#000000" } else { "#ffffff" };
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 256 256" width="256" height="256"><rect x="8" y="8" width="240" height="240" rx="56" fill="#{colour:06x}"/><g transform="translate(128 128) scale(0.78) translate(-127.5 -128)"><path fill="{ring}" d="{path}"/></g></svg>"##
    )
}

/// The icon for `choice` at [`SIZE`] px, None for the built-in one (or a
/// picture that can't be read any more).
fn render(choice: &str) -> Option<RgbaImage> {
    if choice == CUSTOM {
        let path = crate::paths::config_dir()?.join(CUSTOM_FILE);
        return match image::open(&path) {
            Ok(img) => Some(img.resize_exact(SIZE, SIZE, image::imageops::FilterType::Lanczos3).into_rgba8()),
            Err(e) => {
                log::warn!("app icon: couldn't read {} ({e}); using the built-in one", path.display());
                None
            }
        };
    }
    let svg = tile_svg(colour_of(choice)?);
    let img = crate::svg::rasterize(svg.as_bytes(), eframe::egui::load::SizeHint::Size(SIZE, SIZE)).ok()?;
    let raw = img.pixels.iter().flat_map(|c| c.to_srgba_unmultiplied()).collect();
    RgbaImage::from_raw(img.size[0] as u32, img.size[1] as u32, raw)
}

/// Show `choice` from now on. Returns whether the icon changed.
pub fn set(choice: &str) -> bool {
    let Ok(mut current) = CURRENT.lock() else { return false };
    if current.choice == choice {
        return false;
    }
    current.choice = choice.to_string();
    current.picture = render(choice).map(Arc::new);
    true
}

/// Your own picture at `n` px, if you've chosen one (whichever icon is in use).
pub fn custom_pixels(n: u32) -> Option<RgbaImage> {
    let picture = render(CUSTOM)?;
    Some(image::imageops::resize(&picture, n, n, image::imageops::FilterType::Lanczos3))
}

/// Whether the built-in icon is shown.
pub fn is_built_in() -> bool {
    CURRENT.lock().map_or(true, |c| c.picture.is_none())
}

/// The icon at `n` × `n` px (straight RGBA), None for the built-in one.
pub fn pixels(n: u32) -> Option<RgbaImage> {
    let picture = CURRENT.lock().ok()?.picture.clone()?;
    Some(if n == SIZE { (*picture).clone() } else { image::imageops::resize(&*picture, n, n, image::imageops::FilterType::Lanczos3) })
}

/// Give the window the icon in use (not on Windows: `tray::set_window_icons`
/// sets it there at the sizes Windows wants).
pub fn show_on_window(ctx: &eframe::egui::Context) {
    #[cfg(not(windows))]
    {
        let icon = match pixels(SIZE) {
            Some(img) => eframe::egui::IconData { width: img.width(), height: img.height(), rgba: img.into_raw() },
            None => crate::built_in_icon(),
        };
        ctx.send_viewport_cmd(eframe::egui::ViewportCommand::Icon(Some(Arc::new(icon))));
    }
    #[cfg(windows)]
    let _ = ctx;
}

/// The middle square of `img`, at [`SIZE`] px.
fn square(img: image::DynamicImage) -> RgbaImage {
    let side = img.width().min(img.height());
    img.crop_imm((img.width() - side) / 2, (img.height() - side) / 2, side, side).resize_exact(SIZE, SIZE, image::imageops::FilterType::Lanczos3).into_rgba8()
}

/// Take the picture at `path` as your icon (a PNG, JPG or WebP of [`SIZE`]
/// to [`MAX_SIDE`] px a side; another shape is cut to its middle square) and
/// show it. The error is said to you as it is.
pub fn import(path: &std::path::Path) -> Result<(), String> {
    use crate::i18n::tr;
    let len = std::fs::metadata(path).map_err(|e| e.to_string())?.len();
    if len > MAX_BYTES {
        return Err(tr("That picture is over 5 MB.").to_string());
    }
    let not_a_picture = || tr("That file isn't a PNG, JPG or WebP picture.").to_string();
    let reader = || image::ImageReader::open(path).and_then(|r| r.with_guessed_format()).map_err(|e| e.to_string());
    // The size first, from the header: a huge picture is refused before it's decoded.
    let (w, h) = reader()?.into_dimensions().map_err(|_| not_a_picture())?;
    if w.min(h) < SIZE || w.max(h) > MAX_SIDE {
        return Err(crate::i18n::trf("That picture is {w} × {h} px. It needs to be 256 × 256 to 4096 × 4096 px.", &[("w", &w), ("h", &h)]));
    }
    let img = reader()?.decode().map_err(|_| not_a_picture())?;
    let dir = crate::paths::config_dir().ok_or("no settings folder")?;
    square(img).save_with_format(dir.join(CUSTOM_FILE), image::ImageFormat::Png).map_err(|e| e.to_string())?;
    // (Read again even if it was already your icon: the picture is new.)
    if let Ok(mut current) = CURRENT.lock() {
        current.choice.clear();
    }
    set(CUSTOM);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choices_read_back() {
        assert_eq!(colour_of(&colour_choice(0x5865F2)), Some(0x5865F2));
        assert_eq!(colour_of(""), None);
        assert_eq!(colour_of(CUSTOM), None);
        assert_eq!(colour_of("#12345"), None);
    }

    #[test]
    fn a_tile_draws_with_its_ring_in_the_middle() {
        let img = render(&colour_choice(0x5865F2)).expect("drawn");
        assert_eq!(img.dimensions(), (SIZE, SIZE));
        // The corner is outside the rounded tile, the left edge is tile colour.
        assert_eq!(img.get_pixel(0, 0)[3], 0);
        assert_eq!(img.get_pixel(20, 128).0, [0x58, 0x65, 0xF2, 255]);
        // The ring's left side is white on a dark tile, black on a light one.
        let ring = |c| render(&colour_choice(c)).unwrap().get_pixel(50, 128).0;
        assert_eq!(ring(0x5865F2), [255, 255, 255, 255]);
        assert_eq!(ring(0xFFFFFF), [0, 0, 0, 255]);
    }

    #[test]
    fn pictures_too_small_or_too_big_are_refused_before_decoding() {
        let dir = std::env::temp_dir().join(format!("litecord-app-icon-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for (w, h) in [(100, 300), (5000, 300)] {
            let path = dir.join(format!("{w}x{h}.png"));
            RgbaImage::new(w, h).save(&path).unwrap();
            let err = import(&path).expect_err("refused");
            assert!(err.contains(&format!("{w} × {h}")), "{err}");
        }
        let junk = dir.join("junk.png");
        std::fs::write(&junk, b"not a picture").unwrap();
        assert!(import(&junk).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_wide_picture_is_cut_to_its_middle() {
        let mut img = RgbaImage::from_pixel(600, 300, image::Rgba([255, 0, 0, 255]));
        for y in 0..300 {
            for x in 150..450 {
                img.put_pixel(x, y, image::Rgba([0, 0, 255, 255]));
            }
        }
        let out = square(image::DynamicImage::ImageRgba8(img));
        assert_eq!(out.dimensions(), (SIZE, SIZE));
        assert_eq!(out.get_pixel(2, 128).0, [0, 0, 255, 255]);
    }
}
