//! Pure path reference labels and folder disambiguation for spec 11 B58.

use std::collections::HashMap;

const SLASH: char = '/';
const BACKSLASH: char = '\\';
const SLASH_STR: &str = "/";
const CURRENT_DIR: &str = ".";
const MIN_SUFFIX_DEPTH: usize = 1;
const SINGLE_IDENTITY_COUNT: usize = 1;

/// Input for one path reference in a single message under spec 11 B58.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathLabelInput {
    /// File path without line suffix (e.g. "src/main.rs", "C:\\work\\a\\lib.rs", "/tmp/report.md").
    pub path: String,
    /// Original line suffix as written (e.g. ":12", "#L12-L20"), empty when none.
    pub line_suffix: String,
    /// Non-path visible words from a Markdown link. When Some, B58 keeps these words.
    pub custom_words: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct PathIdentity {
    has_leading_slash: bool,
    segments: Vec<String>,
}

impl PathIdentity {
    fn from_path(path: &str) -> Self {
        Self {
            has_leading_slash: path.starts_with(is_separator),
            segments: normalized_path_segments(path),
        }
    }

    fn max_label_depth(&self) -> usize {
        // Count a leading slash as one extra root level only when segments match.
        self.segments
            .len()
            .saturating_add(usize::from(self.has_leading_slash))
    }

    fn suffix_label(&self, depth: usize) -> String {
        let start = self.segments.len().saturating_sub(depth);
        let joined = self
            .segments
            .get(start..)
            .unwrap_or_default()
            .join(SLASH_STR);
        if self.has_leading_slash && depth > self.segments.len() {
            format!("{SLASH}{joined}")
        } else {
            joined
        }
    }
}

fn is_separator(ch: char) -> bool {
    ch == SLASH || ch == BACKSLASH
}

/// Extract the file name (last non-empty path segment across '/' and '\\').
pub fn path_file_name(path: &str) -> &str {
    path.rsplit(is_separator)
        .find(|segment| !segment.is_empty())
        .unwrap_or_default()
}

/// Split a path into normalized segments for identity and folder suffix comparison.
pub fn normalized_path_segments(path: &str) -> Vec<String> {
    let trimmed = path.trim_end_matches(is_separator);
    if trimmed.is_empty() {
        return Vec::new();
    }
    let normalized = trimmed.replace(BACKSLASH, SLASH_STR);
    let non_empty: Vec<&str> = normalized
        .split(SLASH)
        .filter(|segment| !segment.is_empty())
        .collect();
    let leading_dots = non_empty
        .iter()
        .take_while(|segment| **segment == CURRENT_DIR)
        .count();
    let skip_count = leading_dots.min(non_empty.len().saturating_sub(SINGLE_IDENTITY_COUNT));
    non_empty
        .into_iter()
        .skip(skip_count)
        .map(str::to_string)
        .collect()
}

fn collect_unique_identities<'a>(
    inputs: &'a [PathLabelInput],
    identities: &'a [PathIdentity],
) -> HashMap<&'a str, Vec<&'a PathIdentity>> {
    let mut groups: HashMap<&'a str, Vec<&'a PathIdentity>> = HashMap::new();
    for (input, identity) in inputs.iter().zip(identities.iter()) {
        let file_name = path_file_name(&input.path);
        let group = groups.entry(file_name).or_default();
        if !group.contains(&identity) {
            group.push(identity);
        }
    }
    groups
}

fn shortest_unique_label(target: &PathIdentity, group: &[&PathIdentity]) -> String {
    let max_depth = group
        .iter()
        .map(|identity| identity.max_label_depth())
        .max()
        .unwrap_or(MIN_SUFFIX_DEPTH)
        .max(MIN_SUFFIX_DEPTH);
    for depth in MIN_SUFFIX_DEPTH..=max_depth {
        let candidate = target.suffix_label(depth);
        let collides = group
            .iter()
            .any(|other| *other != target && other.suffix_label(depth) == candidate);
        if !collides {
            return candidate;
        }
    }
    target.suffix_label(max_depth)
}

fn format_label(
    input: &PathLabelInput,
    identity: &PathIdentity,
    group: &[&PathIdentity],
) -> String {
    if let Some(words) = &input.custom_words {
        return words.clone();
    }
    let base = if group.len() <= SINGLE_IDENTITY_COUNT {
        path_file_name(&input.path).to_string()
    } else {
        shortest_unique_label(identity, group)
    };
    format!("{base}{}", input.line_suffix)
}

/// Compute the visible display label for each path reference in one message (spec 11 B58).
pub fn compute_path_labels(inputs: &[PathLabelInput]) -> Vec<String> {
    if inputs.is_empty() {
        return Vec::new();
    }
    let identities: Vec<PathIdentity> = inputs
        .iter()
        .map(|input| PathIdentity::from_path(&input.path))
        .collect();
    let groups = collect_unique_identities(inputs, &identities);
    inputs
        .iter()
        .zip(identities.iter())
        .map(|(input, identity)| {
            let file_name = path_file_name(&input.path);
            let group = groups.get(file_name).map(Vec::as_slice).unwrap_or_default();
            format_label(input, identity, group)
        })
        .collect()
}

#[cfg(test)]
#[path = "message_text_path_labels_tests.rs"]
mod tests;
