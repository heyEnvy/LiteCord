//! Port of Vencord's ViewRaw: adds "View Raw" to message context menus
//! to inspect raw Markdown, JSON payload, and decoded Snowflake timestamp.

use crate::{ActionOutcome, Cx, MessageAction, Plugin, PluginMeta};
use discord::model::Message;

pub const ID: &str = "ViewRaw";

pub struct ViewRaw;

impl Plugin for ViewRaw {
    fn meta(&self) -> PluginMeta {
        PluginMeta {
            id: ID,
            name: ID,
            description: "Adds \"View Raw\" to every message's right-click menu to inspect its raw Markdown, JSON payload, and decoded Snowflake creation timestamp.",
            authors: &["LiteCord"],
            vencord_equivalent: Some("ViewRaw"),
            default_enabled: false,
        }
    }

    fn message_actions(&self, _cx: &Cx, _msg: &Message) -> Vec<MessageAction> {
        vec![MessageAction { id: "view_raw", label: "View Raw".into(), danger: false }]
    }

    fn run_message_action(&mut self, _cx: &Cx, action: &str, _msg: &mut Message) -> ActionOutcome {
        if action == "view_raw" {
            ActionOutcome::ViewRaw
        } else {
            ActionOutcome::Nothing
        }
    }
}

/// Decodes a Discord Snowflake ID into a Unix timestamp in milliseconds.
pub fn snowflake_timestamp_ms(id: u64) -> u64 {
    (id >> 22) + 1_420_070_400_000
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PluginSettings;

    #[test]
    fn snowflake_timestamp_decodes_discord_epoch() {
        assert_eq!(snowflake_timestamp_ms(0), 1_420_070_400_000);
        assert_eq!(snowflake_timestamp_ms(175928847299117063), 1462015105796);
    }

    #[test]
    fn message_actions_includes_view_raw() {
        let settings = PluginSettings::default();
        let cx = Cx { me: None, settings: &settings };
        let msg = Message::default();

        let actions = ViewRaw.message_actions(&cx, &msg);
        assert_eq!(actions.len(), 1);
        assert_eq!(actions[0].id, "view_raw");
        assert_eq!(actions[0].label, "View Raw");
        assert!(!actions[0].danger);
    }

    #[test]
    fn run_message_action_returns_view_raw() {
        let settings = PluginSettings::default();
        let cx = Cx { me: None, settings: &settings };
        let mut msg = Message::default();
        let mut plugin = ViewRaw;

        assert_eq!(plugin.run_message_action(&cx, "view_raw", &mut msg), ActionOutcome::ViewRaw);
        assert_eq!(plugin.run_message_action(&cx, "other", &mut msg), ActionOutcome::Nothing);
    }
}
