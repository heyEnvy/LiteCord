//! User Settings → Profiles, laid out like Discord's profile editor (the
//! editing panel of its profile window): "Main Profile" or a server's
//! profile at the top left, the tiles that change how it looks under it, and
//! the profile card on the right, edited where it's drawn.
//!
//! Save sends what Discord web's editor sends (read 2026-12-11), one request
//! after the other and only what changed: name, picture, decoration,
//! nameplate and name style to `PATCH /users/@me` (a server's to
//! `PATCH /guilds/{id}/members/@me`); pronouns, bio, banner, theme and profile
//! effect to `PATCH /users/@me/profile` (`/guilds/{id}/profile/@me`); then a
//! new server tag to `PUT /users/@me/clan`.

use crate::app::{CaptchaPrompt, LiteCord};
use crate::backend::Command;
use crate::captcha_view::Challenge;
use crate::style::{icon, icon_font, overlay, rgb, Theme};
use discord::model::{AvatarDecoration, Collectibles, DisplayNameStyle, Id, Nameplate, PrimaryGuild, ProfileCollectible, ProfileEffectRef, ProfileMeta, User, UserProfile};
use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, Frame, Key, Margin, Order, Rect, RichText, ScrollArea, Sense, Stroke, Ui};
use serde_json::{json, Map, Value};
use std::collections::VecDeque;
use std::sync::Arc;

/// A change to something that can also be taken away: `None` leaves it as it
/// is, `Some(None)` removes it.
type Change<T> = Option<Option<T>>;

/// Discord's collectible item types (`items[].type` of a purchase).
const DECORATION: u64 = 0;
const EFFECT: u64 = 1;
const NAMEPLATE: u64 = 2;

/// Where the collectibles you own are listed (Discord web asks the same way).
const OWNED_PATH: &str = "/users/@me/collectibles-purchases?variants_return_style=2";

/// The tag your server tag's answer comes back under (`set_server_tag`).
const TAG_STEP: &str = "set_server_tag";

/// Discord's blurple, a theme or name colour's starting point.
const BRAND: u32 = 0x5865F2;

/// The main profile's bio placeholders: Discord shows one of them, picked
/// at random.
const BIO_PROMPTS: [&str; 10] = [
    "Describe yourself in a haiku",
    "Describe yourself like a game character",
    "Tell us a bit about you",
    "Share a fun fact about yourself",
    "Describe yourself in three emoji",
    "Your life in one sentence",
    "What's your villain origin story?",
    "Write a brief intro",
    "Your vibe — chaotic, calm, or somewhere in between?",
    "Your vibe in five words",
];

/// A picture chosen from a file.
#[derive(Clone, Debug, Default)]
pub struct Picture {
    /// The `data:` URI Discord is sent.
    data: Arc<str>,
    /// Its name in egui's image cache, which the preview draws it by.
    uri: String,
}

/// (Every pick has a name of its own: comparing names spares comparing the
/// pictures themselves.)
impl PartialEq for Picture {
    fn eq(&self, other: &Self) -> bool {
        self.uri == other.uri
    }
}

/// A collectible worn on the profile: an avatar decoration, profile effect
/// or nameplate.
#[derive(Clone, Debug, Default)]
pub struct Cosmetic {
    sku: Id,
    asset: String,
    palette: Option<String>,
}

/// (The same shop item is the same cosmetic.)
impl PartialEq for Cosmetic {
    fn eq(&self, other: &Self) -> bool {
        self.sku == other.sku
    }
}

/// A collectible you own, as a picker's tile shows it.
struct Owned {
    kind: u64,
    name: String,
    item: Cosmetic,
    /// The tile's picture: a decoration's still or an effect's thumbnail.
    picture: Option<String>,
    /// Someone wearing the nameplate, to draw it by.
    plate: Option<User>,
}

/// How the profile will look once saved. It starts as the profile is now.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Draft {
    /// The display name, or on a server the nickname.
    pub name: String,
    pub pronouns: String,
    pub bio: String,
    theme: Option<[u32; 2]>,
    /// The main profile's banner colour (`accent_color`), free without Nitro.
    accent: Option<u32>,
    style: Option<DisplayNameStyle>,
    avatar: Change<Picture>,
    banner: Change<Picture>,
    decoration: Option<Cosmetic>,
    effect: Option<Cosmetic>,
    nameplate: Option<Cosmetic>,
    /// The server whose tag you wear.
    tag: Option<Id>,
}

/// The card as it will look once the draft is saved, built again only when
/// the draft changes.
struct Preview {
    /// The draft it shows.
    draft: Draft,
    profile: UserProfile,
    banner: Option<String>,
    avatar: String,
    /// The decoration tile's picture.
    decoration: Option<String>,
    /// The effect tile's picture, and the answer it's read from until known.
    effect_thumbnail: Option<String>,
    effect_product: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tile {
    Nameplate,
    Avatar,
    Decoration,
    NameStyle,
    BannerColor,
    Theme,
    Banner,
    Effect,
}

/// One request of a save.
#[derive(Clone, Debug, PartialEq)]
enum Step {
    /// `PATCH` `path` with `body`, answered under `tag`.
    Patch { tag: &'static str, path: String, body: Value },
    /// Wear this server's tag (or none).
    Tag(Option<Id>),
}

impl Step {
    fn tag(&self) -> &'static str {
        match self {
            Step::Patch { tag, .. } => tag,
            Step::Tag(_) => TAG_STEP,
        }
    }
}

/// The page's state, kept until it's saved or reset.
#[derive(Default)]
pub struct ProfileEditor {
    /// The server whose profile is being edited (`None`: Main Profile).
    pub guild: Option<Id>,
    /// Whose draft this is: (you, server), once its profile has arrived.
    key: Option<(Id, Option<Id>)>,
    pub draft: Draft,
    original: Draft,
    preview: Option<Preview>,
    /// The pass the page was last drawn in: shown again after a while, it
    /// reads the profile afresh.
    drawn: u64,
    /// The open tile's popup: which, where, and the pass it opened in.
    picker: Option<(Tile, egui::Pos2, u64)>,
    /// A picture being framed before it becomes the avatar or banner.
    crop: Option<Crop>,
    /// Which of [`BIO_PROMPTS`] the bio box shows.
    prompt: usize,
    /// The collectibles you own, read once per opening of Settings.
    owned: Option<Result<Vec<Owned>, String>>,
    /// The pictures put in egui's image cache for the preview.
    pictures: Vec<String>,
    /// A save under way: what's left to send, the request waiting for its
    /// answer (and whether a captcha was solved for it), and whether one failed.
    steps: VecDeque<Step>,
    sending: Option<Step>,
    solved: bool,
    failed: bool,
}

impl ProfileEditor {
    pub fn popup_open(&self) -> bool {
        self.picker.is_some() || self.crop.is_some()
    }

    /// Settings closed: the popup goes, and the collectibles are read again
    /// next time.
    pub fn closed(&mut self) {
        self.picker = None;
        self.crop = None;
        self.owned = None;
    }

    /// Whether a save is waiting for the answer to `tag`.
    pub fn waits_for(&self, tag: &str) -> bool {
        self.sending.as_ref().is_some_and(|s| s.tag() == tag)
    }

    fn unsaved(&self) -> bool {
        self.key.is_some() && (self.draft != self.original || self.sending.is_some())
    }

    /// The bio box's placeholder (in English).
    pub fn bio_hint(&self) -> &'static str {
        match self.guild {
            Some(_) => "Tell this server a bit about yourself",
            None => BIO_PROMPTS[self.prompt % BIO_PROMPTS.len()],
        }
    }
}

/// The text box the bio is typed in.
pub fn bio_id() -> egui::Id {
    egui::Id::new("profile_editor_bio")
}

pub const BIO_LIMIT: usize = 190;

/// The requests that save what differs between `was` and `now`, in the order
/// Discord web sends them. `worn` is what the profile wears now: an effect is
/// saved as the whole list with the new effect in place of the old.
fn save_steps(guild: Option<Id>, was: &Draft, now: &Draft, worn: &[ProfileCollectible]) -> VecDeque<Step> {
    let (mut user, mut profile) = (Map::new(), Map::new());
    let sku = |c: &Option<Cosmetic>| json!(c.as_ref().map(|c| c.sku.to_string()));
    // (Names and bios are sent trimmed, as Discord's boxes keep them.)
    if now.name.trim() != was.name.trim() {
        user.insert(if guild.is_some() { "nick" } else { "global_name" }.into(), json!(now.name.trim()));
    }
    if let Some(p) = &now.avatar {
        user.insert("avatar".into(), json!(p.as_ref().map(|p| &*p.data)));
    }
    if now.decoration != was.decoration {
        user.insert("avatar_decoration_sku_id".into(), sku(&now.decoration));
    }
    if guild.is_none() && now.nameplate != was.nameplate {
        user.insert("nameplate_sku_id".into(), sku(&now.nameplate));
    }
    if now.style != was.style {
        let s = now.style.as_ref();
        user.insert("display_name_font_id".into(), json!(s.map(|s| s.font_id)));
        user.insert("display_name_effect_id".into(), json!(s.map(|s| s.effect_id)));
        user.insert("display_name_colors".into(), json!(s.map(|s| &s.colors)));
    }
    if let Some(p) = &now.banner {
        profile.insert("banner".into(), json!(p.as_ref().map(|p| &*p.data)));
    }
    if now.bio.trim() != was.bio.trim() {
        profile.insert("bio".into(), json!(now.bio.trim()));
    }
    if now.pronouns != was.pronouns {
        profile.insert("pronouns".into(), json!(now.pronouns));
    }
    if guild.is_none() && now.accent != was.accent {
        profile.insert("accent_color".into(), json!(now.accent));
    }
    if now.theme != was.theme {
        // (A server's theme goes back to your main one as [null, null].)
        let colours = match (now.theme, guild) {
            (Some(c), _) => json!(c),
            (None, Some(_)) => json!([null, null]),
            (None, None) => Value::Null,
        };
        profile.insert("theme_colors".into(), colours);
    }
    if now.effect != was.effect {
        let mut ids: Vec<String> = worn.iter().filter(|c| u64::from(c.kind) != EFFECT).map(|c| c.sku_id.to_string()).collect();
        ids.extend(now.effect.as_ref().map(|c| c.sku.to_string()));
        profile.insert("collectibles_sku_ids".into(), json!(ids));
    }
    let (user_path, profile_path) = match guild {
        Some(g) => (format!("/guilds/{g}/members/@me"), format!("/guilds/{g}/profile/@me")),
        None => ("/users/@me".to_string(), "/users/@me/profile".to_string()),
    };
    let mut steps: VecDeque<Step> = [("pe:user", user_path, user), ("pe:profile", profile_path, profile)]
        .into_iter()
        .filter(|(_, _, body)| !body.is_empty())
        .map(|(tag, path, body)| Step::Patch { tag, path, body: Value::Object(body) })
        .collect();
    if now.tag != was.tag {
        steps.push_back(Step::Tag(now.tag));
    }
    steps
}

/// `PUT /users/@me/clan`'s body: wear `guild`'s tag, or none.
pub(super) fn server_tag_body(guild: Option<Id>) -> Value {
    match guild {
        Some(g) => json!({ "identity_guild_id": g.to_string(), "identity_enabled": true }),
        None => json!({ "identity_guild_id": Value::Null, "identity_enabled": false }),
    }
}

/// The captcha to show for a refused save, if Discord asked for one and it
/// hasn't been solved for this request already.
fn captcha_for(error: &str, solved: bool) -> Option<Challenge> {
    Challenge::from_error(error).filter(|_| !solved)
}

/// The collectibles in `GET /users/@me/collectibles-purchases` that haven't
/// run out. Bundles and colour variants count as the things in them.
fn owned(purchases: &Value, now: chrono::DateTime<chrono::Utc>) -> Vec<Owned> {
    fn add(product: &Value, out: &mut Vec<Owned>) {
        for variant in product["variants"].as_array().into_iter().flatten() {
            add(variant, out);
        }
        for item in product["items"].as_array().into_iter().flatten() {
            let (Some(kind), Some(sku)) = (item["type"].as_u64(), Id::from_value(&item["sku_id"])) else { continue };
            if out.iter().any(|o| o.item.sku == sku) {
                continue;
            }
            let string = |key: &str| item[key].as_str().filter(|s| !s.is_empty()).map(str::to_string);
            let cosmetic = Cosmetic { sku, asset: string("asset").unwrap_or_default(), palette: string("palette") };
            let (picture, plate) = match kind {
                DECORATION => (super::decoration_uri(&User { avatar_decoration_data: Some(AvatarDecoration { asset: cosmetic.asset.clone(), sku_id: Some(sku) }), ..Default::default() }, false), None),
                EFFECT => (string("thumbnailPreviewSrc"), None),
                NAMEPLATE => (None, Some(wearing(&cosmetic))),
                _ => (None, None),
            };
            out.push(Owned { kind, name: product["name"].as_str().unwrap_or_default().to_string(), item: cosmetic, picture, plate });
        }
    }
    let mut out = Vec::new();
    for product in purchases.as_array().into_iter().flatten() {
        let ran_out = product["expires_at"].as_str().and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok()).is_some_and(|at| at < now);
        if !ran_out {
            add(product, &mut out);
        }
    }
    out
}

/// A nameplate as a user's collectibles carry it.
fn plate_of(c: &Cosmetic) -> Nameplate {
    Nameplate { asset: c.asset.clone(), palette: c.palette.clone(), label: None, sku_id: Some(c.sku) }
}

/// Someone wearing nameplate `c` (what the nameplate painter draws from).
fn wearing(c: &Cosmetic) -> User {
    User { collectibles: Some(Collectibles { nameplate: Some(plate_of(c)) }), ..Default::default() }
}

/// What your profile (or your profile in `guild`) says now.
fn current(me: &User, nick: Option<String>, profile: &UserProfile, guild: Option<Id>) -> Draft {
    let meta: Option<&ProfileMeta> = if guild.is_some() { profile.guild_member_profile.as_ref() } else { profile.user_profile.as_ref() };
    let member = profile.guild_member.as_ref().filter(|_| guild.is_some());
    let decoration = if guild.is_some() { member.and_then(|m| m.avatar_decoration_data.as_ref()) } else { me.avatar_decoration_data.as_ref() };
    Draft {
        name: match guild {
            Some(_) => nick.unwrap_or_default(),
            None => me.global_name.clone().unwrap_or_default(),
        },
        pronouns: meta.and_then(|m| m.pronouns.clone()).unwrap_or_default(),
        bio: meta.and_then(|m| m.bio.clone()).unwrap_or_default(),
        theme: meta.and_then(|m| m.theme_colors.as_deref()).and_then(|c| Some([*c.first()?, *c.get(1)?])),
        accent: if guild.is_none() { profile.accent_color() } else { None },
        style: match guild {
            Some(_) => member.and_then(|m| m.display_name_styles.clone()),
            None => me.display_name_styles.clone().or_else(|| profile.user.display_name_styles.clone()),
        },
        avatar: None,
        banner: None,
        decoration: decoration.filter(|d| !d.asset.is_empty()).map(|d| Cosmetic { sku: d.sku_id.unwrap_or_default(), asset: d.asset.clone(), palette: None }),
        effect: meta.and_then(|m| m.profile_effect.as_ref()).map(|e| Cosmetic { sku: e.sku_id.unwrap_or(e.id), ..Default::default() }).filter(|c| c.sku.0 != 0),
        nameplate: me
            .collectibles
            .as_ref()
            .and_then(|c| c.nameplate.as_ref())
            .filter(|n| guild.is_none() && !n.asset.is_empty())
            .map(|n| Cosmetic { sku: n.sku_id.unwrap_or_default(), asset: n.asset.clone(), palette: n.palette.clone() }),
        tag: me.server_tag_guild(),
    }
}

fn extension(hash: &str) -> &'static str {
    if hash.starts_with("a_") {
        "gif"
    } else {
        "png"
    }
}

/// The profile as it will look once `d` is saved, with its banner and
/// avatar. `tag` is the server tag the draft wears.
fn preview(me: &User, profile: &UserProfile, guild: Option<Id>, d: &Draft, tag: Option<PrimaryGuild>) -> (UserProfile, Option<String>, String) {
    let mut p = profile.clone();
    let mut user = if p.user.username.is_empty() { me.clone() } else { std::mem::take(&mut p.user) };
    user.primary_guild = tag.clone();
    user.clan = tag;
    user.collectibles = me.collectibles.clone();
    user.avatar_decoration_data = match (&d.decoration, guild) {
        (Some(c), _) => Some(AvatarDecoration { asset: c.asset.clone(), sku_id: Some(c.sku) }),
        // (A server without its own wears your main one.)
        (None, Some(_)) => me.avatar_decoration_data.clone(),
        (None, None) => None,
    };
    if guild.is_none() {
        user.collectibles = Some(Collectibles { nameplate: d.nameplate.as_ref().map(plate_of) });
    }
    let name = (!d.name.trim().is_empty()).then(|| d.name.trim().to_string());
    match guild {
        Some(_) => {
            let m = p.guild_member.get_or_insert_with(Default::default);
            m.nick = name;
            m.display_name_styles = d.style.clone();
            user.display_name_styles = d.style.clone().or_else(|| me.display_name_styles.clone());
        }
        None => {
            user.global_name = name;
            user.display_name_styles = d.style.clone();
            // (The card falls back to the account's own bio: a cleared one
            // stays cleared.)
            user.bio = None;
        }
    }

    let banner = match &d.banner {
        Some(Some(picture)) => Some(picture.uri.clone()),
        Some(None) if guild.is_some() => profile.banner_url(),
        Some(None) => None,
        None => match (guild, profile.guild_member_profile.as_ref().and_then(|m| m.banner.as_deref())) {
            (Some(g), Some(hash)) => Some(format!("https://cdn.discordapp.com/guilds/{g}/users/{}/banners/{hash}.{}?size=600", me.id, extension(hash))),
            _ => profile.banner_url(),
        },
    };
    let avatar = match &d.avatar {
        Some(Some(picture)) => picture.uri.clone(),
        Some(None) if guild.is_none() => User { avatar: None, ..me.clone() }.avatar_or_default(160),
        Some(None) => me.avatar_animated(160),
        None => match (guild, profile.guild_member.as_ref().and_then(|m| m.avatar.as_deref())) {
            (Some(g), Some(hash)) => format!("https://cdn.discordapp.com/guilds/{g}/users/{}/avatars/{hash}.{}?size=160", me.id, extension(hash)),
            _ => me.avatar_animated(160),
        },
    };

    let meta = if guild.is_some() { &mut p.guild_member_profile } else { &mut p.user_profile }.get_or_insert_with(Default::default);
    meta.pronouns = Some(d.pronouns.clone());
    meta.bio = Some(d.bio.clone());
    meta.theme_colors = d.theme.map(|c| c.to_vec());
    if guild.is_none() {
        // (Both: the card falls back from the profile's to the account's.)
        meta.accent_color = d.accent;
        user.accent_color = d.accent;
    }
    meta.profile_effect = d.effect.as_ref().map(|c| ProfileEffectRef { id: c.sku, sku_id: Some(c.sku) });
    p.user = user;
    (p, banner, avatar)
}

/// The thumbnail in a `/collectibles-products/<sku>` answer.
fn product_thumbnail(product: &Value) -> Option<String> {
    product["items"].as_array()?.iter().find_map(|i| i["thumbnailPreviewSrc"].as_str()).map(str::to_string)
}

/// An image file chosen for the avatar or banner.
struct PickedFile {
    bytes: Vec<u8>,
    mime: &'static str,
    animated: bool,
}

/// Ask for an image file.
fn pick_file() -> Option<PickedFile> {
    let path = rfd::FileDialog::new().add_filter("Image", &["png", "jpg", "jpeg", "gif", "webp"]).pick_file()?;
    let bytes = std::fs::read(&path).ok()?;
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("png").to_ascii_lowercase();
    let mime = match ext.as_str() {
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        _ => "image/png",
    };
    let animated = match mime {
        "image/gif" => true,
        "image/webp" => image::codecs::webp::WebPDecoder::new(std::io::Cursor::new(&bytes)).is_ok_and(|d| d.has_animation()),
        _ => false,
    };
    Some(PickedFile { bytes, mime, animated })
}

/// Keep `bytes` for the preview and the save.
fn picture(ctx: &egui::Context, bytes: Vec<u8>, mime: &str) -> Picture {
    use base64::Engine;
    let data = format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(&bytes));
    // (A name of its own each time, as the image cache goes by name; none
    // that ends in ".gif", which the animation player would take.)
    let uri = format!("bytes://profile-draft/{}", ctx.cumulative_pass_nr());
    ctx.include_bytes(uri.clone(), bytes);
    Picture { data: data.into(), uri }
}

/// A still picture being framed before it's used, as in Discord's "Edit Image".
pub struct Crop {
    avatar: bool,
    /// The picture at full size, turned upright.
    image: image::DynamicImage,
    /// Whether to send it as a JPEG (a photo) rather than a PNG.
    jpeg: bool,
    /// What the dialog draws, at most 2048 px.
    texture: egui::TextureHandle,
    /// 1 just covers the frame.
    zoom: f32,
    /// How far the picture is moved from centred, in points.
    pan: egui::Vec2,
}

/// The frame's size in the dialog, in points. A banner is 17:6, Discord's 680 × 240.
fn crop_frame(avatar: bool) -> egui::Vec2 {
    if avatar {
        vec2(280.0, 280.0)
    } else {
        vec2(408.0, 144.0)
    }
}

/// The largest picture sent: Discord's avatars go up to 1024 px, banners twice 680 × 240.
fn crop_cap(avatar: bool) -> (u32, u32) {
    if avatar {
        (1024, 1024)
    } else {
        (1360, 480)
    }
}

/// How large a picture of `image` pixels is drawn in `frame` at `zoom`.
fn drawn_size(image: egui::Vec2, frame: egui::Vec2, zoom: f32) -> egui::Vec2 {
    image * (frame.x / image.x).max(frame.y / image.y) * zoom
}

/// `pan` held where the picture still covers the whole frame.
fn clamp_pan(pan: egui::Vec2, drawn: egui::Vec2, frame: egui::Vec2) -> egui::Vec2 {
    let room = ((drawn - frame) / 2.0).max(egui::Vec2::ZERO);
    pan.clamp(-room, room)
}

/// The part of the picture inside the frame, in its pixels: x, y, width, height.
fn crop_rect(image: egui::Vec2, frame: egui::Vec2, zoom: f32, pan: egui::Vec2) -> [u32; 4] {
    let drawn = drawn_size(image, frame, zoom);
    let scale = drawn.x / image.x;
    let corner = (drawn - frame) / 2.0 - clamp_pan(pan, drawn, frame);
    let w = ((frame.x / scale).round() as u32).clamp(1, image.x as u32);
    let h = ((frame.y / scale).round() as u32).clamp(1, image.y as u32);
    let x = ((corner.x / scale).round().max(0.0) as u32).min(image.x as u32 - w);
    let y = ((corner.y / scale).round().max(0.0) as u32).min(image.y as u32 - h);
    [x, y, w, h]
}

impl Crop {
    /// Opens `file` for framing, or `None` if it can't be read.
    fn open(ctx: &egui::Context, file: &PickedFile, avatar: bool) -> Option<Crop> {
        use image::ImageDecoder;
        let mut decoder = image::ImageReader::new(std::io::Cursor::new(&file.bytes)).with_guessed_format().ok()?.into_decoder().ok()?;
        let orientation = decoder.orientation().unwrap_or(image::metadata::Orientation::NoTransforms);
        let mut image = image::DynamicImage::from_decoder(decoder).ok()?;
        image.apply_orientation(orientation);
        let shown = if image.width().max(image.height()) > 2048 { image.thumbnail(2048, 2048) } else { image.clone() };
        let shown = shown.to_rgba8();
        let pixels = egui::ColorImage::from_rgba_unmultiplied([shown.width() as usize, shown.height() as usize], shown.as_raw());
        let texture = ctx.load_texture("profile-crop", pixels, egui::TextureOptions::LINEAR);
        Some(Crop { avatar, image, jpeg: file.mime == "image/jpeg", texture, zoom: 1.0, pan: egui::Vec2::ZERO })
    }

    fn size(&self) -> egui::Vec2 {
        vec2(self.image.width() as f32, self.image.height() as f32)
    }

    /// The framed part, at most [`crop_cap`], encoded as it's sent.
    fn cropped(&self) -> Option<(Vec<u8>, &'static str)> {
        let [x, y, w, h] = crop_rect(self.size(), crop_frame(self.avatar), self.zoom, self.pan);
        let mut out = self.image.crop_imm(x, y, w, h);
        let (cap_w, cap_h) = crop_cap(self.avatar);
        if w > cap_w {
            out = out.resize_exact(cap_w, cap_h, image::imageops::FilterType::Lanczos3);
        }
        let mut bytes = std::io::Cursor::new(Vec::new());
        if self.jpeg {
            out.to_rgb8().write_with_encoder(image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, 92)).ok()?;
            Some((bytes.into_inner(), "image/jpeg"))
        } else {
            out.write_to(&mut bytes, image::ImageFormat::Png).ok()?;
            Some((bytes.into_inner(), "image/png"))
        }
    }
}

/// A tile's heading, with Discord's Nitro mark on the ones that need it.
fn tile_title(ui: &mut Ui, t: &Theme, title: &str, nitro: bool) {
    ui.add_space(16.0);
    let g = ui.painter().layout_no_wrap(crate::i18n::tr(title).to_string(), crate::style::medium(14.0), t.header_primary);
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 18.0), Sense::hover());
    let w = g.size().x;
    ui.painter().galley(pos2(r.left(), r.center().y - g.size().y / 2.0), g, t.header_primary);
    if nitro {
        super::settings::nav_icon(ui, "nitro", pos2(r.left() + w + 14.0, r.center().y), t.header_primary);
    }
    ui.add_space(8.0);
}

/// A clickable tile; `tip` is shown as it is (already in the reader's language).
fn tile(ui: &mut Ui, size: egui::Vec2, tip: &str, selected: bool) -> (Rect, egui::Response) {
    let (r, resp) = ui.allocate_exact_size(size, Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tip);
    ui.painter().rect_filled(r, 8.0, overlay(if resp.hovered() { 0.16 } else { 0.08 }));
    if selected {
        ui.painter().rect_stroke(r.shrink(1.0), 7.0, Stroke::new(2.0_f32, ui.visuals().selection.stroke.color));
    }
    (r, resp)
}

/// The "+" an empty tile shows.
fn plus(ui: &Ui, t: &Theme, at: egui::Pos2) {
    ui.painter().circle_filled(at, 11.0, t.header_primary);
    ui.painter().text(at, Align2::CENTER_CENTER, icon::ADD, icon_font(12.0), t.bg_primary);
}

fn number(c: Color32) -> u32 {
    (c.r() as u32) << 16 | (c.g() as u32) << 8 | c.b() as u32
}

fn colour_picker(ui: &mut Ui, t: &Theme, label: &str, value: &mut u32) -> bool {
    ui.label(RichText::new(crate::i18n::tr(label)).size(12.0).color(t.header_secondary));
    let c = rgb(*value);
    let mut srgb = [c.r(), c.g(), c.b()];
    let id = ui.next_auto_id();
    let changed = crate::ui::color_picker::color_picker_srgb(ui, id, &mut srgb);
    if changed {
        *value = number(Color32::from_rgb(srgb[0], srgb[1], srgb[2]));
    }
    ui.add_space(8.0);
    changed
}

/// Discord's display-name fonts that are still offered (11 is gg sans).
const FONTS: &[(u32, &str)] = &[(11, "gg sans"), (3, "Sakura"), (4, "Jellybean"), (6, "Modern"), (7, "Medieval"), (8, "8Bit"), (10, "Vampyre"), (12, "Tempo"), (13, "Monkey Bars"), (14, "Mainframe"), (15, "Headbang"), (16, "Journal")];
const EFFECTS: &[(u32, &str)] = &[(1, "Solid"), (2, "Gradient"), (3, "Neon"), (4, "Toon"), (5, "Pop")];

impl LiteCord {
    /// Open User Settings → Profiles on your main profile or a server's.
    pub(super) fn open_profile_editor(&mut self, guild: Option<Id>) {
        self.settings_open = true;
        self.settings_tab = crate::app::SettingsTab::Profiles;
        self.choose_profile(guild);
    }

    /// Switch which profile is edited, unless this one has unsaved changes.
    fn choose_profile(&mut self, guild: Option<Id>) {
        if self.profile_editor.guild == guild {
            return;
        }
        if self.profile_editor.unsaved() {
            self.toast(crate::i18n::tr("Careful — you have unsaved changes!"), true);
            return;
        }
        let owned = self.profile_editor.owned.take();
        self.reset_profile_editor(ProfileEditor { guild, owned, ..Default::default() });
    }

    /// Start the page over as `fresh`, letting go of the pictures it had.
    fn reset_profile_editor(&mut self, fresh: ProfileEditor) {
        let old = std::mem::replace(&mut self.profile_editor, fresh);
        for uri in old.pictures {
            self.ctx.forget_image(&uri);
        }
    }

    /// Lets go of the pictures neither the draft nor the saved profile shows.
    fn forget_unused_pictures(&mut self) {
        let e = &mut self.profile_editor;
        let shown = |uri: &str| [&e.draft.avatar, &e.draft.banner, &e.original.avatar, &e.original.banner].iter().any(|c| matches!(c, Some(Some(p)) if p.uri == uri));
        let ctx = &self.ctx;
        e.pictures.retain(|uri| {
            let keep = shown(uri);
            if !keep {
                ctx.forget_image(uri);
            }
            keep
        });
    }

    /// Nitro itself, which banners, themes, name styles, moving pictures and
    /// server profiles need (not Nitro Basic).
    pub(super) fn full_nitro(&self) -> bool {
        self.store.me.as_ref().and_then(|u| u.premium_type) == Some(2)
    }

    /// Whether the server tag list fills in the draft (Settings → Profiles
    /// is showing) rather than changing your tag at once.
    pub(super) fn tag_picker_drafts(&self) -> bool {
        self.settings_open && self.settings_tab == crate::app::SettingsTab::Profiles
    }

    /// The server tag the draft wears (`None`: none).
    pub(super) fn drafted_tag(&self) -> Option<Id> {
        self.profile_editor.draft.tag
    }

    /// Picks `choice` as the draft's server tag.
    pub(super) fn draft_tag(&mut self, choice: Option<Id>) {
        self.profile_editor.draft.tag = choice;
    }

    pub(super) fn profiles_tab(&mut self, ui: &mut Ui, t: &Theme) {
        super::settings::heading(ui, t, "Profiles");
        let Some(me) = self.store.me_id() else {
            super::chat_placeholder::text_rows(ui, 2, t.text_normal, 5);
            return;
        };
        // A server you've since left.
        if self.profile_editor.guild.is_some_and(|g| !self.store.guilds.contains_key(&g)) {
            let owned = self.profile_editor.owned.take();
            self.reset_profile_editor(ProfileEditor { owned, ..Default::default() });
        }
        let guild = self.profile_editor.guild;
        let key = (me, guild);
        // The boxes start from your profile, so wait for it: boxes filled
        // before it arrived stayed empty, and saving them erased your
        // pronouns and bio.
        match self.profiles.get(&key) {
            Some(Ok(_)) => {}
            Some(Err(e)) => {
                let text = crate::i18n::trf("Couldn't load the full profile: {error}", &[("error", e)]);
                ui.label(RichText::new(text).size(14.0).color(t.text_muted));
                return;
            }
            None => {
                self.want_profile(me, guild);
                self.profile_editor.preview = None;
                super::chat_placeholder::text_rows(ui, 2, t.text_normal, 5);
                return;
            }
        }
        // Shown again after a while (or a new profile): read it afresh, and
        // until something is changed here, follow changes made elsewhere.
        let pass = ui.ctx().cumulative_pass_nr();
        let e = &mut self.profile_editor;
        let shown_before = e.drawn + 1 >= pass;
        let fresh = e.key == Some(key) && shown_before;
        e.drawn = pass;
        if !shown_before {
            e.prompt = pass as usize;
        }
        if !fresh {
            e.preview = None;
            if e.key != Some(key) || !e.unsaved() {
                let now = self.current_draft(key);
                let e = &mut self.profile_editor;
                e.key = Some(key);
                e.draft = now.clone();
                e.original = now;
                self.forget_unused_pictures();
            }
        }
        if self.profile_editor.preview.as_ref().is_none_or(|p| p.draft != self.profile_editor.draft) {
            self.build_preview(key);
        }
        let Some(mut shown) = self.profile_editor.preview.take() else { return };
        // The effect's thumbnail, once its product has arrived.
        if let Some(Some(Ok(product))) = shown.effect_product.as_ref().map(|k| self.api_results.get(k)) {
            shown.effect_thumbnail = product_thumbnail(product);
            shown.effect_product = None;
        }

        const SIDE: f32 = 232.0;
        const GAP: f32 = 24.0;
        let card_w = (ui.available_width() - SIDE - GAP).clamp(300.0, 400.0);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let switched = ui
                .vertical(|ui| {
                    ui.set_width(SIDE);
                    self.profile_tiles(ui, t, &shown)
                })
                .inner;
            // (Not once the dropdown has moved on to another profile.)
            if !switched {
                ui.add_space(GAP);
                ui.vertical(|ui| {
                    ui.set_width(card_w);
                    self.profile_editor_card(ui, card_w, &mut shown.profile, shown.banner.as_deref(), &shown.avatar);
                });
            }
        });
        if self.profile_editor.key == Some(key) {
            self.profile_editor.preview = Some(shown);
        }

        if self.profile_editor.unsaved() {
            ui.add_space(80.0);
            let (save, reset) = super::server_settings::page_save_bar(ui, t, self.profile_editor.sending.is_some());
            if reset && self.profile_editor.sending.is_none() {
                self.profile_editor.draft = self.profile_editor.original.clone();
                self.forget_unused_pictures();
            } else if save && self.profile_editor.sending.is_none() {
                self.start_profile_save(key);
            }
        }
        self.profile_picker_ui(ui.ctx(), t);
        self.crop_ui(ui.ctx(), t);
    }

    /// The draft of how `key`'s profile is now.
    fn current_draft(&self, (me, guild): (Id, Option<Id>)) -> Draft {
        let (Some(user), Some(Ok(profile))) = (self.store.me.as_ref(), self.profiles.get(&(me, guild))) else { return Draft::default() };
        let nick = guild.and_then(|g| self.store.members.get(&(g, me))).and_then(|m| m.nick.clone()).or_else(|| profile.guild_member.as_ref().and_then(|m| m.nick.clone()));
        current(user, nick, profile, guild)
    }

    /// Builds the card the draft makes of `key`'s profile.
    fn build_preview(&mut self, (me, guild): (Id, Option<Id>)) {
        let (Some(user), Some(Ok(profile))) = (self.store.me.as_ref(), self.profiles.get(&(me, guild))) else { return };
        let draft = self.profile_editor.draft.clone();
        let tag = draft.tag.map(|g| self.primary_guild_of(g));
        let (profile, banner, avatar) = preview(user, profile, guild, &draft, tag);
        let decoration = super::decoration_uri(&profile.user, false);
        // An effect you own has its thumbnail at hand; another waits for its product.
        let effect = draft.effect.as_ref().map(|c| c.sku);
        let owned = effect.and_then(|sku| match &self.profile_editor.owned {
            Some(Ok(list)) => list.iter().find(|o| o.item.sku == sku).and_then(|o| o.picture.clone()),
            _ => None,
        });
        let (effect_thumbnail, effect_product) = match (owned, effect) {
            (Some(thumbnail), _) => (Some(thumbnail), None),
            (None, Some(sku)) => (None, Some(format!("effect:{sku}"))),
            (None, None) => (None, None),
        };
        self.profile_editor.preview = Some(Preview { draft, profile, banner, avatar, decoration, effect_thumbnail, effect_product });
    }

    /// Save: the requests go one after the other, as Discord web sends them.
    fn start_profile_save(&mut self, key: (Id, Option<Id>)) {
        let worn = self.profiles.get(&key).and_then(|r| r.as_ref().ok()).and_then(|p| if key.1.is_some() { p.guild_member_profile.as_ref() } else { p.user_profile.as_ref() }).and_then(|m| m.collectibles.clone()).unwrap_or_default();
        let e = &mut self.profile_editor;
        e.steps = save_steps(key.1, &e.original, &e.draft, &worn);
        e.failed = false;
        self.send_next_profile_step();
    }

    fn send_next_profile_step(&mut self) {
        let e = &mut self.profile_editor;
        e.solved = false;
        e.sending = e.steps.pop_front();
        match e.sending.clone() {
            Some(Step::Patch { tag, path, body }) => self.api(tag, reqwest::Method::PATCH, path, Some(body)),
            Some(Step::Tag(choice)) => self.set_server_tag(choice),
            None => self.profile_saved(),
        }
    }

    /// Every request has its answer.
    fn profile_saved(&mut self) {
        if self.profile_editor.failed {
            return;
        }
        self.toast(crate::i18n::tr("Profile saved."), false);
        // Fetched again once Discord has it, not when Save is pressed (an
        // earlier answer would hold the old pronouns and bio).
        if let Some(key) = self.profile_editor.key.take() {
            self.profiles.forget(&key);
        }
        self.profile_editor.original = self.profile_editor.draft.clone();
    }

    /// Send the challenged request again with the captcha you solved for it.
    pub(crate) fn profile_save_solved(&mut self, captcha: discord::model::CaptchaAnswer) {
        let Some(step) = self.profile_editor.sending.clone() else { return };
        self.profile_editor.solved = true;
        let tag = step.tag();
        let (method, path, body) = match step {
            Step::Patch { path, body, .. } => (reqwest::Method::PATCH, path, body),
            Step::Tag(choice) => (reqwest::Method::PUT, "/users/@me/clan".to_string(), server_tag_body(choice)),
        };
        self.api_results.remove(tag);
        self.api_pending.insert(tag.to_string());
        self.backend.send(Command::ApiSolved { tag: tag.to_string(), method, path, body, captcha });
    }

    /// You closed the captcha: that request is off, and the save goes on
    /// with the next.
    pub(crate) fn profile_save_cancelled(&mut self) {
        self.profile_editor.failed = true;
        self.send_next_profile_step();
    }

    /// The answer to the request a save is waiting for (called every frame:
    /// a save goes on after Settings is closed).
    pub(super) fn profile_save_answers(&mut self) {
        let Some(tag) = self.profile_editor.sending.as_ref().map(Step::tag) else { return };
        let solved = self.profile_editor.solved;
        // A captcha at a time: a challenge waits while another is shown.
        let challenge = match self.api_result(tag) {
            None => return,
            Some(Err(e)) => captcha_for(e, solved),
            Some(Ok(_)) => None,
        };
        if let Some(challenge) = challenge {
            if self.captcha.is_none() {
                self.api_results.remove(tag);
                log::info!("captcha: Discord wants one to save your profile");
                self.captcha = Some(CaptchaPrompt { msg: Default::default(), friend: None, friend_stranger: false, friend_name: None, server: None, profile_save: true, challenge, view: None, rect: None, error: None });
            }
            return;
        }
        let Some(result) = self.api_take(tag) else { return };
        match result {
            // (The clan's answer isn't a whole user: `set_server_tag` has
            // already shown the new tag.)
            Ok(v) if tag != TAG_STEP => {
                if let Ok(u) = serde_json::from_value::<User>(v) {
                    if !u.username.is_empty() && self.store.me_id() == Some(u.id) {
                        self.store.me = Some(u);
                    }
                }
            }
            Ok(_) => {}
            Err(e) => {
                self.profile_editor.failed = true;
                self.toast(crate::i18n::trf("Couldn't save your profile: {e}", &[("e", &e)]), true);
            }
        }
        self.send_next_profile_step();
    }

    /// The left column: which profile, then a tile for each thing about its
    /// looks. Returns true when the dropdown switched to another profile.
    fn profile_tiles(&mut self, ui: &mut Ui, t: &Theme, shown: &Preview) -> bool {
        let guild = self.profile_editor.guild;
        let mut choice = guild;
        let main = crate::i18n::tr("Main Profile");
        let name_of = |g: Id| self.store.guilds.get(&g).map(|g| g.guild.name.clone()).unwrap_or_default();
        super::select::Select::from_id_salt("profile_editor_which").width(ui.available_width()).height(320.0).selected_text(guild.map_or_else(|| main.to_string(), name_of)).show_ui(ui, |ui| {
            super::select::option_value(ui, &mut choice, None, main);
            for g in &self.store.guild_order {
                super::select::option_value(ui, &mut choice, Some(*g), name_of(*g));
            }
        });
        if choice != guild {
            self.choose_profile(choice);
            return self.profile_editor.guild != guild;
        }

        let mut open: Option<(Tile, egui::Pos2)> = None;
        let half = vec2((ui.available_width() - 8.0) / 2.0, 100.0);
        let user = &shown.profile.user;
        let server = guild.is_some();
        // (A server's nameplate isn't offered: LiteCord can't tell which it wears.)
        if !server {
            tile_title(ui, t, "Nameplate", false);
            let (r, resp) = tile(ui, vec2(ui.available_width(), 40.0), crate::i18n::tr("Change Nameplate"), false);
            super::paint_nameplate(ui, r, 8.0, user, super::Plate::MemberList, resp.hovered(), false, None);
            ui.painter().circle_filled(pos2(r.left() + 22.0, r.center().y), 12.0, overlay(0.2));
            ui.painter().rect_filled(Rect::from_min_size(pos2(r.left() + 42.0, r.center().y - 6.0), vec2(r.width() * 0.5, 12.0)), 6.0, overlay(0.2));
            if resp.clicked() {
                open = Some((Tile::Nameplate, r.left_bottom()));
            }
        }

        tile_title(ui, t, "Avatar & Decoration", server);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let (r, resp) = tile(ui, half, crate::i18n::tr("Change Avatar"), false);
            super::paint_avatar(ui, Rect::from_center_size(r.center(), vec2(72.0, 72.0)), Some(super::anim(&shown.avatar)), user.display_name());
            if resp.clicked() {
                open = Some((Tile::Avatar, r.left_bottom()));
            }
            let (r, resp) = tile(ui, half, crate::i18n::tr("Change Decoration"), false);
            match &shown.decoration {
                Some(uri) => egui::Image::new(uri.as_str()).paint_at(ui, Rect::from_center_size(r.center(), vec2(80.0, 80.0))),
                None => plus(ui, t, r.center()),
            }
            if resp.clicked() {
                open = Some((Tile::Decoration, r.left_bottom()));
            }
        });

        tile_title(ui, t, "Display Name Style", true);
        let (r, resp) = tile(ui, vec2(ui.available_width(), 42.0), crate::i18n::tr("Change Display Name Style"), false);
        let name = shown.profile.guild_member.as_ref().filter(|_| server).and_then(|m| m.nick.as_deref()).unwrap_or_else(|| user.display_name());
        super::paint_styled_name(&ui.painter_at(r.shrink(4.0)), r.center(), Align2::CENTER_CENTER, name, crate::style::medium(20.0), user, t.header_primary);
        if resp.clicked() {
            open = Some((Tile::NameStyle, r.left_bottom()));
        }

        // Free, so not part of the Nitro tiles below. (A server profile has none.)
        if !server {
            tile_title(ui, t, "Banner Color", false);
            let (r, resp) = tile(ui, vec2(ui.available_width(), 40.0), crate::i18n::tr("Banner Color"), false);
            match shown.draft.accent {
                Some(c) => {
                    ui.painter().rect_filled(r, 8.0, rgb(c));
                }
                None => plus(ui, t, r.center()),
            }
            if resp.clicked() {
                open = Some((Tile::BannerColor, r.left_bottom()));
            }
        }

        tile_title(ui, t, "Theme & Banner", true);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let (r, resp) = tile(ui, half, crate::i18n::tr("Profile Theme"), false);
            if let Some([a, b]) = shown.draft.theme {
                ui.painter().rect_filled(Rect::from_min_max(r.min, pos2(r.right(), r.center().y)), egui::Rounding { nw: 8.0, ne: 8.0, sw: 0.0, se: 0.0 }, rgb(a));
                ui.painter().rect_filled(Rect::from_min_max(pos2(r.left(), r.center().y), r.max), egui::Rounding { nw: 0.0, ne: 0.0, sw: 8.0, se: 8.0 }, rgb(b));
            }
            for y in [r.top() + 18.0, r.bottom() - 18.0] {
                ui.painter().rect_stroke(Rect::from_center_size(pos2(r.center().x, y), vec2(22.0, 22.0)), 6.0, Stroke::new(2.0_f32, Color32::WHITE));
            }
            if resp.clicked() {
                open = Some((Tile::Theme, r.left_bottom()));
            }
            let (r, resp) = tile(ui, half, crate::i18n::tr("Change Banner"), false);
            match &shown.banner {
                Some(uri) => super::paint_cover(ui, r, &super::anim(uri), egui::Rounding::same(8.0)),
                None => plus(ui, t, r.center()),
            }
            if resp.clicked() {
                open = Some((Tile::Banner, r.left_bottom()));
            }
        });

        tile_title(ui, t, "Profile Effect & Frame", server);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let (r, resp) = tile(ui, half, crate::i18n::tr("Change Effect"), false);
            match &shown.effect_thumbnail {
                Some(uri) => egui::Image::new(uri.as_str()).paint_at(ui, Rect::from_center_size(r.center(), vec2(56.0, 88.0))),
                None => plus(ui, t, r.center()),
            }
            if resp.clicked() {
                open = Some((Tile::Effect, r.left_bottom()));
            }
            // Frames are chosen on discord.com.
            let (r, resp) = tile(ui, half, crate::i18n::tr("Change Frame"), false);
            plus(ui, t, r.center());
            if resp.clicked() {
                self.open_discord(ui, "your profile frame is changed");
            }
        });

        if let Some((which, at)) = open {
            // As in Discord: a server's profile needs Nitro throughout; your
            // main one for the name style, theme and banner.
            let needs_nitro = server || matches!(which, Tile::NameStyle | Tile::Theme | Tile::Banner);
            if needs_nitro && !self.full_nitro() {
                self.toast(crate::i18n::tr("You need Nitro to change this."), true);
            } else {
                self.profile_editor.picker = Some((which, at + vec2(0.0, 4.0), ui.ctx().cumulative_pass_nr()));
            }
        }
        false
    }

    /// The popup of the tile that was clicked.
    fn profile_picker_ui(&mut self, ctx: &egui::Context, t: &Theme) {
        let Some((which, at, opened)) = self.profile_editor.picker else { return };
        let collectible = matches!(which, Tile::Decoration | Tile::Effect | Tile::Nameplate);
        // The collectibles you own: asked for once, read once.
        if collectible && self.profile_editor.owned.is_none() {
            match self.api_take("pe:owned") {
                Some(Ok(v)) => self.profile_editor.owned = Some(Ok(owned(&v, chrono::Utc::now()))),
                Some(Err(e)) => self.profile_editor.owned = Some(Err(e)),
                None => self.api_get_once("pe:owned", OWNED_PATH),
            }
        }
        let mut done = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape));
        let area = egui::Area::new(egui::Id::new("profile_editor_picker")).order(Order::Tooltip).fixed_pos(at).constrain(true).show(ctx, |ui| {
            Frame::none().fill(t.bg_floating).rounding(8.0).stroke(Stroke::new(1.0_f32, t.border_subtle)).inner_margin(Margin::same(8.0)).show(ui, |ui| {
                ui.set_width(if collectible { 328.0 } else { 232.0 });
                match which {
                    Tile::Avatar | Tile::Banner => done |= self.picture_menu(ui, t, which),
                    Tile::Theme => self.theme_menu(ui, t),
                    Tile::BannerColor => self.banner_color_menu(ui, t),
                    Tile::NameStyle => self.name_style_menu(ui, t),
                    Tile::Decoration | Tile::Effect | Tile::Nameplate => done |= self.cosmetic_menu(ui, t, which),
                }
            });
        });
        let outside = ctx.cumulative_pass_nr() > opened + 1 && super::pressed_outside(ctx, area.response.rect);
        if done || outside {
            self.profile_editor.picker = None;
        }
    }

    /// "Change Avatar" and, when there's one, "Remove Avatar" (on a server,
    /// "Reset Avatar": back to the main one); the banner's alike. Returns
    /// true once one is clicked.
    fn picture_menu(&mut self, ui: &mut Ui, t: &Theme, which: Tile) -> bool {
        let avatar = which == Tile::Avatar;
        let server = self.profile_editor.guild.is_some();
        let saved = self.saved_picture(avatar);
        let draft = &self.profile_editor.draft;
        // Something to take away: a picture just chosen, or the saved one.
        let has = match if avatar { &draft.avatar } else { &draft.banner } {
            Some(p) => p.is_some(),
            None => saved,
        };
        let (change_label, remove_label) = match (avatar, server) {
            (true, false) => ("Change Avatar", "Remove Avatar"),
            (true, true) => ("Change Avatar", "Reset Avatar"),
            (false, false) => ("Change Banner", "Remove Banner"),
            (false, true) => ("Change Banner", "Reset Banner"),
        };
        let change = super::ctx_row(ui, t, None, change_label, None, false, true).clicked();
        let remove = has && super::ctx_row(ui, t, None, remove_label, None, true, true).clicked();
        if !change && !remove {
            return false;
        }
        if !change {
            self.use_picture(avatar, None);
            return true;
        }
        let Some(file) = pick_file() else { return true };
        // Moving pictures are a Nitro perk, and used as they are: framing
        // keeps one frame.
        if file.animated {
            if self.full_nitro() {
                let p = picture(ui.ctx(), file.bytes, file.mime);
                self.use_picture(avatar, Some(p));
            } else {
                self.toast(crate::i18n::tr("You need Nitro to change this."), true);
            }
            return true;
        }
        match Crop::open(ui.ctx(), &file, avatar) {
            Some(crop) => self.profile_editor.crop = Some(crop),
            None => self.toast(crate::i18n::tr("Couldn't open that image."), true),
        }
        true
    }

    /// Makes `new` the draft's avatar (or banner); `None` takes it away.
    fn use_picture(&mut self, avatar: bool, new: Option<Picture>) {
        if let Some(p) = &new {
            self.profile_editor.pictures.push(p.uri.clone());
        }
        // (Taking away a picture just chosen, with none saved, changes nothing.)
        let value = if new.is_none() && !self.saved_picture(avatar) { None } else { Some(new) };
        let d = &mut self.profile_editor.draft;
        *if avatar { &mut d.avatar } else { &mut d.banner } = value;
        self.forget_unused_pictures();
    }

    /// The "Edit Image" dialog: drag the picture and zoom it in its frame.
    fn crop_ui(&mut self, ctx: &egui::Context, t: &Theme) {
        let Some(crop) = &mut self.profile_editor.crop else { return };
        let (mut apply, mut cancel) = (false, ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape)));
        let dim = super::guild_pages::modal_frame_on(ctx, t, "profile_crop", Order::Tooltip, 480.0, |ui| {
            Frame::none().inner_margin(Margin::same(16.0)).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 12.0;
                ui.label(RichText::new(crate::i18n::tr("Edit Image")).font(crate::style::medium(20.0)).color(t.header_primary));
                let frame = crop_frame(crop.avatar);
                let (area, resp) = ui.allocate_exact_size(vec2(ui.available_width(), frame.y + 48.0), Sense::drag());
                let resp = resp.on_hover_cursor(egui::CursorIcon::Grab);
                if resp.dragged() {
                    crop.pan += resp.drag_delta();
                }
                let scroll = if resp.hovered() { ui.input(|i| i.smooth_scroll_delta.y) } else { 0.0 };
                crop.zoom = (crop.zoom * (1.0 + scroll / 400.0)).clamp(1.0, 3.0);
                let drawn = drawn_size(crop.size(), frame, crop.zoom);
                crop.pan = clamp_pan(crop.pan, drawn, frame);
                let window = Rect::from_center_size(area.center(), frame);
                let painter = ui.painter_at(area);
                painter.rect_filled(area, 8.0, Color32::BLACK);
                let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                painter.image(crop.texture.id(), Rect::from_center_size(window.center() + crop.pan, drawn), uv, Color32::WHITE);
                // Darken what's cut away.
                let shade = Color32::from_black_alpha(160);
                if crop.avatar {
                    let reach = area.size().length();
                    painter.circle_stroke(window.center(), frame.x / 2.0 + reach / 2.0, Stroke::new(reach, shade));
                    painter.circle_stroke(window.center(), frame.x / 2.0, Stroke::new(2.0_f32, Color32::WHITE));
                } else {
                    for r in [
                        Rect::from_min_max(area.min, pos2(area.right(), window.top())),
                        Rect::from_min_max(pos2(area.left(), window.bottom()), area.max),
                        Rect::from_min_max(pos2(area.left(), window.top()), window.left_bottom()),
                        Rect::from_min_max(window.right_top(), pos2(area.right(), window.bottom())),
                    ] {
                        painter.rect_filled(r, 0.0, shade);
                    }
                    painter.rect_stroke(window, 0.0, Stroke::new(2.0_f32, Color32::WHITE));
                }
                ui.horizontal(|ui| {
                    ui.label(RichText::new("−").size(16.0).color(t.interactive_normal));
                    ui.spacing_mut().slider_width = ui.available_width() - 32.0;
                    ui.add(egui::Slider::new(&mut crop.zoom, 1.0..=3.0).show_value(false));
                    ui.label(RichText::new("+").size(16.0).color(t.interactive_normal));
                });
                ui.horizontal(|ui| {
                    if super::settings::secondary_button(ui, t, "Reset").clicked() {
                        crop.zoom = 1.0;
                        crop.pan = egui::Vec2::ZERO;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        apply = super::settings::primary_button(ui, t, "Apply").clicked();
                        cancel |= super::settings::secondary_button(ui, t, "Cancel").clicked();
                    });
                });
            });
        });
        if apply {
            let crop = self.profile_editor.crop.take();
            match crop.as_ref().and_then(Crop::cropped) {
                Some((bytes, mime)) => {
                    let avatar = crop.is_some_and(|c| c.avatar);
                    let p = picture(ctx, bytes, mime);
                    self.use_picture(avatar, Some(p));
                }
                None => self.toast(crate::i18n::tr("Couldn't open that image."), true),
            }
        } else if cancel || dim {
            self.profile_editor.crop = None;
        }
    }

    /// Whether the profile has its own avatar (or banner) saved.
    fn saved_picture(&self, avatar: bool) -> bool {
        let Some((me, guild)) = self.profile_editor.key else { return false };
        let Some(Ok(p)) = self.profiles.get(&(me, guild)) else { return false };
        match (avatar, guild) {
            (true, None) => self.store.me.as_ref().is_some_and(|m| m.avatar.is_some()),
            (true, Some(_)) => p.guild_member.as_ref().is_some_and(|m| m.avatar.is_some()),
            (false, None) => p.banner_url().is_some(),
            (false, Some(_)) => p.guild_member_profile.as_ref().is_some_and(|m| m.banner.is_some()),
        }
    }

    fn banner_color_menu(&mut self, ui: &mut Ui, t: &Theme) {
        let d = &mut self.profile_editor.draft;
        let mut colour = d.accent.unwrap_or(BRAND);
        if colour_picker(ui, t, "Banner Color", &mut colour) {
            d.accent = Some(colour);
        }
        // Back to Discord's own: the avatar's main colour.
        if d.accent.is_some() && super::settings::secondary_button(ui, t, "Reset").clicked() {
            d.accent = None;
        }
    }

    fn theme_menu(&mut self, ui: &mut Ui, t: &Theme) {
        // (Starting from the colours the card shows, your main ones on a server.)
        let shown = self.profile_editor.preview.as_ref().and_then(|p| p.profile.theme_colors());
        let server = self.profile_editor.guild.is_some();
        let d = &mut self.profile_editor.draft;
        let mut colours = d.theme.or(shown.map(|(a, b)| [a, b])).unwrap_or([BRAND, BRAND]);
        let primary = colour_picker(ui, t, "Primary", &mut colours[0]);
        let accent = colour_picker(ui, t, "Accent", &mut colours[1]);
        if primary || accent {
            d.theme = Some(colours);
        }
        // Discord offers going back to the main profile's theme on a server only.
        if server && d.theme.is_some() && super::settings::secondary_button(ui, t, "Reset Theme").clicked() {
            d.theme = None;
        }
    }

    fn name_style_menu(&mut self, ui: &mut Ui, t: &Theme) {
        let d = &mut self.profile_editor.draft;
        let was_set = d.style.is_some();
        let mut style = d.style.take().unwrap_or_else(|| DisplayNameStyle { font_id: 11, effect_id: 1, colors: vec![BRAND] });
        let mut changed = false;
        ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
            ui.label(RichText::new(crate::i18n::tr("Font")).size(12.0).color(t.header_secondary));
            ui.horizontal_wrapped(|ui| {
                for (id, name) in FONTS {
                    let family = crate::style::dns_family(*id);
                    if *id != 11 && family.is_none() {
                        continue;
                    }
                    let font = family.map_or_else(|| FontId::proportional(14.0), |f| FontId::new(14.0, f));
                    changed |= ui.selectable_value(&mut style.font_id, *id, RichText::new(*name).font(font)).changed();
                }
            });
            ui.add_space(8.0);
            ui.label(RichText::new(crate::i18n::tr("Effect")).size(12.0).color(t.header_secondary));
            ui.horizontal_wrapped(|ui| {
                for (id, name) in EFFECTS {
                    changed |= ui.selectable_value(&mut style.effect_id, *id, crate::i18n::tr(name)).changed();
                }
            });
            ui.add_space(8.0);
            // A gradient takes two colours, the others one.
            let first = style.colors.first().copied().unwrap_or(BRAND);
            style.colors.resize(if style.effect_id == 2 { 2 } else { 1 }, first);
            for colour in &mut style.colors {
                changed |= colour_picker(ui, t, "Colour", colour);
            }
        });
        let removed = (was_set || changed) && super::settings::secondary_button(ui, t, "Remove Style").clicked();
        d.style = (!removed && (was_set || changed)).then_some(style);
    }

    /// The decorations, effects or nameplates you own. Returns true once picked.
    fn cosmetic_menu(&mut self, ui: &mut Ui, t: &Theme, which: Tile) -> bool {
        let (kind, size) = match which {
            Tile::Nameplate => (NAMEPLATE, vec2(ui.available_width(), 40.0)),
            Tile::Effect => (EFFECT, vec2(76.0, 118.0)),
            _ => (DECORATION, vec2(76.0, 76.0)),
        };
        let d = &self.profile_editor.draft;
        let worn = match which {
            Tile::Nameplate => &d.nameplate,
            Tile::Effect => &d.effect,
            _ => &d.decoration,
        };
        let worn = worn.as_ref().map(|c| c.sku);
        let list = match &self.profile_editor.owned {
            Some(Ok(list)) => list,
            Some(Err(e)) => {
                ui.label(RichText::new(e.as_str()).size(13.0).color(t.text_muted));
                return false;
            }
            None => {
                super::chat_placeholder::text_rows(ui, 3, t.text_normal, 3);
                return false;
            }
        };
        let mut pick: Option<Option<Cosmetic>> = None;
        let none = crate::i18n::tr("None");
        ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                let (r, resp) = tile(ui, size, none, worn.is_none());
                ui.painter().text(r.center(), Align2::CENTER_CENTER, none, FontId::proportional(14.0), t.header_primary);
                if resp.clicked() {
                    pick = Some(None);
                }
                for o in list.iter().filter(|o| o.kind == kind) {
                    let (r, resp) = tile(ui, size, &o.name, worn == Some(o.item.sku));
                    match &o.plate {
                        Some(user) => {
                            super::paint_nameplate(ui, r, 8.0, user, super::Plate::MemberList, resp.hovered(), false, None);
                            ui.painter().text(pos2(r.left() + 10.0, r.center().y), Align2::LEFT_CENTER, &o.name, FontId::proportional(14.0), t.header_primary);
                        }
                        None => {
                            if let Some(uri) = &o.picture {
                                egui::Image::new(uri.as_str()).paint_at(ui, r.shrink(4.0));
                            }
                        }
                    }
                    if resp.clicked() {
                        pick = Some(Some(o.item.clone()));
                    }
                }
            });
            if !list.iter().any(|o| o.kind == kind) {
                ui.add_space(8.0);
                ui.label(RichText::new(crate::i18n::tr("You don't own any of these yet.")).size(13.0).color(t.text_muted));
            }
        });
        let Some(pick) = pick else { return false };
        let d = &mut self.profile_editor.draft;
        match which {
            Tile::Nameplate => d.nameplate = pick,
            Tile::Effect => d.effect = pick,
            _ => d.decoration = pick,
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cosmetic(sku: u64) -> Cosmetic {
        Cosmetic { sku: Id(sku), ..Default::default() }
    }

    fn picture(uri: &str) -> Picture {
        Picture { data: "data:image/png;base64,AA==".into(), uri: uri.into() }
    }

    fn body(step: &Step) -> &Value {
        match step {
            Step::Patch { body, .. } => body,
            Step::Tag(_) => panic!("not a PATCH"),
        }
    }

    #[test]
    fn the_banner_colour_is_saved_on_the_main_profile_only() {
        let was = Draft::default();
        let now = Draft { accent: Some(0xff0000), ..Default::default() };
        assert_eq!(body(&save_steps(None, &was, &now, &[])[0]), &json!({ "accent_color": 0xff0000 }));
        assert_eq!(body(&save_steps(None, &now, &was, &[])[0]), &json!({ "accent_color": null }));
        assert!(save_steps(Some(Id(5)), &was, &now, &[]).is_empty());
    }

    #[test]
    fn framing_covers_the_frame_and_stays_inside_the_picture() {
        let (picture, frame) = (vec2(2000.0, 1000.0), vec2(280.0, 280.0));
        // Unzoomed and centred: the middle square, the picture's full height.
        assert_eq!(crop_rect(picture, frame, 1.0, egui::Vec2::ZERO), [500, 0, 1000, 1000]);
        // Pushed as far right as it goes, and further: the left edge.
        assert_eq!(crop_rect(picture, frame, 1.0, vec2(10_000.0, 0.0)), [0, 0, 1000, 1000]);
        // Zoomed in twice: half as much of it.
        assert_eq!(crop_rect(picture, frame, 2.0, egui::Vec2::ZERO), [750, 250, 500, 500]);
        // A wide banner frame over a tall picture takes its full width.
        assert_eq!(crop_rect(vec2(600.0, 900.0), vec2(408.0, 144.0), 1.0, egui::Vec2::ZERO), [0, 344, 600, 212]);
    }

    #[test]
    fn nothing_changed_sends_nothing() {
        let was = Draft { name: "Crab".into(), bio: "hi".into(), ..Default::default() };
        assert!(save_steps(None, &was, &was.clone(), &[]).is_empty());
        // (Spaces Discord's boxes trim away change nothing either.)
        let spaced = Draft { name: "Crab ".into(), bio: " hi".into(), ..was.clone() };
        assert!(save_steps(None, &was, &spaced, &[]).is_empty());
    }

    #[test]
    fn main_profile_saves_the_account_then_the_profile() {
        let was = Draft { name: "Crab".into(), decoration: Some(cosmetic(9)), nameplate: Some(cosmetic(8)), effect: Some(cosmetic(7)), ..Default::default() };
        let now = Draft {
            name: "  ".into(),
            bio: "hello ".into(),
            pronouns: "they/them ".into(),
            theme: Some([1, 2]),
            avatar: Some(Some(picture("bytes://a"))),
            banner: Some(None),
            decoration: Some(cosmetic(10)),
            nameplate: None,
            effect: Some(cosmetic(20)),
            ..was.clone()
        };
        let worn = [ProfileCollectible { sku_id: Id(7), kind: 1 }, ProfileCollectible { sku_id: Id(30), kind: 3 }];
        let sent: Vec<Step> = save_steps(None, &was, &now, &worn).into();
        assert_eq!(sent.len(), 2);
        assert_eq!(sent[0], Step::Patch { tag: "pe:user", path: "/users/@me".into(), body: json!({ "global_name": "", "avatar": "data:image/png;base64,AA==", "avatar_decoration_sku_id": "10", "nameplate_sku_id": null }) });
        // The frame stays; the new effect takes the old one's place.
        assert_eq!(sent[1], Step::Patch { tag: "pe:profile", path: "/users/@me/profile".into(), body: json!({ "bio": "hello", "pronouns": "they/them ", "theme_colors": [1, 2], "banner": null, "collectibles_sku_ids": ["30", "20"] }) });
    }

    #[test]
    fn a_server_profile_uses_the_servers_endpoints() {
        let was = Draft { theme: Some([1, 2]), ..Default::default() };
        let now = Draft { name: "Nick".into(), pronouns: "they/them".into(), nameplate: Some(cosmetic(4)), theme: None, ..Default::default() };
        let sent: Vec<Step> = save_steps(Some(Id(5)), &was, &now, &[]).into();
        assert_eq!(sent[0], Step::Patch { tag: "pe:user", path: "/guilds/5/members/@me".into(), body: json!({ "nick": "Nick" }) });
        // (Back to the main profile's theme.)
        assert_eq!(sent[1], Step::Patch { tag: "pe:profile", path: "/guilds/5/profile/@me".into(), body: json!({ "pronouns": "they/them", "theme_colors": [null, null] }) });
    }

    #[test]
    fn a_cleared_nickname_is_sent_empty() {
        let was = Draft { name: "Nick".into(), ..Default::default() };
        let sent: Vec<Step> = save_steps(Some(Id(5)), &was, &Draft::default(), &[]).into();
        assert_eq!(body(&sent[0]), &json!({ "nick": "" }));
    }

    #[test]
    fn a_name_style_is_sent_whole_and_cleared_whole() {
        let styled = Draft { style: Some(DisplayNameStyle { font_id: 3, effect_id: 2, colors: vec![1, 2] }), ..Default::default() };
        let sent: Vec<Step> = save_steps(None, &Draft::default(), &styled, &[]).into();
        assert_eq!(sent.len(), 1);
        assert_eq!(body(&sent[0]), &json!({ "display_name_font_id": 3, "display_name_effect_id": 2, "display_name_colors": [1, 2] }));
        let cleared: Vec<Step> = save_steps(None, &styled, &Draft::default(), &[]).into();
        assert_eq!(body(&cleared[0]), &json!({ "display_name_font_id": null, "display_name_effect_id": null, "display_name_colors": null }));
    }

    #[test]
    fn a_new_server_tag_is_saved_last() {
        let was = Draft { tag: Some(Id(3)), ..Default::default() };
        let now = Draft { bio: "x".into(), tag: None, ..Default::default() };
        let sent: Vec<Step> = save_steps(None, &was, &now, &[]).into();
        assert_eq!(sent.last(), Some(&Step::Tag(None)));
        assert_eq!(server_tag_body(None), json!({ "identity_guild_id": null, "identity_enabled": false }));
        assert_eq!(server_tag_body(Some(Id(3))), json!({ "identity_guild_id": "3", "identity_enabled": true }));
    }

    #[test]
    fn owned_collectibles_include_bundles_and_variants_but_not_expired_ones() {
        let purchases = json!([
            { "name": "Bundle", "items": [{ "type": 0, "sku_id": "1", "asset": "a_one" }, { "type": 1, "sku_id": "2", "thumbnailPreviewSrc": "https://x/t.png" }] },
            { "name": "Plates", "items": [], "variants": [{ "name": "Red", "items": [{ "type": 2, "sku_id": "4", "asset": "plate", "palette": "crimson" }] }] },
            { "name": "Again", "items": [{ "type": 0, "sku_id": "1" }] },
            { "name": "Old", "expires_at": "2020-01-01T00:00:00+00:00", "items": [{ "type": 0, "sku_id": "9" }] }
        ]);
        let got = owned(&purchases, chrono::Utc::now());
        let ids: Vec<_> = got.iter().map(|o| (o.kind, o.item.sku.0)).collect();
        assert_eq!(ids, [(0, 1), (1, 2), (2, 4)]);
        assert_eq!(got[1].picture.as_deref(), Some("https://x/t.png"));
        assert_eq!(got[2].name, "Red");
        assert!(got[2].plate.as_ref().is_some_and(|u| u.nameplate_url().is_some()));
    }

    #[test]
    fn pictures_compare_by_name_and_cosmetics_by_item() {
        assert_eq!(picture("bytes://a"), Picture { data: "other".into(), ..picture("bytes://a") });
        assert_ne!(picture("bytes://a"), picture("bytes://b"));
        assert_eq!(cosmetic(1), Cosmetic { asset: "x".into(), ..cosmetic(1) });
    }

    #[test]
    fn a_challenged_save_asks_for_the_captcha_once() {
        let error = r#"Discord returned 400: {"captcha_key":["x"],"captcha_sitekey":"k","captcha_service":"hcaptcha"}"#;
        assert!(captcha_for(error, false).is_some());
        // Refused again after you solved it: an error, not another round.
        assert!(captcha_for(error, true).is_none());
        assert!(captcha_for("Discord returned 400: {}", false).is_none());
    }
}
