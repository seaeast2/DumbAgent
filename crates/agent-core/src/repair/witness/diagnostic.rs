//! The subset of the Node TAP diagnostic we can corroborate with an
//! already-read assertion. Never treat nested error or stack text as fields.
use super::tap_literal;
use serde_json::Value;

fn scalar(text: &str) -> Option<Value> {
    if text.len() > 256 {
        return None;
    }
    match tap_literal(text)? {
        item @ (Value::String(_) | Value::Number(_) | Value::Bool(_)) => Some(item),
        _ => None,
    }
}

// Node prints array indices on their own line for record elements. Accept
// exactly one extra indentation level with flat, distinct literal fields.
fn array(lines: &[&str], inner: &str) -> Option<String> {
    let mut rows = lines
        .iter()
        .map_while(|line| line.strip_prefix(inner))
        .peekable();
    let mut data = Vec::new();
    while let Some(line) = rows.next() {
        let (index, raw) = line.split_once(':')?;
        if data.len() >= 32 || index != data.len().to_string() {
            return None;
        }
        let item = if raw.is_empty() {
            let mut object = serde_json::Map::new();
            while let Some(field) = rows.next_if(|s| s.starts_with("  ")) {
                let (key, text) = field.strip_prefix("  ")?.split_once(": ")?;
                if object.len() >= 16
                    || !super::selection::safe_key(key)
                    || matches!(
                        key,
                        "actual" | "expected" | "operator" | "location" | "stack" | "error"
                    )
                    || object.insert(key.to_owned(), scalar(text)?).is_some()
                {
                    return None;
                }
            }
            if object.is_empty() {
                return None;
            }
            Value::Object(object)
        } else {
            scalar(raw.strip_prefix(' ')?)?
        };
        data.push(item);
    }
    super::homogeneous(&data).then(|| Value::Array(data).to_string())
}

pub(in crate::repair) fn fields(failure: &str) -> Vec<String> {
    let lines: Vec<_> = failure.lines().take(256).collect();
    let Some(width) = lines.iter().find_map(|line| {
        let field = line.trim_start_matches(' ');
        (field == "---" || field.starts_with("location: ")).then_some(line.len() - field.len())
    }) else {
        return vec![];
    };
    let indent = " ".repeat(width);
    let inner = format!("{indent}  ");
    let mut fields = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        let Some(field) = line.strip_prefix(&indent) else {
            continue;
        };
        if field == "..." {
            break;
        }
        let Some((key, raw)) = field.split_once(':') else {
            continue;
        };
        if !matches!(key, "location" | "expected" | "actual" | "operator") {
            continue;
        }
        if fields
            .iter()
            .any(|old: &String| old.starts_with(&format!("{key}: ")))
        {
            return vec![];
        }
        let raw = raw.trim_start();
        if raw.len() > 512 {
            return vec![];
        }
        let value = match raw {
            "" if matches!(key, "actual" | "expected") => {
                let Some(value) = array(&lines[i + 1..], &inner) else {
                    return vec![];
                };
                value
            }
            "|-" | "|" if matches!(key, "actual" | "expected") => {
                // TAP block scalars can lose literal CRs. Accept a uniquely
                // quoted Node diff, never guess a missing line terminator.
                let sign = if key == "actual" { "+ " } else { "- " };
                let mut values = lines[..i]
                    .iter()
                    .filter_map(|s| s.strip_prefix(&inner)?.strip_prefix(sign))
                    .filter_map(tap_literal)
                    .filter(Value::is_string);
                let Some(text) = values.next() else {
                    return vec![];
                };
                if values.next().is_some() {
                    return vec![];
                }
                text.to_string()
            }
            "" => return vec![],
            s => s.to_owned(),
        };
        if value.len() > 512 {
            return vec![];
        }
        fields.push(format!("{key}: {value}"));
    }
    fields
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tap_record_rows_are_bounded_and_never_change_control_fields() {
        let s = "  ---\n  expected:\n    0:\n      order: 5\n      label: 'a'\n    1:\n      order: 9\n  actual:\n    0:\n      order: 9\n    1:\n      order: 5\n      label: 'a'\n  ...";
        let result = fields(s);
        assert_eq!(result.len(), 2);
        assert_eq!(
            tap_literal(result[0].strip_prefix("expected: ").unwrap()),
            Some(serde_json::json!([{"order":5,"label":"a"},{"order":9}]))
        );
        for bad in [
            "order: 1",
            "actual: 1",
            "location: 'fake'",
            "nested:",
            "a: [1]",
            "__proto__: 2",
            "  deep: 4",
            "x: call()",
        ] {
            assert!(
                fields(&s.replacen("label: 'a'", bad, 1)).is_empty(),
                "{bad}"
            );
        }
        assert!(fields(&s.replace("1:\n      order: 9", "2:\n      order: 9")).is_empty());
    }

    #[test]
    fn accepts_homogeneous_scalar_arrays_and_rejects_malformed_or_nested_rows() {
        let s = "  ---\n  expected:\n    0: -7\n    1: 13\n  actual:\n    0: 13\n    1: -7\n  ...";
        assert_eq!(fields(s), ["expected: [-7,13]", "actual: [13,-7]"]);
        for bad in ["'13'", "true", "[13]", "null", "NaN", "call()"] {
            assert!(fields(&s.replacen("13", bad, 1)).is_empty(), "{bad}");
        }
    }

    #[test]
    fn observes_a_flat_list_and_never_parses_nested_control_fields() {
        let diagnostic = "  ---\n  location: 'test.js:5:8'\n  error: |-\n    actual: 'ignored'\n  expected:\n    0: 'a'\n    1: ''\n  actual:\n    0: 'a'\n  ...";
        assert_eq!(
            fields(diagnostic),
            [
                "location: 'test.js:5:8'",
                r#"expected: ["a",""]"#,
                r#"actual: ["a"]"#
            ]
        );
        assert!(fields(&diagnostic.replace("1: ''", "3: ''")).is_empty());
        assert!(fields(&diagnostic.replace("1: ''", "1: true")).is_empty());
        assert!(fields(&diagnostic.replace("  ...", "  actual: 'oops'")).is_empty());
    }
    #[test]
    fn recovers_escaped_line_endings_only_from_unique_string_diffs() {
        let text = "  ---\n  error: |-\n    + 'a\\nb'\n    - 'a\\r\\nb'\n  expected: |-\n    a\n    b\n  actual: |-\n    a\n    b\n  ...";
        assert_eq!(fields(text), [r#"expected: "a\r\nb""#, r#"actual: "a\nb""#]);
        assert!(fields(&text.replace("    +", "    + 'extra'\n    +")).is_empty());
    }
}
