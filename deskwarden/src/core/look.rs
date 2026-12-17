//! General > Look: the choices a user makes about how the app looks, as they
//! are saved. The colours they stand for are the app's `kit::tokens`.

/// The design's two sidebars, chosen by a setting (General > Look). Saved
/// as `"navy"` / `"light"`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SidebarStyle {
    #[default]
    Navy,
    Light,
}

/// General > Look > Theme (spec D2). Saved as `"light"` / `"dark"` /
/// `"system"`. `System` follows Windows' app theme.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeChoice {
    #[default]
    Light,
    Dark,
    System,
}

/// General > Look > Text size. Saved as `"default"` / `"large"` / `"larger"`;
/// applied as egui's zoom factor.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TextSize {
    #[default]
    Default,
    Large,
    Larger,
}

impl TextSize {
    pub fn zoom_factor(self) -> f32 {
        match self {
            TextSize::Default => 1.0,
            TextSize::Large => 1.125,
            TextSize::Larger => 1.25,
        }
    }
}
