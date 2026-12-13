//! Parse a single user-specified edit target without interpreting model output.
use super::any;

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Target {
    Unspecified,
    Specified(String),
    Clarify,
}

fn normalize(path: &str) -> Option<String> {
    let path = path.replace('\\', "/");
    let path = path.trim_start_matches("./");
    if path.is_empty()
        || path.len() > 4096
        || path.contains([':', '*', '?', '"', '|', '<', '>', '\0'])
        || path.chars().any(char::is_control)
        || path
            .split('/')
            .any(|p| matches!(p, "" | "." | "..") || p.trim() != p || p.ends_with('.'))
    {
        return None;
    }
    Some(path.to_lowercase())
}

fn looks_like_file(path: &str) -> bool {
    let name = path.rsplit(['/', '\\']).next().unwrap_or_default();
    matches!(
        name,
        "dockerfile" | "makefile" | "license" | "readme" | "cargo.lock"
    ) || path.contains(['/', '\\'])
        || name.rsplit_once('.').is_some_and(|(_, ext)| {
            ext.chars().any(char::is_alphabetic)
                && ext
                    .chars()
                    .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_'))
        })
}

// A quoted path is one token even when it contains spaces. Keep the Korean
// particle on that token. Match only an explicit restriction, never a path
// mentioned in an example or a string literal without one.
fn tokens(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut word = String::new();
    let mut end = None;
    for ch in text.chars() {
        if let Some(stop) = end {
            if ch == stop {
                end = None;
            } else {
                word.push(ch);
            }
        } else if word.is_empty() && matches!(ch, '"' | '\'' | '\x60' | '“' | '‘') {
            end = Some(match ch {
                '“' => '”',
                '‘' => '’',
                c => c,
            });
        } else if ch.is_whitespace() || matches!(ch, ',' | '(' | ')' | ';' | '，') {
            if !word.is_empty() {
                out.push(std::mem::take(&mut word));
            }
        } else {
            word.push(ch);
        }
    }
    if !word.is_empty() {
        out.push(word);
    }
    out
}

pub(super) fn extract(text: &str, answering: bool) -> Target {
    let words = tokens(text);
    let mut selected = None;
    let mut conflict = false;
    let mut remember = |candidate: &str| {
        let Some(path) = normalize(candidate) else {
            conflict = true;
            return;
        };
        if selected.as_ref().is_some_and(|prev| *prev != path) {
            conflict = true;
        }
        selected = Some(path);
    };
    let edit_verb =
        |s: &str| matches!(s, "edit" | "modify" | "change" | "fix" | "update" | "patch");
    for (i, token) in words.iter().enumerate() {
        let token = token.trim_end_matches(['.', '!', '?', '。']);
        let prev = |n: usize| {
            i.checked_sub(n)
                .and_then(|j| words.get(j))
                .map_or("", String::as_str)
        };
        let next = words.get(i + 1).map_or("", String::as_str);
        let path = token.rsplit_once('만').and_then(|(path, rest)| {
            (rest.is_empty()
                || rest == "을"
                || ["수정", "고쳐", "바꿔", "변경"]
                    .iter()
                    .any(|s| rest.starts_with(s)))
            .then_some(path)
        });
        if let Some(path) = path.filter(|path| looks_like_file(path)) {
            remember(path);
        } else if (next == "만"
            || next == "only"
            || next == "only."
            || (prev(1) == "only" && edit_verb(prev(2)))
            || (prev(2) == "only" && edit_verb(prev(1)))
            || (prev(1) == "file" && prev(2) == "only" && edit_verb(prev(3)))
            || (answering && words.len() == 1))
            && looks_like_file(token)
        {
            remember(token);
        }
    }
    if conflict {
        Target::Clarify
    } else if let Some(path) = selected {
        Target::Specified(path)
    } else if any(
        &text.split_whitespace().collect::<String>(),
        &["중하나만", "둘중", "그파일만", "oneofthetwo"],
    ) {
        Target::Clarify
    } else {
        Target::Unspecified
    }
}

pub(super) fn matches_path(target: &str, proposed: &str) -> bool {
    normalize(proposed).as_deref() == Some(target)
}
