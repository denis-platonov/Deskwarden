//! The Mac apps a login was kept for, on the login itself.
//!
//! A field of its own beside [`crate::app_match::APP_MATCH_FIELD_NAME`], not a
//! key inside it: a Windows build that does not know the key would drop it the
//! next time it saved that match, and a login kept only for a Mac app has no
//! executable to name there. Every build hides `deskwarden:` fields and writes
//! them back as they were.
//!
//! It only decides which login is offered first. Nothing is typed because of
//! it alone.

use serde::{Deserialize, Serialize};

use crate::vault_bridge::{extract_app_match, with_custom_field, VaultItem};

pub const MAC_APPS_FIELD: &str = "deskwarden:mac-apps";

/// One app, by the identifier its maker gave it. The name is what the user
/// saw, and decides nothing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MacApp {
    pub bundle: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
}

/// The apps `item` was kept for. A field that cannot be read names none.
pub fn mac_apps(item: &VaultItem) -> Vec<MacApp> {
    let field = item.fields.iter().find(|f| f.name.as_deref() == Some(MAC_APPS_FIELD));
    let value = field.and_then(|f| f.value.as_ref());
    value.and_then(|value| serde_json::from_str(value.as_str()).ok()).unwrap_or_default()
}

/// Whether `item` was kept for the app with this identifier. macOS does not
/// tell capitals apart in one.
pub fn is_kept_for(item: &VaultItem, bundle: &str) -> bool {
    !bundle.is_empty() && mac_apps(item).iter().any(|app| app.bundle.eq_ignore_ascii_case(bundle))
}

/// Whether `item` was matched on Windows to an app of this name:
/// `Slack.exe` for Slack.
pub fn is_matched_by_name(item: &VaultItem, app: &str) -> bool {
    let Some(matched) = extract_app_match(item) else { return false };
    let process = matched.process.to_lowercase();
    let stem = process.strip_suffix(".exe").unwrap_or(&process);
    !stem.is_empty() && stem == app.trim().to_lowercase()
}

/// A copy of `item` kept for `app` as well, or no longer.
pub fn with_mac_app(item: &VaultItem, app: &MacApp, keep: bool) -> VaultItem {
    let mut apps = mac_apps(item);
    apps.retain(|kept| !kept.bundle.eq_ignore_ascii_case(&app.bundle));
    if keep {
        apps.push(app.clone());
    }
    let value = if apps.is_empty() { String::new() } else { serde_json::to_string(&apps).unwrap_or_default() };
    with_custom_field(item, MAC_APPS_FIELD, &value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_match::{AppMatch, TriggerMode};
    use crate::vault_bridge::with_app_match;

    fn item() -> VaultItem {
        serde_json::from_value(serde_json::json!({
            "id": "a", "name": "Work", "type": 1,
            "fields": [{ "name": "Team", "value": "north", "type": 0 }]
        }))
        .unwrap()
    }

    fn app(bundle: &str, name: &str) -> MacApp {
        MacApp { bundle: bundle.into(), name: name.into() }
    }

    #[test]
    fn a_login_is_kept_for_several_apps_and_let_go_of_one_at_a_time() {
        let (slack, zoom) = (app("com.example.Slack", "Slack"), app("us.zoom.example", "zoom"));
        let both = with_mac_app(&with_mac_app(&item(), &slack, true), &zoom, true);
        assert!(is_kept_for(&both, "com.example.slack") && is_kept_for(&both, "us.zoom.example"));
        assert!(!is_kept_for(&both, "com.example") && !is_kept_for(&both, ""));
        assert_eq!(mac_apps(&with_mac_app(&both, &slack, true)).len(), 2, "kept twice for one app");

        let one = with_mac_app(&both, &slack, false);
        assert!(is_kept_for(&one, "us.zoom.example") && mac_apps(&one).len() == 1);
        let none = with_mac_app(&one, &zoom, false);
        assert_eq!(serde_json::to_value(&none).unwrap(), serde_json::to_value(item()).unwrap(), "something was left behind");
    }

    #[test]
    fn a_windows_match_and_a_mac_app_leave_each_other_alone() {
        let windows = AppMatch::for_process("Slack.exe", TriggerMode::Prompt);
        let slack = app("com.example.Slack", "Slack");
        let both = with_mac_app(&with_app_match(&item(), &windows), &slack, true);
        assert_eq!(extract_app_match(&both), Some(windows.clone()));
        // Windows saves its own match again, and takes it off.
        assert!(is_kept_for(&with_app_match(&both, &windows), "com.example.Slack"));
        assert!(is_kept_for(&crate::vault_bridge::without_app_match(&both), "com.example.Slack"));
        assert_eq!(extract_app_match(&with_mac_app(&both, &slack, false)), Some(windows));
    }

    #[test]
    fn a_windows_match_is_recognised_by_the_whole_name_only() {
        let matched = with_app_match(&item(), &AppMatch::for_process("Slack.exe", TriggerMode::Prompt));
        assert!(is_matched_by_name(&matched, "slack"));
        assert!(!is_matched_by_name(&matched, "Slack Helper") && !is_matched_by_name(&matched, ""));
        assert!(!is_matched_by_name(&item(), "Slack"));
    }

    #[test]
    fn a_field_somebody_broke_names_no_app_and_can_be_written_again() {
        let broken = with_custom_field(&item(), MAC_APPS_FIELD, "{not json");
        assert!(mac_apps(&broken).is_empty());
        assert!(is_kept_for(&with_mac_app(&broken, &app("a.b", ""), true), "a.b"));
    }
}
