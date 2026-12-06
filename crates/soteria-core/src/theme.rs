//! Eight-palette Soteria theme schema, WCAG contrast validation, and local JSON import/export.

use serde::{Deserialize, Serialize};
use thiserror::Error;

pub const MAX_THEME_IMPORT_BYTES: usize = 8192;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SoteriaPaletteId {
    Lavender,
    Obsidian,
    Paper,
    Midnight,
    Ember,
    Jade,
    Dusk,
    Retro,
}

impl SoteriaPaletteId {
    pub const ALL: [SoteriaPaletteId; 8] = [
        Self::Lavender,
        Self::Obsidian,
        Self::Paper,
        Self::Midnight,
        Self::Ember,
        Self::Jade,
        Self::Dusk,
        Self::Retro,
    ];

    pub fn from_name_or_alias(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "lavender" | "dark" | "dark-daltonized" => Some(Self::Lavender),
            "obsidian" => Some(Self::Obsidian),
            "paper" | "light" | "light-daltonized" => Some(Self::Paper),
            "midnight" => Some(Self::Midnight),
            "ember" => Some(Self::Ember),
            "jade" => Some(Self::Jade),
            "dusk" => Some(Self::Dusk),
            "retro" => Some(Self::Retro),
            _ => None,
        }
    }

    pub fn id_str(self) -> &'static str {
        match self {
            Self::Lavender => "lavender",
            Self::Obsidian => "obsidian",
            Self::Paper => "paper",
            Self::Midnight => "midnight",
            Self::Ember => "ember",
            Self::Jade => "jade",
            Self::Dusk => "dusk",
            Self::Retro => "retro",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeAppearance {
    Dark,
    Light,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SoteriaThemeColors {
    pub background: String,
    pub surface: String,
    pub selection: String,
    pub border: String,
    pub foreground: String,
    pub muted: String,
    pub accent: String,
    pub success: String,
    pub warning: String,
    pub error: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SoteriaThemeDefinition {
    pub schema_version: u8,
    pub name: String,
    pub appearance: ThemeAppearance,
    pub colors: SoteriaThemeColors,
}

#[derive(Debug, Error)]
pub enum ThemeValidationError {
    #[error("Theme JSON is empty")]
    Empty,
    #[error("Theme JSON exceeds {0} byte limit")]
    TooLarge(usize),
    #[error("Invalid JSON: {0}")]
    InvalidJson(String),
    #[error("Unsupported schemaVersion: expected 1, got {0}")]
    InvalidSchemaVersion(u8),
    #[error("Theme name must be 1..=40 characters")]
    InvalidName,
    #[error("Invalid hex color for {field}: {value}")]
    InvalidHexColor { field: &'static str, value: String },
    #[error("Insufficient contrast between foreground and background ({ratio:.2}:1 < 4.50:1)")]
    InsufficientFgContrast { ratio: f64 },
    #[error("Insufficient contrast between accent and surface ({ratio:.2}:1 < 2.80:1)")]
    InsufficientAccentContrast { ratio: f64 },
}

#[derive(Debug, Clone, PartialEq)]
pub struct ValidatedTheme {
    pub definition: SoteriaThemeDefinition,
    pub warnings: Vec<String>,
}

pub fn builtin_palette(id: SoteriaPaletteId) -> SoteriaThemeDefinition {
    match id {
        SoteriaPaletteId::Lavender => SoteriaThemeDefinition {
            schema_version: 1,
            name: "Lavender".into(),
            appearance: ThemeAppearance::Dark,
            colors: SoteriaThemeColors {
                background: "#111217".into(),
                surface: "#1A1C24".into(),
                selection: "#353044".into(),
                border: "#393945".into(),
                foreground: "#E4E1EB".into(),
                muted: "#A0A1AE".into(),
                accent: "#C7B8EF".into(),
                success: "#9AC8B3".into(),
                warning: "#E1B78B".into(),
                error: "#DF98A4".into(),
            },
        },
        SoteriaPaletteId::Obsidian => SoteriaThemeDefinition {
            schema_version: 1,
            name: "Obsidian".into(),
            appearance: ThemeAppearance::Dark,
            colors: SoteriaThemeColors {
                background: "#101010".into(),
                surface: "#1C1C1C".into(),
                selection: "#303030".into(),
                border: "#383838".into(),
                foreground: "#E7E7E7".into(),
                muted: "#A3A3A3".into(),
                accent: "#D8D8D8".into(),
                success: "#9FC3AD".into(),
                warning: "#D7B58A".into(),
                error: "#D99999".into(),
            },
        },
        SoteriaPaletteId::Paper => SoteriaThemeDefinition {
            schema_version: 1,
            name: "Paper".into(),
            appearance: ThemeAppearance::Light,
            colors: SoteriaThemeColors {
                background: "#F1EEE5".into(),
                surface: "#E6E2D8".into(),
                selection: "#DCD5C9".into(),
                border: "#C8C1B5".into(),
                foreground: "#302E2A".into(),
                muted: "#68625B".into(),
                accent: "#72518D".into(),
                success: "#356B51".into(),
                warning: "#946024".into(),
                error: "#A13F4B".into(),
            },
        },
        SoteriaPaletteId::Midnight => SoteriaThemeDefinition {
            schema_version: 1,
            name: "Midnight".into(),
            appearance: ThemeAppearance::Dark,
            colors: SoteriaThemeColors {
                background: "#0C1421".into(),
                surface: "#142034".into(),
                selection: "#213952".into(),
                border: "#304056".into(),
                foreground: "#DCE7F4".into(),
                muted: "#93A7BF".into(),
                accent: "#8DC8F5".into(),
                success: "#8FCBB7".into(),
                warning: "#E3BD85".into(),
                error: "#EF9CA5".into(),
            },
        },
        SoteriaPaletteId::Ember => SoteriaThemeDefinition {
            schema_version: 1,
            name: "Ember".into(),
            appearance: ThemeAppearance::Dark,
            colors: SoteriaThemeColors {
                background: "#191513".into(),
                surface: "#251E1A".into(),
                selection: "#413026".into(),
                border: "#473A31".into(),
                foreground: "#EDE2D6".into(),
                muted: "#B2A398".into(),
                accent: "#E4AC7C".into(),
                success: "#A8C59D".into(),
                warning: "#EBC780".into(),
                error: "#E19589".into(),
            },
        },
        SoteriaPaletteId::Jade => SoteriaThemeDefinition {
            schema_version: 1,
            name: "Jade".into(),
            appearance: ThemeAppearance::Dark,
            colors: SoteriaThemeColors {
                background: "#101915".into(),
                surface: "#1A2720".into(),
                selection: "#2B4034".into(),
                border: "#34493C".into(),
                foreground: "#DDE9DF".into(),
                muted: "#98ADA0".into(),
                accent: "#A0D6B7".into(),
                success: "#9ACFB0".into(),
                warning: "#E2C18C".into(),
                error: "#E09F9F".into(),
            },
        },
        SoteriaPaletteId::Dusk => SoteriaThemeDefinition {
            schema_version: 1,
            name: "Dusk".into(),
            appearance: ThemeAppearance::Dark,
            colors: SoteriaThemeColors {
                background: "#1C1521".into(),
                surface: "#281E30".into(),
                selection: "#483348".into(),
                border: "#503D54".into(),
                foreground: "#F0E3EF".into(),
                muted: "#B9A3BB".into(),
                accent: "#E5B1CF".into(),
                success: "#A6CFBE".into(),
                warning: "#E9BE8B".into(),
                error: "#EF929F".into(),
            },
        },
        SoteriaPaletteId::Retro => SoteriaThemeDefinition {
            schema_version: 1,
            name: "Retro".into(),
            appearance: ThemeAppearance::Dark,
            colors: SoteriaThemeColors {
                background: "#12140D".into(),
                surface: "#202317".into(),
                selection: "#333C22".into(),
                border: "#404932".into(),
                foreground: "#D6E2BA".into(),
                muted: "#A0AD87".into(),
                accent: "#B9E184".into(),
                success: "#C9E89E".into(),
                warning: "#E5CF87".into(),
                error: "#E7A187".into(),
            },
        },
    }
}

pub fn parse_hex_rgb(hex: &str) -> Option<(u8, u8, u8)> {
    let bytes = hex.as_bytes();
    if bytes.len() != 7 || bytes[0] != b'#' {
        return None;
    }
    let r = u8::from_str_radix(&hex[1..3], 16).ok()?;
    let g = u8::from_str_radix(&hex[3..5], 16).ok()?;
    let b = u8::from_str_radix(&hex[5..7], 16).ok()?;
    Some((r, g, b))
}

fn relative_luminance(rgb: (u8, u8, u8)) -> f64 {
    let linear = [rgb.0, rgb.1, rgb.2].map(|c| {
        let s = f64::from(c) / 255.0;
        if s <= 0.03928 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    });
    0.2126 * linear[0] + 0.7152 * linear[1] + 0.0722 * linear[2]
}

pub fn contrast_ratio(hex_a: &str, hex_b: &str) -> Option<f64> {
    let a = parse_hex_rgb(hex_a)?;
    let b = parse_hex_rgb(hex_b)?;
    let l1 = relative_luminance(a);
    let l2 = relative_luminance(b);
    let lighter = l1.max(l2);
    let darker = l1.min(l2);
    Some((lighter + 0.05) / (darker + 0.05))
}

pub fn validate_theme_json(raw: &str) -> Result<ValidatedTheme, ThemeValidationError> {
    if raw.trim().is_empty() {
        return Err(ThemeValidationError::Empty);
    }
    if raw.len() > MAX_THEME_IMPORT_BYTES {
        return Err(ThemeValidationError::TooLarge(MAX_THEME_IMPORT_BYTES));
    }
    let mut def: SoteriaThemeDefinition =
        serde_json::from_str(raw).map_err(|e| ThemeValidationError::InvalidJson(e.to_string()))?;

    if def.schema_version != 1 {
        return Err(ThemeValidationError::InvalidSchemaVersion(
            def.schema_version,
        ));
    }
    def.name = def.name.trim().to_string();
    if def.name.is_empty() || def.name.len() > 40 {
        return Err(ThemeValidationError::InvalidName);
    }

    let color_fields = [
        ("background", &def.colors.background),
        ("surface", &def.colors.surface),
        ("selection", &def.colors.selection),
        ("border", &def.colors.border),
        ("foreground", &def.colors.foreground),
        ("muted", &def.colors.muted),
        ("accent", &def.colors.accent),
        ("success", &def.colors.success),
        ("warning", &def.colors.warning),
        ("error", &def.colors.error),
    ];
    for (field, val) in color_fields {
        if parse_hex_rgb(val).is_none() {
            return Err(ThemeValidationError::InvalidHexColor {
                field,
                value: val.clone(),
            });
        }
    }

    let fg_ratio = contrast_ratio(&def.colors.foreground, &def.colors.background)
        .expect("validated hex colors");
    if fg_ratio < 4.5 {
        return Err(ThemeValidationError::InsufficientFgContrast { ratio: fg_ratio });
    }

    let accent_ratio =
        contrast_ratio(&def.colors.accent, &def.colors.surface).expect("validated hex colors");
    if accent_ratio < 2.8 {
        return Err(ThemeValidationError::InsufficientAccentContrast {
            ratio: accent_ratio,
        });
    }

    let mut warnings = Vec::new();
    for (name, hex) in [
        ("success", &def.colors.success),
        ("warning", &def.colors.warning),
        ("error", &def.colors.error),
    ] {
        let ratio = contrast_ratio(hex, &def.colors.background).expect("validated hex");
        if ratio < 3.0 {
            warnings.push(format!("Low contrast on {name} ({ratio:.2}:1)"));
        }
    }

    Ok(ValidatedTheme {
        definition: def,
        warnings,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_eight_palettes_validate_with_wcag_contrast() {
        for id in SoteriaPaletteId::ALL {
            let def = builtin_palette(id);
            let json = serde_json::to_string(&def).expect("serialize");
            let validated = validate_theme_json(&json).expect("validate palette");
            assert_eq!(validated.definition.name, def.name);
            assert!(contrast_ratio(&def.colors.foreground, &def.colors.background).unwrap() >= 4.5);
            assert!(contrast_ratio(&def.colors.accent, &def.colors.surface).unwrap() >= 2.8);
        }
    }

    #[test]
    fn rejects_invalid_schema_low_contrast_and_oversized_payload() {
        let mut low_fg = builtin_palette(SoteriaPaletteId::Lavender);
        low_fg.colors.foreground = "#181920".into();
        let err = validate_theme_json(&serde_json::to_string(&low_fg).unwrap()).unwrap_err();
        assert!(matches!(
            err,
            ThemeValidationError::InsufficientFgContrast { .. }
        ));

        let unknown_field = r##"{"schemaVersion":1,"name":"X","appearance":"dark","extra":true,"colors":{"background":"#111217","surface":"#1A1C24","selection":"#353044","border":"#393945","foreground":"#E4E1EB","muted":"#A0A1AE","accent":"#C7B8EF","success":"#9AC8B3","warning":"#E1B78B","error":"#DF98A4"}}"##;
        assert!(matches!(
            validate_theme_json(unknown_field),
            Err(ThemeValidationError::InvalidJson(_))
        ));

        let huge = "x".repeat(MAX_THEME_IMPORT_BYTES + 1);
        assert!(matches!(
            validate_theme_json(&huge),
            Err(ThemeValidationError::TooLarge(_))
        ));
    }

    #[test]
    fn aliases_resolve_deterministically() {
        assert_eq!(
            SoteriaPaletteId::from_name_or_alias("dark"),
            Some(SoteriaPaletteId::Lavender)
        );
        assert_eq!(
            SoteriaPaletteId::from_name_or_alias("light"),
            Some(SoteriaPaletteId::Paper)
        );
    }
}
