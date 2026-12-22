const MODIFIER_SEPARATOR: &str = "+";
const PRIMARY_TOKEN: &str = "primary";
const COMMAND_TOKEN: &str = "command";
const CONTROL_TOKEN: &str = "control";
const SHIFT_TOKEN: &str = "shift";
const ALT_TOKEN: &str = "alt";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BindingPlatform {
    MacOs,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum ChordModifier {
    Primary,
    Command,
    Control,
    Shift,
    Alt,
}

impl ChordModifier {
    fn from_token(token: &str) -> Option<Self> {
        match token.to_ascii_lowercase().as_str() {
            PRIMARY_TOKEN => Some(Self::Primary),
            COMMAND_TOKEN => Some(Self::Command),
            CONTROL_TOKEN => Some(Self::Control),
            SHIFT_TOKEN => Some(Self::Shift),
            ALT_TOKEN => Some(Self::Alt),
            _ => None,
        }
    }

    fn platform_name(self, platform: BindingPlatform) -> &'static str {
        match self {
            Self::Primary => match platform {
                BindingPlatform::MacOs => COMMAND_TOKEN,
                BindingPlatform::Other => CONTROL_TOKEN,
            },
            Self::Command => COMMAND_TOKEN,
            Self::Control => CONTROL_TOKEN,
            Self::Shift => SHIFT_TOKEN,
            Self::Alt => ALT_TOKEN,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ParsedChord {
    pub(crate) key: String,
    pub(crate) modifiers: Vec<ChordModifier>,
}

pub(crate) fn parse_chord(text: &str) -> Option<ParsedChord> {
    let mut tokens = Vec::new();
    for part in text.split(MODIFIER_SEPARATOR) {
        let token = part.trim();
        if token.is_empty() || token.chars().any(|ch| ch.is_whitespace()) {
            return None;
        }
        tokens.push(token);
    }
    let (key_token, modifier_tokens) = tokens.split_last()?;
    let key = key_token.to_ascii_lowercase();
    if ChordModifier::from_token(&key).is_some() {
        return None;
    }
    let mut modifiers = Vec::new();
    for token in modifier_tokens {
        let modifier = ChordModifier::from_token(token)?;
        if !modifiers.contains(&modifier) {
            modifiers.push(modifier);
        }
    }
    modifiers.sort();
    Some(ParsedChord { key, modifiers })
}

pub(crate) fn canonical_chord(text: &str, platform: BindingPlatform) -> Option<String> {
    let parsed = parse_chord(text)?;
    let mut names: Vec<&str> = parsed
        .modifiers
        .iter()
        .map(|modifier| modifier.platform_name(platform))
        .collect();
    names.sort_unstable();
    names.dedup();
    if names.is_empty() {
        Some(parsed.key)
    } else {
        let modifiers = names.join(MODIFIER_SEPARATOR);
        let key = parsed.key;
        Some(format!("{modifiers}+{key}"))
    }
}
