//! Vencord / BetterDiscord theme translator.
//!
//! Discord themes are CSS, and most of what they change is a set of CSS custom
//! properties (`--background-primary`, `--text-normal`, …). LiteCord has no
//! CSS engine, but it can read those variables, resolve `var()`, `calc()`,
//! `hsl()` and friends, and map the results onto its native palette. The
//! font a theme names is read too (`font-family`, `--font-primary`) and
//! looked up among the PC's fonts by the app. Layout rules (sizes,
//! background images) can't be translated.
//!
//! Many themes only adjust Discord's own palette (`var(--neutral-88)`,
//! `var(--opacity-8)`, `var(--background-base-lowest)`), so Discord's
//! stylesheet's colour tokens for the base theme sit under the theme's
//! variables ([`DISCORD_TOKENS`]).

use std::collections::{BTreeMap, HashMap};

pub type Rgba = [u8; 4];

/// (slot, human label, CSS variables in priority order)
pub const SLOTS: &[(&str, &str, &[&str])] = &[
    ("bg_primary", "Chat background", &["--background-primary", "--background-base-lower", "--bg-base-primary"]),
    ("bg_secondary", "Channel list", &["--background-secondary", "--background-base-lowest", "--bg-base-secondary"]),
    ("bg_secondary_alt", "User panel", &["--background-secondary-alt", "--bg-base-tertiary"]),
    ("bg_tertiary", "Server list", &["--background-tertiary", "--background-base-lowest", "--bg-base-tertiary"]),
    ("bg_floating", "Menus & popups", &["--background-floating", "--background-surface-high", "--bg-surface-overlay"]),
    ("bg_hover", "Hovered item", &["--background-modifier-hover", "--bg-mod-faint", "--interactive-background-hover", "--background-mod-subtle"]),
    ("bg_selected", "Selected item", &["--background-modifier-selected", "--bg-mod-strong", "--interactive-background-selected", "--background-mod-normal"]),
    ("bg_message_hover", "Hovered message", &["--background-message-hover", "--message-background-hover"]),
    ("bg_mentioned", "Mentioned message", &["--background-mentioned"]),
    ("input_bg", "Message box", &["--channeltextarea-background", "--input-background", "--bg-base-secondary"]),
    ("text_normal", "Text", &["--text-normal", "--text-default"]),
    ("text_muted", "Muted text", &["--text-muted"]),
    ("header_primary", "Headings", &["--header-primary", "--text-strong"]),
    ("header_secondary", "Subheadings", &["--header-secondary", "--text-subtle"]),
    ("interactive_normal", "Channel names", &["--interactive-normal", "--interactive-icon-default"]),
    ("interactive_hover", "Hovered channel", &["--interactive-hover", "--interactive-icon-hover"]),
    ("interactive_active", "Selected channel", &["--interactive-active", "--interactive-icon-active"]),
    ("interactive_muted", "Muted channel", &["--interactive-muted"]),
    ("text_link", "Links", &["--text-link"]),
    ("accent", "Accent", &["--brand-experiment", "--brand-500", "--bg-brand", "--brand-experiment-500"]),
    ("danger", "Danger", &["--status-danger", "--text-danger", "--red-400"]),
];

#[derive(Clone, Debug, Default)]
pub struct Palette(pub BTreeMap<&'static str, Rgba>);

impl Palette {
    pub fn get(&self, slot: &str) -> Option<Rgba> {
        self.0.get(slot).copied()
    }
}

#[derive(Clone, Debug)]
pub struct Mapped {
    pub slot: &'static str,
    pub label: &'static str,
    pub variable: String,
    pub color: Rgba,
}

#[derive(Clone, Debug, Default)]
pub struct Translation {
    pub palette: Palette,
    pub mapped: Vec<Mapped>,
    pub variables_found: usize,
    pub warnings: Vec<String>,
    pub fonts: Fonts,
    /// The base theme ("dark", "ash", "onyx", "light") whose Discord tokens
    /// the theme was read over.
    pub base: String,
    /// The theme's background picture (an https:// address), drawn behind
    /// see-through panels.
    pub picture: Option<String>,
}

/// URLs from `@import` rules, for the client to fetch and prepend.
pub fn extract_imports(css: &str) -> Vec<String> {
    let css = strip_comments(css);
    let mut out = Vec::new();
    for part in css.split("@import").skip(1) {
        let part = part.trim_start();
        let rest = part.strip_prefix("url(").unwrap_or(part).trim_start();
        let quote = rest.chars().next();
        let url: String = match quote {
            Some(q @ ('"' | '\'')) => rest[1..].chars().take_while(|c| *c != q).collect(),
            _ => rest.chars().take_while(|c| !matches!(c, ')' | ';' | ' ')).collect(),
        };
        // https only: a plain-http theme could be swapped by anyone on the network.
        if url.starts_with("https://") {
            out.push(url);
        }
    }
    out
}

/// Reads `css` over Discord's colour tokens for `base` ("dark", "ash",
/// "onyx" or "light"). Only variables the theme sets fill slots.
pub fn translate(css: &str, base: &str) -> Translation {
    let css = strip_comments(css);
    let own = collect_vars(&css);
    let mut vars = discord_tokens(base);
    vars.extend(own.iter().map(|(k, v)| (k.clone(), v.clone())));
    let mut t = Translation {
        variables_found: own.len(),
        fonts: collect_fonts(&css, &vars),
        base: base.to_string(),
        picture: picture(&css, &vars, &own),
        ..Default::default()
    };

    for (slot, label, candidates) in SLOTS {
        for var in *candidates {
            let Some(raw) = own.get(*var) else { continue };
            let resolved = resolve(raw, &vars, 0);
            match parse_color(&resolved) {
                Some(color) => {
                    t.palette.0.insert(slot, color);
                    t.mapped.push(Mapped { slot, label, variable: var.to_string(), color });
                    break;
                }
                // No colour meant: a picture or a reset (`none`, `inherit`).
                None if !looks_like_colour(&resolved) => {}
                None => t.warnings.push(format!("{var}: couldn't read \"{}\" as a color", raw.trim())),
            }
        }
    }
    // Then the theme's colours for Discord's page elements, for the slots its
    // variables left empty.
    for (slot, (class, color)) in class_colors(&css, &vars) {
        if t.palette.get(slot).is_none() {
            let label = SLOTS.iter().find(|(s, ..)| *s == slot).map_or(slot, |(_, label, _)| *label);
            t.palette.0.insert(slot, color);
            t.mapped.push(Mapped { slot, label, variable: format!(".{class}"), color });
        }
    }
    t
}

/// Whether a value that didn't parse was meant as a colour (and is worth a
/// warning): not a picture, gradient or CSS-wide keyword.
fn looks_like_colour(value: &str) -> bool {
    let v = value.trim().to_ascii_lowercase();
    let keyword = ["none", "inherit", "initial", "unset", "revert", "currentcolor"].contains(&v.as_str());
    !keyword && !v.contains("url(") && !v.contains("gradient(")
}

/// Discord's page elements whose background is a slot, by their class in
/// Discord's web client (read 2026-12-16): many themes (Dark+) colour these
/// directly instead of Discord's variables. Picked by how many of the
/// BetterDiscord store's themes colour each.
/// shortcut: hashed classes change when Discord rebuilds, update the table when themes move.
const CLASS_SLOTS: &[(&str, &str)] = &[
    ("chat_z_gUBg", "bg_primary"),
    ("chatContent_z_gUBg", "bg_primary"),
    ("content_z_gUBg", "bg_primary"),
    ("sidebar_pog62O", "bg_secondary"),
    ("container_pog62O", "bg_secondary"),
    ("privateChannels_u88IQl", "bg_secondary"),
    ("panels_pog62O", "bg_secondary_alt"),
    ("bg_Fd0FEH", "bg_tertiary"),
    ("guilds_pog62O", "bg_tertiary"),
    ("wrapper_5dqHTG", "bg_tertiary"),
    ("channelTextArea_z_gUBg", "input_bg"),
    ("scrollableContainer_2x8-Qn", "input_bg"),
    ("menu_M3qk4j", "bg_floating"),
    // Discord fills these with its brand colour: the theme's accent.
    ("newMessagesBar_j9Vvzj", "accent"),
    ("botTagRegular_feVUtO", "accent"),
];

/// The opaque background colours the theme gives [`CLASS_SLOTS`]' elements,
/// by slot; a later rule wins. Only rules aimed at the element itself count
/// (ancestors before it are fine): not `:hover`, `::after` or a child of it.
/// See-through colours and pictures are left out, as LiteCord's surfaces are
/// solid.
fn class_colors(css: &str, vars: &HashMap<String, String>) -> BTreeMap<&'static str, (&'static str, Rgba)> {
    let mut out = BTreeMap::new();
    each_rule(css, |selector, body| {
        // (After any `@import …;` that precedes the rule.)
        let selector = selector.rsplit(';').next().unwrap_or(selector);
        let color = declarations(body)
            .filter(|(name, _)| name.eq_ignore_ascii_case("background") || name.eq_ignore_ascii_case("background-color"))
            .last()
            .map(|(_, value)| resolve(value, vars, 0))
            .filter(|value| !value.contains("url(") && !value.contains("gradient("))
            .and_then(|value| parse_color(&value))
            .filter(|c| c[3] == 255);
        let Some(color) = color else { return };
        for part in selector.split(',') {
            let lower = part.to_ascii_lowercase();
            if lower.contains(".theme-light") && !lower.contains(".theme-dark") {
                continue;
            }
            let last = last_compound(part);
            if let Some((class, slot)) = CLASS_SLOTS.iter().find(|(class, _)| last.strip_prefix('.') == Some(*class)) {
                out.insert(*slot, (*class, color));
            }
        }
    });
    out
}

/// The element a selector picks (`.b:hover` of `.a > .b:hover`).
fn last_compound(selector: &str) -> &str {
    selector.trim().rsplit(|c: char| c.is_whitespace() || matches!(c, '>' | '+' | '~')).next().unwrap_or("")
}

/// What lies behind everything on Discord's page: a picture a theme gives
/// these is its background. (Today's classes, and for older themes those
/// from before Discord's 2024 rebuild.)
const APP_BACKGROUNDS: &[&str] = &[":root", "html", "body", "#app-mount", ".appMount_gEkNtR", ".bg_Fd0FEH", ".app__160d8", ".bg__960e4"];

/// The theme's background picture: the `url()` its last rule gives one of
/// [`APP_BACKGROUNDS`], else one in a root variable named for a background
/// (`--background-image`, `--bg-image`, …). https only.
fn picture(css: &str, vars: &HashMap<String, String>, own: &HashMap<String, String>) -> Option<String> {
    let mut found = None;
    each_rule(css, |selector, body| {
        let selector = selector.rsplit(';').next().unwrap_or(selector);
        if !selector.split(',').any(|part| APP_BACKGROUNDS.contains(&last_compound(part))) {
            return;
        }
        let url = declarations(body)
            .filter(|(name, _)| name.eq_ignore_ascii_case("background") || name.eq_ignore_ascii_case("background-image"))
            .find_map(|(_, value)| first_url(&resolve(value, vars, 0)));
        found = url.or(found.take());
    });
    found.or_else(|| {
        // (Those named for a picture first: `--background-image` before `--app-bg`.)
        let mut names: Vec<(u8, &String)> = own.keys().filter_map(|name| picture_variable(name).map(|rank| (rank, name))).collect();
        names.sort();
        names.into_iter().find_map(|(_, name)| first_url(&resolve(&own[name], vars, 0)))
    })
}

/// Whether a variable is named for the page's background picture, not
/// another one (a DM list's, a profile's, the light theme's …): 0 when it
/// says picture (`--background-image`), 1 when only background (`--app-bg`).
fn picture_variable(name: &str) -> Option<u8> {
    let n = name.to_ascii_lowercase().replace(['-', '_'], "");
    let elsewhere = ["dm", "vc", "empty", "splash", "download", "server", "popout", "profile", "home", "icon", "avatar", "banner", "light"];
    if elsewhere.iter().any(|k| n.contains(k)) {
        None
    } else if ["backgroundimage", "backgroundimg", "backgroundurl", "bgimage", "bgimg", "bgurl", "wallpaper"].iter().any(|k| n.contains(k)) {
        Some(0)
    } else if n.ends_with("background") || n.ends_with("bg") || n.contains("backgroundapp") {
        Some(1)
    } else {
        None
    }
}

/// The address in a value's first `url(…)`, if it's https.
fn first_url(value: &str) -> Option<String> {
    let start = value.find("url(")? + 4;
    let end = matching_paren(value, start)?;
    let url = value[start..end].trim().trim_matches(['"', '\'']).trim();
    url.starts_with("https://").then(|| url.to_string())
}

/// Discord's colour tokens, resolved: `<scope> <name> <value>` per line,
/// scope `*` for all base themes, else "dark", "ash", "onyx" or "light".
/// Made from Discord's web client stylesheet by the ignored test
/// `tests::discord_tokens_from_stylesheet`.
pub const DISCORD_TOKENS: &str = include_str!("discord_tokens.txt");

/// shortcut: values are resolved once, so a theme that overrides a primitive
/// (`--neutral-88-hsl`) doesn't recolour Discord's tokens built on it; keep
/// Discord's raw values instead if such themes turn up.
fn discord_tokens(base: &str) -> HashMap<String, String> {
    let mut tokens: HashMap<String, String> = DISCORD_TOKENS
        .lines()
        .filter_map(|line| {
            let mut parts = line.splitn(3, ' ');
            let (scope, name, value) = (parts.next()?, parts.next()?, parts.next()?);
            (scope == "*" || scope == base).then(|| (name.to_string(), value.to_string()))
        })
        .collect();
    // Discord's code sets this one on <html> (1 unless Accessibility lowers
    // it), so its stylesheet has none to put in the table.
    tokens.insert("--saturation-factor".into(), "1".into());
    tokens
}

/// The theme styles only Discord's Midnight theme (`.theme-midnight`), as
/// AMOLED-Cord does: it builds on Midnight's black, LiteCord's Onyx.
pub fn made_for_midnight(css: &str) -> bool {
    let (mut midnight, mut other) = (false, false);
    each_rule(&strip_comments(css), |selector, body| {
        // (After any `@import …;` that precedes the rule.)
        let selector = selector.rsplit(';').next().unwrap_or(selector);
        if is_root_like(selector) && declarations(body).any(|(name, _)| name.starts_with("--")) {
            if selector.to_ascii_lowercase().split(',').all(|s| s.contains(".theme-midnight")) {
                midnight = true;
            } else {
                other = true;
            }
        }
    });
    midnight && !other
}

fn strip_comments(css: &str) -> String {
    let mut out = String::with_capacity(css.len());
    let mut rest = css;
    while let Some(start) = rest.find("/*") {
        out.push_str(&rest[..start]);
        match rest[start + 2..].find("*/") {
            Some(end) => rest = &rest[start + 2 + end + 2..],
            None => return out,
        }
    }
    out.push_str(rest);
    out
}

fn is_root_like(selector: &str) -> bool {
    let s = selector.to_ascii_lowercase();
    let dark_or_global = [":root", "html", "body", ".theme-dark", ".theme-darker", ".theme-midnight", ".visual-refresh"]
        .iter()
        .any(|k| s.contains(k));
    let light_only = s.contains(".theme-light") && !s.contains(".theme-dark");
    dark_or_global && !light_only
}

/// Calls `f(selector, declarations)` for every innermost rule block, in
/// order (the rules inside `@media` and the like included).
fn each_rule(css: &str, mut f: impl FnMut(&str, &str)) {
    let bytes = css.as_bytes();
    let mut i = 0;
    let mut selector_start = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'{' => {
                // Find matching '}' for an innermost block (no nested '{').
                let body_start = i + 1;
                let mut j = body_start;
                while j < bytes.len() && bytes[j] != b'}' && bytes[j] != b'{' {
                    j += 1;
                }
                if j < bytes.len() && bytes[j] == b'}' {
                    f(&css[selector_start..i], &css[body_start..j]);
                    i = j + 1;
                    selector_start = i;
                    continue;
                }
                // A block containing nested blocks (@media etc): descend.
                selector_start = i + 1;
            }
            b'}' => selector_start = i + 1,
            _ => {}
        }
        i += 1;
    }
}

/// A rule's declarations: (property, value without `!important`).
fn declarations(body: &str) -> impl Iterator<Item = (&str, &str)> {
    body.split(';').filter_map(|decl| decl.split_once(':')).map(|(name, value)| (name.trim(), value.trim().trim_end_matches("!important").trim()))
}

/// Custom properties declared in root-like rule blocks. Later wins.
fn collect_vars(css: &str) -> HashMap<String, String> {
    let mut vars = HashMap::new();
    each_rule(css, |selector, body| {
        if is_root_like(selector) {
            for (name, value) in declarations(body).filter(|(name, _)| name.starts_with("--")) {
                vars.insert(name.to_string(), value.to_string());
            }
        }
    });
    vars
}

/// The fonts a theme asks for, as `font-family` lists in CSS order, before
/// anything is looked up. Empty: LiteCord's own.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Fonts {
    /// The text font.
    pub text: Vec<String>,
    /// Code blocks and `inline code` (`--font-code`).
    pub code: Vec<String>,
}

/// The theme's fonts. `* { font-family }` sets every element's font and
/// wins; then `--font-primary` (`--font-display` without it), the one
/// Discord's own rules use; a `font-family` on `html`, `body` or `:root` comes
/// last, as Discord's rules set most elements' font over it.
fn collect_fonts(css: &str, vars: &HashMap<String, String>) -> Fonts {
    let (mut every, mut root) = (None, None);
    each_rule(css, |selector, body| {
        let every_element = selector.split(',').map(str::trim).any(|s| s == "*" || s.ends_with(" *"));
        if !every_element && !is_root_like(selector) {
            return;
        }
        for (_, value) in declarations(body).filter(|(name, _)| name.eq_ignore_ascii_case("font-family")) {
            *(if every_element { &mut every } else { &mut root }) = Some(value.to_string());
        }
    });
    let var = |names: &[&str]| names.iter().find_map(|n| vars.get(*n)).cloned();
    let list = |value: Option<String>| value.map(|v| families(&resolve(&v, vars, 0))).unwrap_or_default();
    Fonts { text: list(every.or_else(|| var(&["--font-primary", "--font-display"])).or(root)), code: list(var(&["--font-code"])) }
}

/// `"Fira Sans", Arial, sans-serif` → its families, unquoted. At most 16,
/// each at most 64 bytes long (a font's name, not a paragraph).
fn families(list: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut push = |name: &str| {
        let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
        if !name.is_empty() && name.len() <= 64 && out.len() < 16 {
            out.push(name);
        }
    };
    let (mut current, mut quote) = (String::new(), None);
    for c in list.chars() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), c) => current.push(c),
            (None, '"' | '\'') => quote = Some(c),
            (None, ',') => {
                push(&current);
                current.clear();
            }
            (None, c) => current.push(c),
        }
    }
    push(&current);
    out
}

/// Index of the ')' matching the '(' just before `start`.
fn matching_paren(s: &str, start: usize) -> Option<usize> {
    let mut depth = 1;
    for (i, c) in s[start..].char_indices() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(start + i);
                }
            }
            _ => {}
        }
    }
    None
}

/// A resolved value longer than this is cut off: a theme whose variables
/// expand into each other many times over can't eat the memory.
const MAX_RESOLVED: usize = 4096;

/// Most `var()`s one value may substitute, counting those inside the
/// variables it uses: variables that fan out into each other (ten uses of the
/// next, twelve deep) would otherwise take hours while staying short.
const MAX_SUBSTITUTIONS: u32 = 2000;

/// Substitute `var(--x, fallback)` recursively. A variable that (through
/// others) refers to itself, nesting deeper than 12, or a value that needs
/// more than [`MAX_SUBSTITUTIONS`] resolves to nothing, as in a browser: a
/// theme can't make this loop or grow without end.
fn resolve(value: &str, vars: &HashMap<String, String>, depth: u8) -> String {
    let mut budget = MAX_SUBSTITUTIONS;
    resolve_in(value, vars, depth, &mut Vec::new(), &mut budget)
}

fn resolve_in<'a>(value: &str, vars: &'a HashMap<String, String>, depth: u8, stack: &mut Vec<&'a str>, budget: &mut u32) -> String {
    if depth > 12 {
        return String::new();
    }
    let mut out = value.to_string();
    while let Some(pos) = out.find("var(") {
        if out.len() > MAX_RESOLVED || *budget == 0 {
            return String::new();
        }
        *budget -= 1;
        let inner_start = pos + 4;
        let Some(end) = matching_paren(&out, inner_start) else { break };
        let inner = &out[inner_start..end];
        // Split at the first top-level comma.
        let mut level = 0;
        let mut split = None;
        for (i, c) in inner.char_indices() {
            match c {
                '(' => level += 1,
                ')' => level -= 1,
                ',' if level == 0 => {
                    split = Some(i);
                    break;
                }
                _ => {}
            }
        }
        let (name, fallback) = match split {
            Some(i) => (inner[..i].trim(), Some(inner[i + 1..].trim())),
            None => (inner.trim(), None),
        };
        let replacement = match vars.get_key_value(name) {
            Some(_) if stack.iter().any(|s| *s == name) => String::new(),
            Some((key, v)) => {
                stack.push(key.as_str());
                let r = resolve_in(v, vars, depth + 1, stack, budget);
                stack.pop();
                r
            }
            None => fallback.map(|f| resolve_in(f, vars, depth + 1, stack, budget)).unwrap_or_default(),
        };
        out.replace_range(pos..=end, &replacement);
    }
    out
}

/// Evaluate every `calc(...)` in `s` to a plain number (keeping `%`/`deg`).
fn eval_calcs(s: &str) -> String {
    let mut out = s.to_string();
    while let Some(pos) = out.find("calc(") {
        let Some(end) = matching_paren(&out, pos + 5) else { break };
        // (A `calc()` inside is plain parentheses.)
        let inner = out[pos + 5..end].replace("calc(", "(");
        let replacement = match Calc::new(&inner).eval() {
            Some((v, unit)) => format!("{v}{unit}"),
            None => inner,
        };
        out.replace_range(pos..=end, &replacement);
    }
    out
}

struct Calc<'a> {
    s: &'a [u8],
    i: usize,
    /// How many parentheses deep the parser is (it recurses per level).
    depth: u8,
}

impl<'a> Calc<'a> {
    fn new(s: &'a str) -> Self {
        Self { s: s.as_bytes(), i: 0, depth: 0 }
    }

    fn eval(mut self) -> Option<(f64, &'static str)> {
        let v = self.expr()?;
        self.ws();
        (self.i == self.s.len()).then_some(v)
    }

    fn ws(&mut self) {
        while self.i < self.s.len() && self.s[self.i].is_ascii_whitespace() {
            self.i += 1;
        }
    }

    fn expr(&mut self) -> Option<(f64, &'static str)> {
        let (mut v, mut unit) = self.term()?;
        loop {
            self.ws();
            let Some(&op) = self.s.get(self.i) else { return Some((v, unit)) };
            if op != b'+' && op != b'-' {
                return Some((v, unit));
            }
            self.i += 1;
            let (r, u) = self.term()?;
            v = if op == b'+' { v + r } else { v - r };
            if unit.is_empty() {
                unit = u;
            }
        }
    }

    fn term(&mut self) -> Option<(f64, &'static str)> {
        let (mut v, mut unit) = self.factor()?;
        loop {
            self.ws();
            let Some(&op) = self.s.get(self.i) else { return Some((v, unit)) };
            if op != b'*' && op != b'/' {
                return Some((v, unit));
            }
            self.i += 1;
            let (r, u) = self.factor()?;
            v = if op == b'*' { v * r } else if r != 0.0 { v / r } else { return None };
            if unit.is_empty() {
                unit = u;
            }
        }
    }

    fn factor(&mut self) -> Option<(f64, &'static str)> {
        self.ws();
        if self.s.get(self.i) == Some(&b'(') {
            // No real theme nests this far; a hostile one mustn't run the
            // stack out.
            if self.depth >= 32 {
                return None;
            }
            self.i += 1;
            self.depth += 1;
            let v = self.expr()?;
            self.depth -= 1;
            self.ws();
            if self.s.get(self.i) != Some(&b')') {
                return None;
            }
            self.i += 1;
            return Some(v);
        }
        let start = self.i;
        if matches!(self.s.get(self.i), Some(b'-' | b'+')) {
            self.i += 1;
        }
        while self.i < self.s.len() && (self.s[self.i].is_ascii_digit() || self.s[self.i] == b'.') {
            self.i += 1;
        }
        let num: f64 = std::str::from_utf8(&self.s[start..self.i]).ok()?.parse().ok()?;
        let unit_start = self.i;
        while self.i < self.s.len() && (self.s[self.i].is_ascii_alphabetic() || self.s[self.i] == b'%') {
            self.i += 1;
        }
        let unit = match &self.s[unit_start..self.i] {
            b"%" => "%",
            b"deg" => "deg",
            _ => "",
        };
        Some((num, unit))
    }
}

/// Parse a CSS color. Supports hex, rgb[a](), hsl[a]() (both comma and space
/// syntax, with `/ alpha`) and a few keywords.
pub fn parse_color(input: &str) -> Option<Rgba> {
    parse_color_at(input, 0)
}

/// `color-mix()` inside `color-mix()` nests no deeper than this.
const MAX_MIX_DEPTH: u8 = 6;

fn parse_color_at(input: &str, depth: u8) -> Option<Rgba> {
    // Longer than any colour is written: not worth the parsing.
    if input.len() > 1024 {
        return None;
    }
    let lower = input.trim().to_ascii_lowercase();
    // (Before `calc()`s are worked out: theirs name the origin's channels.)
    if let Some(color) = relative_color(&lower, depth) {
        return color;
    }
    let s = eval_calcs(&lower);
    let s = s.trim();

    if let Some(hex) = s.strip_prefix('#') {
        return parse_hex(hex);
    }
    if s == "transparent" {
        return Some([0, 0, 0, 0]);
    }
    let mut named = NAMED_COLORS.split_whitespace();
    while let (Some(name), Some(hex)) = (named.next(), named.next()) {
        if name == s {
            return parse_hex(hex);
        }
    }

    if let Some(rest) = s.strip_prefix("color-mix(") {
        return color_mix(rest.strip_suffix(')')?, depth);
    }

    let open = s.find('(')?;
    let func = &s[..open];
    let close = s.rfind(')')?;
    let args: Vec<&str> = s[open + 1..close]
        .split(|c: char| c == ',' || c == '/' || c.is_whitespace())
        .filter(|a| !a.is_empty())
        .collect();
    if args.len() < 3 {
        return None;
    }
    let alpha = match args.get(3) {
        Some(a) => parse_alpha(a)?,
        None => 255,
    };

    match func {
        "rgb" | "rgba" => {
            let ch = |a: &str| -> Option<u8> {
                Some(if let Some(p) = a.strip_suffix('%') {
                    (p.parse::<f64>().ok()? * 2.55).round().clamp(0.0, 255.0) as u8
                } else {
                    a.parse::<f64>().ok()?.round().clamp(0.0, 255.0) as u8
                })
            };
            Some([ch(args[0])?, ch(args[1])?, ch(args[2])?, alpha])
        }
        "hsl" | "hsla" => {
            let h = args[0]
                .trim_end_matches("deg")
                .parse::<f64>()
                .ok()?;
            let pct = |a: &str| a.trim_end_matches('%').parse::<f64>().ok().map(|v| (v / 100.0).clamp(0.0, 1.0));
            let (r, g, b) = hsl_to_rgb(h, pct(args[1])?, pct(args[2])?);
            Some([r, g, b, alpha])
        }
        "oklab" | "oklch" => {
            // A percentage of a or b, or of chroma, is of 0.4.
            let num = |a: &str, of: f64| -> Option<f64> {
                match a.strip_suffix('%') {
                    _ if a == "none" => Some(0.0),
                    Some(p) => Some(p.parse::<f64>().ok()? / 100.0 * of),
                    None => a.parse().ok(),
                }
            };
            let l = num(args[0], 1.0)?;
            let (a, b) = if func == "oklab" {
                (num(args[1], 0.4)?, num(args[2], 0.4)?)
            } else {
                let (c, h) = (num(args[1], 0.4)?, num(args[2].trim_end_matches("deg"), 1.0)?.to_radians());
                (c * h.cos(), c * h.sin())
            };
            let byte = |v: f64| (linear_to_srgb(v) * 255.0).round() as u8;
            let [r, g, b] = oklab_to_linear([l, a, b]);
            Some([byte(r), byte(g), byte(b), alpha])
        }
        _ => None,
    }
}

/// `hsl(from <colour> h s l / alpha)` and `rgb(from …)` (CSS Color 5), whose
/// channels may use the origin's (`h`, `s`, `l`, `r`, `g`, `b`, `alpha`), in
/// `calc()` too. None: not that syntax; Some(None): that syntax, unreadable.
fn relative_color(s: &str, depth: u8) -> Option<Option<Rgba>> {
    let open = s.find('(')?;
    let func = &s[..open];
    if !matches!(func, "rgb" | "rgba" | "hsl" | "hsla") {
        return None;
    }
    let body = s[open + 1..].strip_suffix(')')?.trim_start().strip_prefix("from")?;
    if !body.starts_with(char::is_whitespace) {
        return None;
    }
    Some((|| {
        // A `from` inside a `from` counts as deep as a mix inside a mix.
        if depth >= MAX_MIX_DEPTH {
            return None;
        }
        let body = body.trim_start();
        let word_end = body.find(|c: char| c.is_whitespace() || c == '(').unwrap_or(body.len());
        let origin_end = match body[word_end..].starts_with('(') {
            true => matching_paren(body, word_end + 1)? + 1,
            false => word_end,
        };
        let origin = parse_color_at(&body[..origin_end], depth + 1)?;
        let alpha = origin[3] as f64 / 255.0;
        let channels: Vec<(&str, f64)> = if func.starts_with("hsl") {
            let (h, s, l) = rgb_to_hsl(origin);
            vec![("h", h), ("s", s), ("l", l), ("alpha", alpha)]
        } else {
            vec![("r", origin[0] as f64), ("g", origin[1] as f64), ("b", origin[2] as f64), ("alpha", alpha)]
        };
        // Each word that names a channel (not a unit after a number) becomes its value.
        let rest = &body[origin_end..];
        let (mut out, mut word) = (String::new(), String::new());
        for c in rest.chars().chain(std::iter::once(' ')) {
            if c.is_ascii_alphabetic() {
                word.push(c);
                continue;
            }
            let after_number = out.ends_with(|p: char| p.is_ascii_digit() || p == '.');
            match channels.iter().find(|(name, _)| *name == word) {
                Some((_, v)) if !after_number => out += &v.to_string(),
                _ => out += &word,
            }
            word.clear();
            out.push(c);
        }
        parse_color_at(&format!("{func}({})", out.trim()), depth + 1)
    })())
}

/// (hue in degrees, saturation and lightness 0–100), as `hsl(from …)` names them.
fn rgb_to_hsl([r, g, b, _]: Rgba) -> (f64, f64, f64) {
    let (r, g, b) = (r as f64 / 255.0, g as f64 / 255.0, b as f64 / 255.0);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let (l, d) = ((max + min) / 2.0, max - min);
    if d == 0.0 {
        return (0.0, 0.0, l * 100.0);
    }
    let s = d / (1.0 - (2.0 * l - 1.0).abs());
    let h = if max == r {
        ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    (h * 60.0, s * 100.0, l * 100.0)
}

/// CSS's named colours (`transparent` aside): name, hex.
const NAMED_COLORS: &str = "aliceblue f0f8ff antiquewhite faebd7 aqua 00ffff aquamarine 7fffd4 azure f0ffff beige f5f5dc bisque ffe4c4 \
    black 000000 blanchedalmond ffebcd blue 0000ff blueviolet 8a2be2 brown a52a2a burlywood deb887 cadetblue 5f9ea0 \
    chartreuse 7fff00 chocolate d2691e coral ff7f50 cornflowerblue 6495ed cornsilk fff8dc crimson dc143c cyan 00ffff \
    darkblue 00008b darkcyan 008b8b darkgoldenrod b8860b darkgray a9a9a9 darkgreen 006400 darkgrey a9a9a9 \
    darkkhaki bdb76b darkmagenta 8b008b darkolivegreen 556b2f darkorange ff8c00 darkorchid 9932cc darkred 8b0000 \
    darksalmon e9967a darkseagreen 8fbc8f darkslateblue 483d8b darkslategray 2f4f4f darkslategrey 2f4f4f \
    darkturquoise 00ced1 darkviolet 9400d3 deeppink ff1493 deepskyblue 00bfff dimgray 696969 dimgrey 696969 \
    dodgerblue 1e90ff firebrick b22222 floralwhite fffaf0 forestgreen 228b22 fuchsia ff00ff gainsboro dcdcdc \
    ghostwhite f8f8ff gold ffd700 goldenrod daa520 gray 808080 green 008000 greenyellow adff2f grey 808080 \
    honeydew f0fff0 hotpink ff69b4 indianred cd5c5c indigo 4b0082 ivory fffff0 khaki f0e68c lavender e6e6fa \
    lavenderblush fff0f5 lawngreen 7cfc00 lemonchiffon fffacd lightblue add8e6 lightcoral f08080 lightcyan e0ffff \
    lightgoldenrodyellow fafad2 lightgray d3d3d3 lightgreen 90ee90 lightgrey d3d3d3 lightpink ffb6c1 \
    lightsalmon ffa07a lightseagreen 20b2aa lightskyblue 87cefa lightslategray 778899 lightslategrey 778899 \
    lightsteelblue b0c4de lightyellow ffffe0 lime 00ff00 limegreen 32cd32 linen faf0e6 magenta ff00ff maroon 800000 \
    mediumaquamarine 66cdaa mediumblue 0000cd mediumorchid ba55d3 mediumpurple 9370db mediumseagreen 3cb371 \
    mediumslateblue 7b68ee mediumspringgreen 00fa9a mediumturquoise 48d1cc mediumvioletred c71585 \
    midnightblue 191970 mintcream f5fffa mistyrose ffe4e1 moccasin ffe4b5 navajowhite ffdead navy 000080 \
    oldlace fdf5e6 olive 808000 olivedrab 6b8e23 orange ffa500 orangered ff4500 orchid da70d6 palegoldenrod eee8aa \
    palegreen 98fb98 paleturquoise afeeee palevioletred db7093 papayawhip ffefd5 peachpuff ffdab9 peru cd853f \
    pink ffc0cb plum dda0dd powderblue b0e0e6 purple 800080 rebeccapurple 663399 red ff0000 rosybrown bc8f8f \
    royalblue 4169e1 saddlebrown 8b4513 salmon fa8072 sandybrown f4a460 seagreen 2e8b57 seashell fff5ee \
    sienna a0522d silver c0c0c0 skyblue 87ceeb slateblue 6a5acd slategray 708090 slategrey 708090 snow fffafa \
    springgreen 00ff7f steelblue 4682b4 tan d2b48c teal 008080 thistle d8bfd8 tomato ff6347 turquoise 40e0d0 \
    violet ee82ee wheat f5deb3 white ffffff whitesmoke f5f5f5 yellow ffff00 yellowgreen 9acd32";

/// Split at the commas outside parentheses.
fn top_level_commas(s: &str) -> Vec<&str> {
    let (mut level, mut start, mut out) = (0i32, 0, Vec::new());
    for (i, c) in s.char_indices() {
        match c {
            '(' => level += 1,
            ')' => level -= 1,
            ',' if level == 0 => {
                out.push(&s[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(&s[start..]);
    out
}

/// One `color-mix()` colour with its optional percentage, either side of it.
fn mix_part(part: &str, depth: u8) -> Option<(Rgba, Option<f64>)> {
    // (`rgb(8, 8, 8)60%`: the percentage may follow with no space.)
    let part = part.replace(')', ") ");
    let part = part.trim();
    let word = |text: &str| text.rsplit_once(char::is_whitespace).map(|(c, p)| (c.to_string(), p.to_string()));
    let leading = part.split_once(char::is_whitespace).filter(|(p, _)| p.ends_with('%'));
    let (color, pct) = match (word(part), leading) {
        (Some((c, p)), _) if p.ends_with('%') && !c.trim().is_empty() => (c, Some(p)),
        (_, Some((p, c))) => (c.to_string(), Some(p.to_string())),
        _ => (part.to_string(), None),
    };
    let pct = match pct {
        Some(p) => Some(eval_calcs(&p).trim_end_matches('%').parse::<f64>().ok()?),
        None => None,
    };
    Some((parse_color_at(&color, depth + 1)?, pct))
}

/// `color-mix(in <space>, a [p%], b [p%])` (CSS Color 5): the two colours
/// mixed in that space with their alpha premultiplied. sRGB, linear sRGB and
/// Oklab are exact; the others (lab, lch, hsl, …) are mixed in Oklab, which
/// comes out close for the small shifts themes make.
fn color_mix(args: &str, depth: u8) -> Option<Rgba> {
    if depth >= MAX_MIX_DEPTH {
        return None;
    }
    let parts = top_level_commas(args);
    let [space, a, b] = parts.as_slice() else { return None };
    let space = space.trim().strip_prefix("in")?.trim();
    let linear = space.starts_with("srgb-linear");
    let plain_srgb = space.starts_with("srgb") && !linear;
    let ((ca, pa), (cb, pb)) = (mix_part(a, depth)?, mix_part(b, depth)?);
    let (mut wa, mut wb) = match (pa, pb) {
        (None, None) => (50.0, 50.0),
        (Some(p), None) => (p, 100.0 - p),
        (None, Some(p)) => (100.0 - p, p),
        (Some(x), Some(y)) => (x, y),
    };
    let sum = wa + wb;
    if wa < 0.0 || wb < 0.0 || sum <= 0.0 {
        return None;
    }
    // Percentages that don't add up to 100 scale, and under 100 thin the alpha.
    let alpha_scale = (sum / 100.0).min(1.0);
    (wa, wb) = (wa / sum, wb / sum);
    let (aa, ab) = (ca[3] as f64 / 255.0, cb[3] as f64 / 255.0);
    let alpha = (aa * wa + ab * wb) * alpha_scale;
    let to_space = |c: Rgba| -> [f64; 3] {
        let lin = [srgb_to_linear(c[0]), srgb_to_linear(c[1]), srgb_to_linear(c[2])];
        if plain_srgb {
            [c[0] as f64 / 255.0, c[1] as f64 / 255.0, c[2] as f64 / 255.0]
        } else if linear {
            lin
        } else {
            linear_to_oklab(lin)
        }
    };
    let (va, vb) = (to_space(ca), to_space(cb));
    let mixed: [f64; 3] = std::array::from_fn(|i| {
        let premultiplied = va[i] * aa * wa + vb[i] * ab * wb;
        if alpha > 0.0 { premultiplied / (aa * wa + ab * wb).max(f64::MIN_POSITIVE) } else { 0.0 }
    });
    let srgb: [f64; 3] = if plain_srgb {
        mixed
    } else if linear {
        mixed.map(linear_to_srgb)
    } else {
        oklab_to_linear(mixed).map(linear_to_srgb)
    };
    let byte = |v: f64| (v * 255.0).round().clamp(0.0, 255.0) as u8;
    Some([byte(srgb[0]), byte(srgb[1]), byte(srgb[2]), byte(alpha)])
}

fn srgb_to_linear(v: u8) -> f64 {
    let v = v as f64 / 255.0;
    if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}

fn linear_to_srgb(v: f64) -> f64 {
    let v = v.clamp(0.0, 1.0);
    if v <= 0.0031308 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }
}

fn linear_to_oklab([r, g, b]: [f64; 3]) -> [f64; 3] {
    let l = (0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b).cbrt();
    let m = (0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b).cbrt();
    let s = (0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b).cbrt();
    [0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s, 1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s, 0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s]
}

fn oklab_to_linear([l, a, b]: [f64; 3]) -> [f64; 3] {
    let l_ = (l + 0.3963377774 * a + 0.2158037573 * b).powi(3);
    let m_ = (l - 0.1055613458 * a - 0.0638541728 * b).powi(3);
    let s_ = (l - 0.0894841775 * a - 1.2914855480 * b).powi(3);
    [4.0767416621 * l_ - 3.3077115913 * m_ + 0.2309699292 * s_, -1.2684380046 * l_ + 2.6097574011 * m_ - 0.3413193965 * s_, -0.0041960863 * l_ - 0.7034186147 * m_ + 1.7076147010 * s_]
}

fn parse_alpha(a: &str) -> Option<u8> {
    let v = match a.strip_suffix('%') {
        Some(p) => p.parse::<f64>().ok()? / 100.0,
        None => a.parse::<f64>().ok()?,
    };
    Some((v.clamp(0.0, 1.0) * 255.0).round() as u8)
}

fn parse_hex(hex: &str) -> Option<Rgba> {
    let digit = |i: usize| u8::from_str_radix(&hex[i..i + 1], 16).ok().map(|d| d * 17);
    let pair = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
    match hex.len() {
        3 => Some([digit(0)?, digit(1)?, digit(2)?, 255]),
        4 => Some([digit(0)?, digit(1)?, digit(2)?, digit(3)?]),
        6 => Some([pair(0)?, pair(2)?, pair(4)?, 255]),
        8 => Some([pair(0)?, pair(2)?, pair(4)?, pair(6)?]),
        _ => None,
    }
}

fn hsl_to_rgb(h: f64, s: f64, l: f64) -> (u8, u8, u8) {
    let h = h.rem_euclid(360.0) / 360.0;
    if s == 0.0 {
        let v = (l * 255.0).round() as u8;
        return (v, v, v);
    }
    let q = if l < 0.5 { l * (1.0 + s) } else { l + s - l * s };
    let p = 2.0 * l - q;
    let hue = |mut t: f64| {
        if t < 0.0 {
            t += 1.0;
        }
        if t > 1.0 {
            t -= 1.0;
        }
        if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 0.5 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        }
    };
    let c = |v: f64| (v * 255.0).round().clamp(0.0, 255.0) as u8;
    (c(hue(h + 1.0 / 3.0)), c(hue(h)), c(hue(h - 1.0 / 3.0)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors() {
        assert_eq!(parse_color("#fff"), Some([255, 255, 255, 255]));
        assert_eq!(parse_color("#11223380"), Some([0x11, 0x22, 0x33, 0x80]));
        assert_eq!(parse_color("rgba(10, 20, 30, 0.5)"), Some([10, 20, 30, 128]));
        assert_eq!(parse_color("rgb(10 20 30 / 50%)"), Some([10, 20, 30, 128]));
        assert_eq!(parse_color("hsl(0, 100%, 50%)"), Some([255, 0, 0, 255]));
        assert_eq!(parse_color("hsl(220 calc(1*7.7%) 22.9% / 1)"), Some([54, 57, 63, 255]));
    }

    #[test]
    fn color_mix_blends_in_its_space() {
        let near = |got: Option<Rgba>, want: Rgba| got.is_some_and(|g| g.iter().zip(want).all(|(a, b)| a.abs_diff(b) <= 1));
        assert!(near(parse_color("color-mix(in srgb, #f00, #00f)"), [128, 0, 128, 255]));
        assert!(near(parse_color("color-mix(in srgb, white 25%, black)"), [64, 64, 64, 255]));
        assert!(near(parse_color("color-mix(in oklab, black, white)"), [99, 99, 99, 255]));
        assert!(near(parse_color("color-mix(in oklab,\n  #123456 100%,\n  #000 0%\n)"), [0x12, 0x34, 0x56, 255]));
        // Percentages under 100 thin the alpha; a missing colour is no colour.
        assert!(near(parse_color("color-mix(in srgb, #fff 30%, #fff 30%)"), [255, 255, 255, 153]));
        assert_eq!(parse_color("color-mix(in oklab, 100%, #000 0%)"), None);
        assert_eq!(parse_color("color-mix(in srgb, #f00, #00f, #0f0)"), None);
    }

    #[test]
    fn variables_feed_color_mix() {
        let t = translate(":root { --base: #204060; --background-primary: color-mix(in srgb, var(--base) 100%, var(--missing, #000) var(--amount, 0%)); }", "dark");
        assert_eq!(t.palette.get("bg_primary"), Some([0x20, 0x40, 0x60, 255]));
    }

    #[test]
    fn hostile_values_are_given_up_on() {
        // Variables that fan out while staying empty: 10^12 substitutions
        // without the budget.
        let mut vars: HashMap<String, String> =
            (0..12).map(|i| (format!("--e{i}"), format!("var(--e{}) ", i + 1).repeat(10).trim().to_string())).collect();
        vars.insert("--e12".into(), String::new());
        let started = std::time::Instant::now();
        assert_eq!(resolve("var(--e0)", &vars, 0).trim(), "");
        assert!(started.elapsed() < std::time::Duration::from_secs(2));
        // Parentheses nested past what the stack would hold.
        let deep = format!("calc({}1{})", "(".repeat(200), ")".repeat(200));
        assert_eq!(parse_color(&deep), None);
        assert_eq!(Calc::new(&format!("{}1{}", "(".repeat(100), ")".repeat(100))).eval(), None);
        assert_eq!(parse_color(&format!("calc({}1{})", "(".repeat(100_000), ")".repeat(100_000))), None);
    }

    #[test]
    fn self_referring_and_exploding_variables_resolve_quickly() {
        let vars: HashMap<String, String> = [
            ("--loop", "var(--loop)"),
            ("--a", "var(--b)"),
            ("--b", "var(--a) red"),
            ("--x0", "var(--x1) var(--x1) var(--x1) var(--x1)"),
            ("--x1", "var(--x2) var(--x2) var(--x2) var(--x2)"),
            ("--x2", "var(--x3) var(--x3) var(--x3) var(--x3)"),
            ("--x3", "var(--x4) var(--x4) var(--x4) var(--x4)"),
            ("--x4", "var(--x5) var(--x5) var(--x5) var(--x5)"),
            ("--x5", "var(--x6) var(--x6) var(--x6) var(--x6)"),
            ("--x6", "#123456"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
        let started = std::time::Instant::now();
        assert_eq!(resolve("var(--loop)", &vars, 0), "");
        assert_eq!(resolve("var(--a)", &vars, 0).trim(), "red");
        assert!(resolve("var(--x0)", &vars, 0).len() <= MAX_RESOLVED + 64);
        assert_eq!(resolve("var(--missing, blue)", &vars, 0), "blue");
        assert!(started.elapsed() < std::time::Duration::from_secs(1));
        // The one-liner from the audit no longer hangs.
        let t = translate(":root{--background-primary: var(--background-primary)}", "dark");
        assert!(t.variables_found >= 1);
        assert!(extract_imports("@import url('http://evil.example/x.css');").is_empty());
    }

    #[test]
    fn translates_vencord_style_theme() {
        let css = r#"
            @import url("https://example.com/base.css");
            /* comment { --background-primary: red; } */
            :root { --saturation-factor: 1; --primary-630-hsl: 220 calc(var(--saturation-factor, 1)*7.7%) 22.9%; }
            .theme-dark {
                --background-primary: hsl(var(--primary-630-hsl) / 1) !important;
                --text-normal: #e0e0e0;
                --brand-experiment: var(--my-accent, #ff00ff);
            }
            .theme-light { --background-secondary: #ffffff; }
            @media (min-width: 10px) { :root { --background-tertiary: rgb(1,2,3); } }
        "#;
        assert_eq!(extract_imports(css), vec!["https://example.com/base.css"]);
        let t = translate(css, "dark");
        assert_eq!(t.palette.get("bg_primary"), Some([54, 57, 63, 255]));
        assert_eq!(t.palette.get("text_normal"), Some([0xe0, 0xe0, 0xe0, 255]));
        assert_eq!(t.palette.get("accent"), Some([255, 0, 255, 255]));
        assert_eq!(t.palette.get("bg_tertiary"), Some([1, 2, 3, 255]));
        assert_eq!(t.palette.get("bg_secondary"), None, "light-only rules are ignored");
        assert_eq!(t.fonts, Fonts::default(), "no font named");
    }

    #[test]
    fn reads_the_font_a_theme_names() {
        let list = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        // The QuickCSS of issue #45.
        let t = translate(r#"* { font-family: "FreeSerif", Helvetica, Arial, sans-serif; }"#, "dark");
        assert_eq!(t.fonts.text, list(&["FreeSerif", "Helvetica", "Arial", "sans-serif"]));
        // Discord's own variables, through var() and with !important.
        let t = translate(":root { --my-font: 'Fira Sans'; --font-primary: var(--my-font), sans-serif !important; --font-code: Consolas; }", "dark");
        assert_eq!((t.fonts.text, t.fonts.code), (list(&["Fira Sans", "sans-serif"]), list(&["Consolas"])));
        // `*` wins over --font-primary, which wins over body; later wins.
        let t = translate("body { font-family: A; } :root { --font-primary: B; } * { font-family: C; } * { font-family: D; }", "dark");
        assert_eq!(t.fonts.text, list(&["D"]));
        let t = translate("body { font-family: A; } .theme-light { --font-primary: B; }", "dark");
        assert_eq!(t.fonts.text, list(&["A"]));
        // Rules for other elements don't set LiteCord's font.
        assert!(translate(".message { font-family: A; } h1 { font-family: B }", "dark").fonts.text.is_empty());
        // Names stay names: whitespace folded, the absurd dropped.
        assert_eq!(families(&format!("  Comic   Sans MS ,, {} ", "x".repeat(65))), list(&["Comic Sans MS"]));
        assert_eq!(families(&"a,".repeat(40)).len(), 16);
    }

    #[test]
    fn tweak_themes_read_discords_own_palette() {
        // AMOLED-Cord's kind: Midnight's own tokens, no colour of its own.
        let css = r#"@import url("https://example.com/a,b.css");
            .theme-midnight {
                --background-mod-subtle: var(--opacity-8) !important;
                --background-secondary-alt: var(--neutral-88) !important;
                --message-background-hover: color-mix(in oklab, var(--opacity-8) 100%,
                    hsl(var(--theme-base-color-hsl, 0 0% 0%) / 0.0784313725490196) var(--theme-base-color-amount, 0%)) !important;
            }
            .theme-midnight .container__9293f { --__header-bar-background: var(--background-base-lowest); }"#;
        assert!(made_for_midnight(css));
        let tokens = discord_tokens("onyx");
        let token = |name: &str| parse_color(&tokens[name]);
        let near = |got: Option<Rgba>, want: Option<Rgba>| got.zip(want).is_some_and(|(g, w)| g.iter().zip(w).all(|(a, b)| a.abs_diff(b) <= 1));
        let t = translate(css, "onyx");
        assert_eq!(t.palette.get("bg_hover"), token("--opacity-8"));
        assert!(t.palette.get("bg_hover").is_some_and(|c| c[3] > 0 && c[3] < 255), "a see-through overlay");
        assert!(near(t.palette.get("bg_message_hover"), token("--opacity-8")));
        assert_eq!(t.palette.get("bg_secondary_alt"), token("--neutral-88"));
        // Only what the theme sets fills slots.
        assert_eq!(t.palette.get("bg_primary"), None);
        // Midnight's surfaces are black, Dark's aren't; `-hsl` triples resolve too.
        assert_eq!(token("--background-base-lowest"), Some([0, 0, 0, 255]));
        assert_ne!(parse_color(&discord_tokens("dark")["--background-base-lowest"]), Some([0, 0, 0, 255]));
        assert_eq!(translate(":root { --text-normal: hsl(var(--black-hsl) / 1); }", "dark").palette.get("text_normal"), Some([0, 0, 0, 255]));
        // Rules for every dark theme, or for more than Midnight, aren't Midnight's.
        assert!(!made_for_midnight(".theme-dark, .theme-midnight { --a: red; }"));
        assert!(!made_for_midnight(".theme-midnight { --a: red; } :root { --b: blue; }"));
        assert!(!made_for_midnight(".theme-midnight .x { color: red; }"));
    }

    /// Writes `discord_tokens.txt` from Discord's web client stylesheet (the
    /// asset whose `:root` defines `--neutral-88`):
    /// `DISCORD_CSS=<file> cargo test -p rencord -- --ignored discord_tokens_from_stylesheet`.
    /// Colour syntax the store's themes use (2026-12-16 survey of betterdiscord.app).
    #[test]
    fn modern_colour_syntax() {
        let close = |a: Rgba, b: Rgba| a.iter().zip(b).all(|(x, y)| x.abs_diff(y) <= 1);
        let read = |css: &str| translate(&format!(":root {{ --background-primary: {css}; }}"), "dark").palette.get("bg_primary");
        // Discord's `--saturation-factor` (set by its code), `calc()` in `calc()`.
        assert_eq!(read("hsl(141, calc(72.9% * var(--saturation-factor)), 42%)"), parse_color("hsl(141, 72.9%, 42%)"));
        assert_eq!(read("hsla(320, calc(calc(1 * 1) * 50%), calc(1 * 2.5%), calc(0.8 * 100%))"), parse_color("hsla(320, 50%, 2.5%, 0.8)"));
        // Relative colours: the origin's channels, in calc() too.
        let c = read("hsl(from var(--main, #2780e6) h calc(var(--saturation-factor, 1) * s) l/alpha)").unwrap();
        assert!(close(c, [0x27, 0x80, 0xe6, 255]), "{c:?}");
        assert_eq!(parse_color("hsl(from rgba(0, 0, 0, 0.5) h s l / alpha)"), Some([0, 0, 0, 128]));
        assert_eq!(parse_color("rgb(from #102030 calc(r * 2) g b / 50%)"), Some([0x20, 0x20, 0x30, 128]));
        assert_eq!(parse_color("hsl(from nonsense h s l)"), None);
        // A `from` in a `from` many times over gives up rather than run deep.
        let deep = (0..50).fold("#fff".to_string(), |inner, _| format!("rgb(from {inner} r g b)"));
        assert_eq!(parse_color(&deep), None);
        // Oklab and Oklch.
        let grey = parse_color("oklch(19% 0 0)").unwrap();
        assert!(grey[0] == grey[1] && grey[1] == grey[2] && (17..26).contains(&grey[0]), "{grey:?}");
        assert!(close(parse_color("oklab(1 0 0)").unwrap(), [255, 255, 255, 255]));
        let purple = parse_color("oklch(0.7073 0.1808 291.18 / 50%)").unwrap();
        assert!(purple[2] > purple[0] && purple[0] > purple[1] && purple[3] == 128, "{purple:?}");
        // A mix's percentage right after its colour; named colours.
        assert_eq!(parse_color("color-mix(in oklab, rgb(80, 80, 80), rgb(8, 8, 8)60%)"), parse_color("color-mix(in oklab, rgb(80, 80, 80), rgb(8, 8, 8) 60%)"));
        assert_eq!(parse_color("Red"), Some([255, 0, 0, 255]));
        assert_eq!(parse_color("rebeccapurple"), Some([0x66, 0x33, 0x99, 255]));
        assert_eq!(parse_color("notacolour"), None);
        // No colour meant: no warning.
        let t = translate(":root { --background-primary: none; --background-secondary: url(a.png); --text-normal: inherit; }", "dark");
        assert!(t.warnings.is_empty(), "{:?}", t.warnings);
    }

    #[test]
    fn css_naming_only_fonts_sets_no_colours() {
        // LiteCord keeps Discord's colour themes (Nitro gradients) unless the
        // CSS sets a colour or picture: a QuickCSS font alone must not.
        let t = translate(r#":root { --font-primary: "JetBrains Mono"; --font-code: "JetBrains Mono"; }"#, "ash");
        assert!(t.palette.0.is_empty() && t.picture.is_none(), "{:?}", t.mapped);
        assert_eq!(t.fonts.text, vec!["JetBrains Mono".to_string()]);
    }

    #[test]
    fn background_picture() {
        let pic = |css: &str| translate(css, "dark").picture;
        // On the page's background, through a variable; the later rule wins and beats a named variable.
        assert_eq!(
            pic(":root { --pic: url('https://a/1.png'); --background-image: url(https://a/var.png); }
                 .bg_Fd0FEH { background: center / cover var(--pic); }
                 #app-mount .appMount_gEkNtR { background-image: url(\"https://a/2.png\"); }"),
            Some("https://a/2.png".into())
        );
        // Else a variable named for it: a picture name before a plain background one.
        assert_eq!(pic(":root { --app-bg: url(https://a/bg.png); --background-image: url(https://a/img.png); }"), Some("https://a/img.png".into()));
        assert_eq!(pic(":root { --main-background: url(https://a/m.png); }"), Some("https://a/m.png".into()));
        // Not the page's: a DM list's, the light theme's, a hovered element's; nor http or nothing.
        assert_eq!(pic(":root { --dms-background-image-url: url(https://a/d.png); --LightBG: url(https://a/l.png); }"), None);
        assert_eq!(pic(".bg_Fd0FEH:hover { background: url(https://a/h.png); } :root { --background-image: url(http://a/x.png); }"), None);
        assert_eq!(pic(":root { --background-image-url: url(''); } .bg_Fd0FEH { background: var(--background-image-url); }"), None);
        // QuickCSS comes after the theme: its `body` picture replaces the theme's (the Themes page's tip for AVIF).
        assert_eq!(
            pic(".bg_Fd0FEH { background: url(https://a/theme.avif); } :root { --bg-image: url(https://a/v.avif); }\nbody { background-image: url(https://a/mine.jpg); }"),
            Some("https://a/mine.jpg".into())
        );
    }

    #[test]
    fn themes_that_colour_discords_page_elements() {
        let css = r#"@import url("https://example.com/x.css");
            :root { --plus-bg: #212121; --plus-bg2: #302f2f; }
            .content_z_gUBg { background: var(--plus-bg); }
            .container_pog62O, .visual-refresh .sidebar_pog62O:after { background: var(--plus-bg) !important; }
            .form_z_gUBg .channelTextArea_z_gUBg { background-color: transparent; }
            .form_z_gUBg .channelTextArea_z_gUBg .scrollableContainer_2x8-Qn { max-height: 45vh; background-color: var(--plus-bg2); }
            .menu_M3qk4j:hover { background-color: red; }
            .menu_M3qk4j > div { background-color: red; }
            .bg_Fd0FEH { background: 0 0; }
            .panels_pog62O { background: rgba(0, 0, 0, .6); }
            .wrapper_5dqHTG { background: #123456 url(https://example.com/a.png); }
            .theme-light .chat_z_gUBg { background: white; }"#;
        let t = translate(css, "dark");
        let p = &t.palette;
        assert_eq!(p.get("bg_primary"), Some([0x21, 0x21, 0x21, 255]));
        assert_eq!(p.get("bg_secondary"), Some([0x21, 0x21, 0x21, 255]));
        assert_eq!(p.get("input_bg"), Some([0x30, 0x2f, 0x2f, 255]));
        // Hover, children, nothing, see-through and pictures: left alone, quietly.
        for slot in ["bg_floating", "bg_tertiary", "bg_secondary_alt"] {
            assert_eq!(p.get(slot), None, "{slot}");
        }
        assert!(t.warnings.is_empty(), "{:?}", t.warnings);
        assert!(t.mapped.iter().any(|m| m.variable == ".content_z_gUBg"));

        // The theme's variables beat its page rules.
        let t = translate(&format!("{css} :root {{ --background-primary: #ff0000; }}"), "dark");
        assert_eq!(t.palette.get("bg_primary"), Some([255, 0, 0, 255]));
        assert_eq!(t.mapped.iter().filter(|m| m.slot == "bg_primary").count(), 1);
    }

    #[test]
    #[ignore]
    fn discord_tokens_from_stylesheet() {
        /// An `-hsl` triple ("225 8% 9.804%"), used as `hsl(var(--x-hsl) / a)`.
        fn hsl_triple(s: &str) -> bool {
            let parts: Vec<&str> = s.split_whitespace().collect();
            parts.len() == 3
                && parts[0].trim_end_matches("deg").parse::<f64>().is_ok()
                && parts[1..].iter().all(|p| p.strip_suffix('%').is_some_and(|n| n.parse::<f64>().is_ok()))
        }
        let path = std::env::var("DISCORD_CSS").expect("DISCORD_CSS: the path of Discord's stylesheet");
        let css = strip_comments(&std::fs::read_to_string(path).unwrap());
        // LiteCord's base themes and Discord's classes for them.
        let bases = [("dark", ".theme-darker"), ("ash", ".theme-dark"), ("onyx", ".theme-midnight"), ("light", ".theme-light")];
        let resolved: Vec<BTreeMap<String, String>> = bases
            .iter()
            .map(|(_, class)| {
                let mut vars = HashMap::new();
                each_rule(&css, |selector, body| {
                    let selector = selector.rsplit(';').next().unwrap_or(selector);
                    if selector.split(',').map(str::trim).any(|s| s == ":root" || s == ".visual-refresh" || s == *class) {
                        vars.extend(declarations(body).filter(|(n, _)| n.starts_with("--")).map(|(n, v)| (n.to_string(), v.to_string())));
                    }
                });
                // Families themes don't recolour with: half the table's size.
                let unused = |name: &str| {
                    ["-new-", "--illo-", "--premium-tier-", "--bg-gradient-", "--chart-"].iter().any(|p| name.contains(p))
                        || name.strip_prefix("--opacity-").is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_alphabetic()) && !rest.starts_with("white") && !rest.starts_with("black"))
                };
                vars.iter()
                    .filter(|(name, _)| !unused(name))
                    .filter_map(|(name, value)| {
                        let value = eval_calcs(&resolve(value, &vars, 0)).split_whitespace().collect::<Vec<_>>().join(" ");
                        let token = match parse_color(&value) {
                            Some([r, g, b, a]) => format!("#{r:02x}{g:02x}{b:02x}{a:02x}"),
                            None if hsl_triple(&value) => value,
                            None => return None,
                        };
                        Some((name.clone(), token))
                    })
                    .collect()
            })
            .collect();
        let everywhere = |name: &String, value: &String| resolved.iter().all(|m| m.get(name) == Some(value));
        let mut out = String::from("# Discord's colour tokens (DISCORD_TOKENS in theme.rs); made by a test, don't edit.\n");
        for (name, value) in resolved[0].iter().filter(|(n, v)| everywhere(n, v)) {
            out += &format!("* {name} {value}\n");
        }
        for ((base, _), map) in bases.iter().zip(&resolved) {
            for (name, value) in map.iter().filter(|(n, v)| !everywhere(n, v)) {
                out += &format!("{base} {name} {value}\n");
            }
        }
        std::fs::write(concat!(env!("CARGO_MANIFEST_DIR"), "/src/discord_tokens.txt"), out).unwrap();
    }
}
