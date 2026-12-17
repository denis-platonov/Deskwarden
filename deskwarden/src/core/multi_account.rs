//! Whether this installation may hold more than one account, and the sentence
//! that says why not. Finding out is the app's `bw_path`.

use std::path::PathBuf;

/// Whether deskwarden may offer more than one account at all.
///
/// Not a `bool`, because the two ways of saying "no" need different
/// explanations and the user can only act on one of them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MultiAccountAvailability {
    Available,
    /// A `bitwarden-cli` directory exists beside `bw.exe`, so the CLI ignores
    /// `BITWARDENCLI_APPDATA_DIR` and every account would share one profile.
    BlockedByPortableProfile { relative_data_dir: PathBuf },
    /// Startup verification never produced a path, so whether the trap above
    /// is present cannot be checked at all.
    BlockedByUnknownCliPath,
}

impl MultiAccountAvailability {
    pub fn is_available(&self) -> bool {
        matches!(self, Self::Available)
    }

    /// Why multiple accounts are unavailable, or `None` when they are not.
    ///
    /// The portable-profile message names the directory: it is the one thing
    /// the user can actually do something about, and without it the message is
    /// unactionable.
    pub fn explanation(&self) -> Option<String> {
        match self {
            Self::Available => None,
            Self::BlockedByPortableProfile { relative_data_dir } => Some(format!(
                "The Bitwarden CLI is using the profile directory beside itself:\n{}\n\n\
                 While that directory exists the CLI ignores the per-account directory \
                 Deskwarden would point it at, so every account would share one profile. \
                 Deskwarden is staying a single-account app rather than mixing two accounts' \
                 state together.\n\nRemove or rename that directory to enable multiple \
                 accounts.",
                relative_data_dir.display()
            )),
            Self::BlockedByUnknownCliPath => Some(
                "Deskwarden could not work out where the Bitwarden CLI is, so it cannot check \
                 whether the CLI is using a profile directory beside itself. Multiple accounts \
                 are unavailable."
                    .to_string(),
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_blocked_variants_explain_themselves_and_they_name_the_directory() {
        assert_eq!(MultiAccountAvailability::Available.explanation(), None);
        assert!(MultiAccountAvailability::Available.is_available());

        let dir = PathBuf::from(r"C:\a\bin\bitwarden-cli");
        let blocked = MultiAccountAvailability::BlockedByPortableProfile {
            relative_data_dir: dir.clone(),
        };
        assert!(!blocked.is_available());
        let text = blocked.explanation().expect("a blocked state must say why");
        assert!(
            text.contains(r"C:\a\bin\bitwarden-cli"),
            "the one directory the user has to go and delete is not in the message: {text}"
        );

        assert!(!MultiAccountAvailability::BlockedByUnknownCliPath.is_available());
        assert!(MultiAccountAvailability::BlockedByUnknownCliPath
            .explanation()
            .is_some());
    }
}
