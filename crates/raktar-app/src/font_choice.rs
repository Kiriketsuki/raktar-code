//! Pure Linux font family selection for spec 11 B48 and A14.

// Starts with GPUI default, then desktop UI sans with bold and italic faces, with Cantarell last because its standard package lacks italic.
pub const LINUX_TEXT_FAMILIES: &[&str] = &[
    "IBM Plex Sans",
    "Inter",
    "Ubuntu",
    "Noto Sans",
    "Liberation Sans",
    "DejaVu Sans",
    "Cantarell",
];

// Prefers coding monospace faces, then desktop monospace fonts, ending with universal Linux packages.
pub const LINUX_CODE_FAMILIES: &[&str] = &[
    "JetBrains Mono",
    "IBM Plex Mono",
    "Ubuntu Mono",
    "Noto Sans Mono",
    "Liberation Mono",
    "DejaVu Sans Mono",
];

pub const FALLBACK_BOTH: &str = "both";
pub const FALLBACK_TEXT: &str = "text";
pub const FALLBACK_CODE: &str = "code";

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ChosenFonts {
    pub text: Option<String>,
    pub code: Option<String>,
    pub text_canonical: Option<&'static str>,
    pub code_canonical: Option<&'static str>,
}

impl ChosenFonts {
    pub fn fallback_slot(&self) -> Option<&'static str> {
        match (&self.text, &self.code) {
            (None, None) => Some(FALLBACK_BOTH),
            (None, Some(_)) => Some(FALLBACK_TEXT),
            (Some(_), None) => Some(FALLBACK_CODE),
            (Some(_), Some(_)) => None,
        }
    }
}

pub fn choose_linux_fonts(installed: &[String]) -> ChosenFonts {
    let (text, text_canonical) = pick_family(LINUX_TEXT_FAMILIES, installed);
    let (code, code_canonical) = pick_family(LINUX_CODE_FAMILIES, installed);
    ChosenFonts {
        text,
        code,
        text_canonical,
        code_canonical,
    }
}

fn pick_family(
    candidates: &[&'static str],
    installed: &[String],
) -> (Option<String>, Option<&'static str>) {
    for candidate in candidates {
        // Check exact case first because cosmic-text matches family names case-sensitively.
        if let Some(exact) = installed.iter().find(|name| name.as_str() == *candidate) {
            return (Some(exact.clone()), Some(*candidate));
        }
        if let Some(folded) = installed
            .iter()
            .find(|name| name.eq_ignore_ascii_case(candidate))
        {
            return (Some(folded.clone()), Some(*candidate));
        }
    }
    (None, None)
}

#[cfg(test)]
mod tests {
    use super::{
        ChosenFonts, FALLBACK_BOTH, FALLBACK_CODE, FALLBACK_TEXT, LINUX_CODE_FAMILIES,
        LINUX_TEXT_FAMILIES, choose_linux_fonts,
    };

    fn names(items: &[&str]) -> Vec<String> {
        items.iter().map(|item| (*item).to_string()).collect()
    }

    #[test]
    fn full_list_picks_highest_priority_families() {
        let mut installed = names(LINUX_TEXT_FAMILIES);
        installed.extend(names(LINUX_CODE_FAMILIES));
        installed.reverse();

        let chosen = choose_linux_fonts(&installed);
        assert_eq!(
            chosen,
            ChosenFonts {
                text: Some("IBM Plex Sans".to_string()),
                code: Some("JetBrains Mono".to_string()),
                text_canonical: Some("IBM Plex Sans"),
                code_canonical: Some("JetBrains Mono"),
            }
        );
        assert_eq!(chosen.fallback_slot(), None);
    }

    #[test]
    fn text_priority_order_places_cantarell_last() {
        let installed = names(&["Cantarell", "DejaVu Sans", "Liberation Sans"]);
        let chosen = choose_linux_fonts(&installed);
        assert_eq!(chosen.text.as_deref(), Some("Liberation Sans"));
        assert_eq!(chosen.text_canonical, Some("Liberation Sans"));

        let only_cantarell = names(&["Cantarell"]);
        let chosen = choose_linux_fonts(&only_cantarell);
        assert_eq!(chosen.text.as_deref(), Some("Cantarell"));
        assert_eq!(chosen.text_canonical, Some("Cantarell"));
        assert_eq!(chosen.fallback_slot(), Some(FALLBACK_CODE));
    }

    #[test]
    fn code_priority_order_follows_candidate_list() {
        let installed = names(&["DejaVu Sans Mono", "Noto Sans Mono", "Ubuntu Mono"]);
        let chosen = choose_linux_fonts(&installed);
        assert_eq!(chosen.code.as_deref(), Some("Ubuntu Mono"));
        assert_eq!(chosen.code_canonical, Some("Ubuntu Mono"));
        assert_eq!(chosen.fallback_slot(), Some(FALLBACK_TEXT));
    }

    #[test]
    fn one_text_match_only_reports_code_fallback() {
        let installed = names(&["Unrelated Serif", "Noto Sans"]);
        let chosen = choose_linux_fonts(&installed);
        assert_eq!(
            chosen,
            ChosenFonts {
                text: Some("Noto Sans".to_string()),
                code: None,
                text_canonical: Some("Noto Sans"),
                code_canonical: None,
            }
        );
        assert_eq!(chosen.fallback_slot(), Some(FALLBACK_CODE));
    }

    #[test]
    fn one_code_match_only_reports_text_fallback() {
        let installed = names(&["Unrelated Display", "Liberation Mono"]);
        let chosen = choose_linux_fonts(&installed);
        assert_eq!(
            chosen,
            ChosenFonts {
                text: None,
                code: Some("Liberation Mono".to_string()),
                text_canonical: None,
                code_canonical: Some("Liberation Mono"),
            }
        );
        assert_eq!(chosen.fallback_slot(), Some(FALLBACK_TEXT));
    }

    #[test]
    fn empty_and_unrelated_lists_report_both_fallback() {
        let empty = choose_linux_fonts(&[]);
        assert_eq!(empty, ChosenFonts::default());
        assert_eq!(empty.fallback_slot(), Some(FALLBACK_BOTH));

        let unrelated = names(&["Comic Sans MS", "Times New Roman", "Monospace"]);
        let chosen = choose_linux_fonts(&unrelated);
        assert_eq!(chosen, ChosenFonts::default());
        assert_eq!(chosen.fallback_slot(), Some(FALLBACK_BOTH));
    }

    #[test]
    fn different_case_preserves_installed_spelling_and_canonical_name() {
        let installed = names(&["dejavu sans", "DEJAVU SANS MONO"]);
        let chosen = choose_linux_fonts(&installed);
        assert_eq!(
            chosen,
            ChosenFonts {
                text: Some("dejavu sans".to_string()),
                code: Some("DEJAVU SANS MONO".to_string()),
                text_canonical: Some("DejaVu Sans"),
                code_canonical: Some("DejaVu Sans Mono"),
            }
        );
        assert_eq!(chosen.fallback_slot(), None);
    }

    #[test]
    fn exact_case_wins_over_different_case_for_same_candidate() {
        let installed = names(&[
            "dejavu sans",
            "DejaVu Sans",
            "DEJAVU SANS MONO",
            "DejaVu Sans Mono",
        ]);
        let chosen = choose_linux_fonts(&installed);
        assert_eq!(chosen.text.as_deref(), Some("DejaVu Sans"));
        assert_eq!(chosen.text_canonical, Some("DejaVu Sans"));
        assert_eq!(chosen.code.as_deref(), Some("DejaVu Sans Mono"));
        assert_eq!(chosen.code_canonical, Some("DejaVu Sans Mono"));
    }

    #[test]
    fn higher_priority_folded_case_beats_lower_priority_exact_case() {
        let installed = names(&["Ubuntu", "inter", "Ubuntu Mono", "ibm plex mono"]);
        let chosen = choose_linux_fonts(&installed);
        assert_eq!(chosen.text.as_deref(), Some("inter"));
        assert_eq!(chosen.text_canonical, Some("Inter"));
        assert_eq!(chosen.code.as_deref(), Some("ibm plex mono"));
        assert_eq!(chosen.code_canonical, Some("IBM Plex Mono"));
    }
}
