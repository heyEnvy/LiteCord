//! Vencord plugins that change what LiteCord draws. Like MessageSelect,
//! the client does the work (it looks each up by its `*_ID`); the plugin
//! carries the switch, the settings and the small rules below.

use crate::{Plugin, PluginMeta, SettingDef};

pub const READ_ALL_ID: &str = "ReadAllNotificationsButton";
pub const SHOW_ME_YOUR_NAME_ID: &str = "ShowMeYourName";
pub const TYPING_INDICATOR_ID: &str = "TypingIndicator";
pub const CALL_TIMER_ID: &str = "CallTimer";
pub const DOCK_ID: &str = "Dock";
pub const SPOTIFY_CONTROLLER_ID: &str = "SpotifyController";
pub const PERMISSIONS_VIEWER_ID: &str = "PermissionsViewer";
pub const USER_VOICE_SHOW_ID: &str = "UserVoiceShow";
pub const MESSAGE_CLICK_ACTIONS_ID: &str = "MessageClickActions";

fn meta(id: &'static str, description: &'static str) -> PluginMeta {
    PluginMeta { id, name: id, description, authors: &["RustCord", "MidnightKingg"], vencord_equivalent: Some(id), default_enabled: false }
}

/// Vencord's ReadAllNotificationsButton: "Read All" under Home in the server
/// list, marking every server read at once.
pub struct ReadAllNotificationsButton;

impl Plugin for ReadAllNotificationsButton {
    fn meta(&self) -> PluginMeta {
        meta(READ_ALL_ID, "Adds a \"Read All\" button under Home in the server list: it marks every server as read at once.")
    }
}

/// Vencord's ShowMeYourName: a member's username beside their nickname in chat.
pub struct ShowMeYourName;

impl Plugin for ShowMeYourName {
    fn meta(&self) -> PluginMeta {
        meta(SHOW_ME_YOUR_NAME_ID, "Shows people's usernames in chat beside (or instead of) their nicknames.")
    }

    fn settings(&self) -> Vec<SettingDef> {
        vec![SettingDef::select(
            "mode",
            "Show",
            "Which names a message's author shows.",
            "user-nick",
            &[("user-nick", "Username (Nickname)"), ("nick-user", "Nickname (Username)"), ("user", "Username only")],
        )]
    }
}

/// The name a message shows and the one in brackets after it, for `mode`
/// ("user-nick", "nick-user" or "user"). The same name twice shows once.
pub fn shown_names(mode: &str, nick: &str, username: &str) -> (String, Option<String>) {
    if username.is_empty() || nick.eq_ignore_ascii_case(username) {
        return (nick.to_string(), None);
    }
    match mode {
        "nick-user" => (nick.to_string(), Some(username.to_string())),
        "user" => (username.to_string(), None),
        _ => (username.to_string(), Some(nick.to_string())),
    }
}

/// Vencord's TypingIndicator: dots beside a channel in the list while
/// someone types in it.
pub struct TypingIndicator;

impl Plugin for TypingIndicator {
    fn meta(&self) -> PluginMeta {
        meta(TYPING_INDICATOR_ID, "Shows typing dots beside a channel in the channel list while someone is typing in it.")
    }

    fn settings(&self) -> Vec<SettingDef> {
        vec![
            SettingDef::bool("includeMutedChannels", "Muted channels too", "Show the dots on channels you've muted.", false),
            SettingDef::bool("includeCurrentChannel", "The open channel too", "Show the dots on the channel you're looking at.", true),
        ]
    }
}

/// Vencord's CallTimer: "Connected for 1:02:03" under the channel in the
/// Voice Connected panel.
pub struct CallTimer;

impl Plugin for CallTimer {
    fn meta(&self) -> PluginMeta {
        meta(CALL_TIMER_ID, "Shows how long you've been in the call, under the channel in the Voice Connected panel.")
    }

    fn settings(&self) -> Vec<SettingDef> {
        vec![SettingDef::select("format", "Format", "How the time reads.", "stopwatch", &[("stopwatch", "Stopwatch (1:02:03)"), ("human", "Words (1h 2m 3s)")])]
    }
}

/// The macOS UI theme's Dock on its own: the server list magnifies under
/// the pointer whatever the UI theme. LiteCord's own, no Vencord plugin.
pub struct Dock;

impl Plugin for Dock {
    fn meta(&self) -> PluginMeta {
        PluginMeta {
            id: DOCK_ID,
            name: DOCK_ID,
            description: "Magnifies the server list under the pointer like macOS's Dock, in any UI theme. The macOS UI theme has it on already.",
            authors: &["RustCord"],
            vencord_equivalent: None,
            default_enabled: false,
        }
    }
}

/// A small Spotify player above the user panel. LiteCord's own.
pub struct SpotifyController;

impl Plugin for SpotifyController {
    fn meta(&self) -> PluginMeta {
        PluginMeta {
            id: SPOTIFY_CONTROLLER_ID,
            name: SPOTIFY_CONTROLLER_ID,
            description: "A small player above your username that controls Spotify on your PC (or whichever device is playing): play and pause, next and previous, shuffle, repeat, the seek bar, and your playlists. The music still plays in Spotify. Needs Spotify connected to your Discord account (Settings → Connections) and Spotify Premium, which Spotify requires for being controlled from other apps.",
            authors: &["RustCord"],
            vencord_equivalent: None,
            default_enabled: false,
        }
    }
}

/// A call's length for CallTimer, as a stopwatch or in words.
pub fn call_time(secs: u64, words: bool) -> String {
    let (h, m, s) = (secs / 3600, secs / 60 % 60, secs % 60);
    match (words, h) {
        (true, 0) if m == 0 => format!("{s}s"),
        (true, 0) => format!("{m}m {s}s"),
        (true, _) => format!("{h}h {m}m {s}s"),
        (false, 0) => format!("{m}:{s:02}"),
        (false, _) => format!("{h}:{m:02}:{s:02}"),
    }
}

/// Vencord's PermissionsViewer: inspect a member's effective server and
/// channel permissions.
pub struct PermissionsViewer;

impl Plugin for PermissionsViewer {
    fn meta(&self) -> PluginMeta {
        meta(PERMISSIONS_VIEWER_ID, "Adds \"View Permissions\" to server member menus to inspect their effective server and channel permissions.")
    }
}

/// Vencord's UserVoiceShow: shows which voice channel a user is in on their
/// profile card, with a one-click Join button.
pub struct UserVoiceShow;

impl Plugin for UserVoiceShow {
    fn meta(&self) -> PluginMeta {
        meta(USER_VOICE_SHOW_ID, "Shows which voice channel a user is currently in on their profile card, with a one-click button to join.")
    }
}

/// Vencord's MessageClickActions: double-click your own messages to edit or
/// others' messages to reply.
pub struct MessageClickActions;

impl Plugin for MessageClickActions {
    fn meta(&self) -> PluginMeta {
        meta(MESSAGE_CLICK_ACTIONS_ID, "Double-click your own message to edit it or another user's message to reply.")
    }

    fn settings(&self) -> Vec<SettingDef> {
        vec![
            SettingDef::bool("enableDoubleClickToEdit", "Double-click to edit", "Double-clicking your own message starts editing it.", true),
            SettingDef::bool("enableDoubleClickToReply", "Double-click to reply", "Double-clicking someone else's message starts a reply.", true),
            SettingDef::bool("requireModifier", "Require Shift key", "Only trigger double-click actions while holding Shift.", false),
        ]
    }
}

/// Standard Discord permission bitmasks and human-readable names.
pub const PERMISSION_LIST: &[(u64, &str)] = &[
    (1 << 0, "Create Instant Invite"),
    (1 << 1, "Kick Members"),
    (1 << 2, "Ban Members"),
    (1 << 3, "Administrator"),
    (1 << 4, "Manage Channels"),
    (1 << 5, "Manage Server"),
    (1 << 6, "Add Reactions"),
    (1 << 7, "View Audit Log"),
    (1 << 8, "Priority Speaker"),
    (1 << 9, "Stream"),
    (1 << 10, "View Channel"),
    (1 << 11, "Send Messages"),
    (1 << 12, "Send TTS Messages"),
    (1 << 13, "Manage Messages"),
    (1 << 14, "Embed Links"),
    (1 << 15, "Attach Files"),
    (1 << 16, "Read Message History"),
    (1 << 17, "Mention Everyone"),
    (1 << 18, "Use External Emojis"),
    (1 << 19, "View Server Insights"),
    (1 << 20, "Connect"),
    (1 << 21, "Speak"),
    (1 << 22, "Mute Members"),
    (1 << 23, "Deafen Members"),
    (1 << 24, "Move Members"),
    (1 << 25, "Use Voice Activity"),
    (1 << 26, "Change Nickname"),
    (1 << 27, "Manage Nicknames"),
    (1 << 28, "Manage Roles"),
    (1 << 29, "Manage Webhooks"),
    (1 << 30, "Manage Expressions"),
    (1 << 31, "Use Application Commands"),
    (1 << 32, "Request to Speak"),
    (1 << 33, "Manage Events"),
    (1 << 34, "Manage Threads"),
    (1 << 35, "Create Public Threads"),
    (1 << 36, "Create Private Threads"),
    (1 << 37, "Use External Stickers"),
    (1 << 38, "Send Messages in Threads"),
    (1 << 39, "Use Embedded Activities"),
    (1 << 40, "Moderate Members"),
    (1 << 41, "View Creator Monetization Analytics"),
    (1 << 42, "Use Soundboard"),
    (1 << 43, "Create Expressions"),
    (1 << 44, "Create Events"),
    (1 << 45, "Use External Sounds"),
    (1 << 46, "Send Voice Messages"),
    (1 << 49, "Send Polls"),
];

/// Splits [`PERMISSION_LIST`] into `(allowed, denied)` names for `bits`.
/// Administrator (`1 << 3`) grants every permission.
pub fn decode_permissions(bits: u64) -> (Vec<&'static str>, Vec<&'static str>) {
    if bits & (1 << 3) != 0 {
        return (PERMISSION_LIST.iter().map(|&(_, name)| name).collect(), Vec::new());
    }
    let mut allowed = Vec::new();
    let mut denied = Vec::new();
    for &(mask, name) in PERMISSION_LIST {
        if bits & mask != 0 {
            allowed.push(name);
        } else {
            denied.push(name);
        }
    }
    (allowed, denied)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn show_me_your_name_picks_the_names_like_vencord() {
        assert_eq!(shown_names("user-nick", "Boss", "deadlyskull"), ("deadlyskull".into(), Some("Boss".into())));
        assert_eq!(shown_names("nick-user", "Boss", "deadlyskull"), ("Boss".into(), Some("deadlyskull".into())));
        assert_eq!(shown_names("user", "Boss", "deadlyskull"), ("deadlyskull".into(), None));
        assert_eq!(shown_names("user-nick", "Deadlyskull", "deadlyskull"), ("Deadlyskull".into(), None), "the same name shows once");
    }

    #[test]
    fn the_call_timer_reads_as_a_stopwatch_or_in_words() {
        assert_eq!(call_time(65, false), "1:05");
        assert_eq!(call_time(3723, false), "1:02:03");
        assert_eq!(call_time(42, true), "42s");
        assert_eq!(call_time(3723, true), "1h 2m 3s");
    }

    #[test]
    fn decode_permissions_handles_none_admin_and_specific_bits() {
        let (allowed, denied) = decode_permissions(0);
        assert!(allowed.is_empty());
        assert_eq!(denied.len(), PERMISSION_LIST.len());

        let (allowed, denied) = decode_permissions(1 << 3);
        assert_eq!(allowed.len(), PERMISSION_LIST.len());
        assert!(denied.is_empty());

        let (allowed, denied) = decode_permissions((1 << 10) | (1 << 11));
        assert_eq!(allowed, vec!["View Channel", "Send Messages"]);
        assert_eq!(denied.len(), PERMISSION_LIST.len() - 2);
        assert!(!denied.contains(&"View Channel"));
        assert!(!denied.contains(&"Send Messages"));
    }
}
