//! A small set of structure-preserving edits. Simulate supported primitives
//! on the observed literals only. Never compile project regexes or callbacks.
use super::{Example, decode_literal, identifier, scalar, trim};
use serde_json::{Value, json};

struct Split<'a> {
    delimiter: &'a str,
    quoted: &'a str,
    guard: Option<(&'a str, &'a str)>,
    method: &'a str,
    filters: bool,
}

fn split<'a>(param: &str, source: &'a str) -> Option<Split<'a>> {
    let (body, guard) = if let Some(test) = source.strip_prefix(&format!("{param}.includes(")) {
        let (quoted, rest) = test.split_once(") ? ")?;
        let (expression, other) = rest.rsplit_once(" : ")?;
        if other != "null" {
            return None;
        }
        (expression, Some((quoted, other)))
    } else {
        (source, None)
    };
    let call = body.strip_prefix(&format!("{param}.split("))?;
    let (quoted, rest) = call.split_once(')')?;
    let delimiter = scalar(quoted)?;
    if delimiter.is_empty() || delimiter.len() > 16 || guard.is_some_and(|(d, _)| d != quoted) {
        return None;
    }
    let tail = rest.strip_suffix(".filter(Boolean)").unwrap_or(rest);
    let method = if tail.is_empty() {
        ""
    } else {
        let callback = tail.strip_prefix(".map(")?.strip_suffix(')')?;
        let (name, expr) = callback.split_once("=>")?;
        let name = name.trim();
        if !identifier(name) {
            return None;
        }
        let method = expr.trim().strip_prefix(name)?;
        trim("", method)?;
        method
    };
    Some(Split {
        delimiter,
        quoted,
        guard,
        method,
        filters: tail != rest,
    })
}

// Permit one nested arrow only in a parsed split-and-trim expression.
pub(in crate::repair) fn supported(param: &str, body: &str) -> bool {
    (body.contains(".map(") && split(param, body).is_some())
        || line_operation(param, body).is_some()
}

impl Split<'_> {
    fn fields(&self, text: &str, filter: bool, pair: Option<bool>) -> Option<Value> {
        if self.guard.is_some() && !text.contains(self.delimiter) {
            return Some(Value::Null);
        }
        let parts: Vec<_> = match pair {
            Some(right) => {
                let (left, right) = if right {
                    text.split_once(self.delimiter)
                } else {
                    text.rsplit_once(self.delimiter)
                }?;
                vec![left, right]
            }
            None => text.split(self.delimiter).collect(),
        };
        let fields = parts
            .into_iter()
            .map(|s| trim(s, self.method))
            .collect::<Option<Vec<_>>>()?;
        Some(json!(
            fields
                .into_iter()
                .filter(|v| !filter || !v.is_empty())
                .collect::<Vec<_>>()
        ))
    }

    fn infer(
        &self,
        param: &str,
        body: &str,
        examples: &[Example<'_>],
        actual: &Value,
    ) -> Option<(&'static str, String)> {
        let input = examples.first()?.input.as_str()?;
        if self.fields(input, self.filters, None)?.ne(actual) {
            return None;
        }
        let matches = |filter, pair| {
            examples.iter().all(|e| {
                e.input
                    .as_str()
                    .and_then(|x| self.fields(x, filter, pair))
                    .as_ref()
                    == Some(&e.output)
            })
        };
        if self.filters && matches(false, None) {
            return Some((
                "Keep empty fields in their original positions",
                body.strip_suffix(".filter(Boolean)")?.into(),
            ));
        }
        let (guard, other) = self.guard?;
        if self.filters || input.matches(self.delimiter).count() < 2 {
            return None;
        }
        let leftmost = matches(false, Some(true));
        let rightmost = matches(false, Some(false));
        if leftmost == rightmost {
            return None;
        }
        let method = self.method;
        let find = if leftmost { "indexOf" } else { "lastIndexOf" };
        let index = format!("{param}.{find}({})", self.quoted);
        let width = self.delimiter.encode_utf16().count();
        Some((
            "Keep both fields, preserving separators inside a field",
            format!(
                "{param}.includes({guard}) ? [{param}.slice(0, {index}){method}, {param}.slice({index} + {width}){method}] : {other}"
            ),
        ))
    }
}

fn outer_pair(param: &str, body: &str, examples: &[Example<'_>], actual: &Value) -> Option<String> {
    let calls = body.strip_prefix(&format!("{param}.replaceAll("))?;
    let (a, b) = calls.split_once(", '').replaceAll(")?;
    let b = b.strip_suffix(", '')")?;
    let (left, right) = (scalar(a)?, scalar(b)?);
    let input = examples[0].input.as_str()?;
    if left.is_empty()
        || right.is_empty()
        || left == right
        || input.replace(left, "").replace(right, "") != actual.as_str()?
        || input.strip_prefix(left)?.strip_suffix(right)?.is_empty()
        || !examples.iter().any(|e| e.input == e.output)
    {
        return None;
    }
    for e in examples {
        let x = e.input.as_str()?;
        let expected = x
            .strip_prefix(left)
            .and_then(|s| s.strip_suffix(right))
            .unwrap_or(x);
        if expected != e.output.as_str()? {
            return None;
        }
    }
    let (start, end) = (left.encode_utf16().count(), right.encode_utf16().count());
    if left.ends_with(right) || right.starts_with(left) {
        return None;
    }
    Some(format!(
        "{param}.startsWith({a}) && {param}.endsWith({b}) ? {param}.slice({start}, -{end}) : {param}"
    ))
}

fn prefix(param: &str, body: &str, examples: &[Example<'_>], actual: &Value) -> Option<String> {
    let (start, rest) = body.split_once(".startsWith(")?;
    let (argument, tail) = rest.split_once(") ? null : ")?;
    let mark = scalar(argument)?;
    let method = start.strip_prefix(param)?;
    let retained = tail
        .strip_suffix(" || null")
        .unwrap_or(tail)
        .strip_prefix(param)?;
    if !actual.is_null()
        || mark.is_empty()
        || mark.len() > 8
        || !mark.bytes().all(|c| c.is_ascii_punctuation())
        || !trim(examples[0].input.as_str()?, method)?.starts_with(mark)
        || !examples
            .iter()
            .skip(1)
            .any(|e| e.output.is_null() && e.input.as_str().is_some_and(|s| !s.trim().is_empty()))
    {
        return None;
    }
    // Identify the shortest repeated marker that separates the examples.
    for times in 2..=4 {
        let next = mark.repeat(times);
        let check = |e: &Example<'_>| -> Option<bool> {
            let s = e.input.as_str()?;
            let value = trim(s, retained)?;
            let discard = trim(s, method)?.starts_with(&next)
                || (value.is_empty() && tail.ends_with(" || null"));
            Some(if discard {
                e.output.is_null()
            } else {
                e.output.as_str() == Some(value)
            })
        };
        if examples.iter().all(|e| check(e) == Some(true)) {
            let token = super::super::literal(&next, argument.chars().next()?)?;
            return Some(format!("{start}.startsWith({token}) ? null : {tail}"));
        }
    }
    None
}

// Recognize fixed line-ending operations. Reject arbitrary patterns.
fn line_operation<'a>(param: &str, body: &'a str) -> Option<(&'a str, bool)> {
    let base = body.strip_suffix(r".replace(/\r\n?/g, '\n')")?;
    let remove_bom = base == format!(r"{param}.replace(/^\uFEFF/, '')");
    (base == param || remove_bom).then_some((base, remove_bom))
}

fn separators(param: &str, body: &str, examples: &[Example<'_>], actual: &Value) -> Option<String> {
    let (base, remove_bom) = line_operation(param, body)?;
    let normalize = |s: &str| {
        let s = if remove_bom {
            s.strip_prefix('\u{feff}').unwrap_or(s)
        } else {
            s
        };
        s.replace("\r\n", "\n")
    };
    if !examples
        .iter()
        .any(|e| e.input.as_str().is_some_and(|s| s.contains("\r\n")))
        || normalize(examples[0].input.as_str()?).replace('\r', "\n") != actual.as_str()?
    {
        return None;
    }
    for ex in examples {
        if normalize(ex.input.as_str()?) != ex.output.as_str()? {
            return None;
        }
    }
    Some(format!(r"{base}.replace(/\r\n/g, '\n')"))
}

fn split_remainder(
    param: &str,
    body: &str,
    examples: &[Example<'_>],
    actual: &Value,
) -> Option<String> {
    let call = body.strip_prefix(&format!("{param}.split("))?;
    let (quoted, tail) = call.split_once(")[1]")?;
    let fallback = tail.trim_start().strip_prefix("??")?.trim();
    let fallback_value = super::primitive(fallback)?;
    if !(fallback_value.is_null() || fallback_value.is_string()) {
        return None;
    }
    let delimiter = decode_literal(quoted)?;
    let input = examples.first()?.input.as_str()?;
    if delimiter.is_empty() || delimiter.len() > 16 {
        return None;
    }
    let mut parts = input.splitn(3, &delimiter);
    let observed = parts.nth(1)?;
    if actual.as_str() != Some(observed) || parts.next().is_none() {
        return None;
    }
    // Absence takes the existing default. A present, empty tail remains "".
    for ex in examples {
        let tail = ex.input.as_str()?.split_once(&delimiter);
        let fits = match tail {
            Some((_, segment)) => ex.output.as_str() == Some(segment),
            None => ex.output == fallback_value,
        };
        if !fits {
            return None;
        }
    }
    let width = delimiter.encode_utf16().count();
    Some(format!(
        "{param}.includes({quoted}) ? {param}.slice({param}.indexOf({quoted}) + {width}) : {fallback}"
    ))
}

fn collapse_runs(
    param: &str,
    body: &str,
    examples: &[Example<'_>],
    actual: &Value,
) -> Option<String> {
    let args = body
        .strip_prefix(&format!("{param}.replaceAll("))?
        .strip_suffix(')')?;
    let (pair, single) = args.rsplit_once(", ")?;
    let repeated = scalar(pair)?;
    let replacement = scalar(single)?;
    let mut chars = replacement.chars();
    let symbol = chars.next()?;
    if !symbol.is_ascii_punctuation() || chars.next().is_some() || repeated != replacement.repeat(2)
    {
        return None;
    }
    let input = examples.first()?.input.as_str()?;
    if !input.contains(&replacement.repeat(3))
        || input.replace(repeated, replacement) != actual.as_str()?
    {
        return None;
    }
    for ex in examples {
        let mut collapsed = String::new();
        let mut in_run = false;
        for c in ex.input.as_str()?.chars() {
            if c != symbol || !in_run {
                collapsed.push(c);
            }
            in_run = c == symbol;
        }
        if ex.output.as_str() != Some(collapsed.as_str()) {
            return None;
        }
    }
    // A hex escape embeds a single ASCII character without introducing any
    // regex metacharacter from the project.
    Some(format!(
        r"{param}.replace(/\x{:02X}{{2,}}/g, {single})",
        u32::from(symbol)
    ))
}

pub(super) fn infer(
    param: &str,
    body: &str,
    examples: &[Example<'_>],
    actual: &Value,
) -> Option<(&'static str, String)> {
    if examples.len() < 2 || !examples.iter().all(|e| e.input.is_string()) {
        return None;
    }
    if let Some(parsed) = split(param, body) {
        return parsed.infer(param, body, examples, actual);
    }
    if let Some(change) = split_remainder(param, body, examples, actual) {
        return Some((
            "Preserve the entire remainder and its missing value",
            change,
        ));
    }
    if let Some(change) = collapse_runs(param, body, examples, actual) {
        return Some(("Collapse a complete run of the same punctuation", change));
    }
    if let Some(change) = outer_pair(param, body, examples, actual) {
        return Some(("Remove one matched outer pair only", change));
    }
    if let Some(change) = prefix(param, body, examples, actual) {
        return Some((
            "Use a prefix supported by the discarded and retained inputs",
            change,
        ));
    }
    separators(param, body, examples, actual)
        .map(|expr| ("Preserve standalone control characters", expr))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn propose(
        body: &str,
        before: Value,
        input: &str,
        expected: Value,
        arg: &str,
        output: Value,
    ) -> Option<String> {
        let examples = [
            Example {
                name: "load",
                input: json!(input),
                output: expected,
            },
            Example {
                name: "load",
                input: json!(arg),
                output,
            },
        ];
        infer("v", body, &examples, &before).map(|(_, edit)| edit)
    }
    #[test]
    fn segmented_values_need_unambiguous_and_consistent_evidence() {
        let code = "v.includes('✨') ? v.split('✨').map(part => part.trim()) : null";
        let check = |output| {
            propose(
                code,
                json!(["a", "b", "c"]),
                " a ✨ b✨c ",
                json!(["a", "b✨c"]),
                " d✨e",
                output,
            )
        };
        assert_eq!(
            check(json!(["d", "e"])).unwrap(),
            "v.includes('✨') ? [v.slice(0, v.indexOf('✨')).trim(), v.slice(v.indexOf('✨') + 1).trim()] : null"
        );
        assert!(check(json!([" d", "e"])).is_none());
        assert!(
            propose(
                "v.split('|').filter(Boolean)",
                json!(["a", "b"]),
                "a||b",
                json!(["a", "", "b"]),
                "x|y",
                json!(["x", "y"])
            )
            .is_some()
        );
        for invalid in [
            "v.map(e => run(e))",
            "v.split('a').map(x => x.trim()).sort()",
            "v.split('a').map(x => y.trim())",
            "v.split('a').map(x => x.trim() && call())",
        ] {
            assert!(!supported("v", invalid), "{invalid}");
        }
    }
    #[test]
    fn distinguishes_markers_and_escaped_control_characters() {
        let outer = "v.replaceAll('«', '').replaceAll('»', '')";
        let check = |s| propose(outer, json!("ab"), "«a«b»»", json!("a«b»"), "ok", json!(s));
        assert!(check("ok").unwrap().contains("slice(1, -1)"));
        assert!(check("other").is_none());
        let guard = "v.trimStart().startsWith('!') ? null : v.trim() || null";
        assert!(
            propose(
                guard,
                Value::Null,
                " !a",
                json!("!a"),
                " !!skip",
                Value::Null
            )
            .unwrap()
            .contains("startsWith('!!')")
        );
        assert!(
            propose(
                guard,
                Value::Null,
                " !a",
                json!("!a"),
                " ?skip",
                Value::Null
            )
            .is_none()
        );
        let case = r"v.replace(/\r\n?/g, '\n')";
        assert_eq!(
            propose(
                case,
                json!("z\n"),
                "z\r",
                json!("z\r"),
                "n\r\n",
                json!("n\n")
            )
            .unwrap(),
            r"v.replace(/\r\n/g, '\n')"
        );
        assert!(
            propose(
                case,
                json!("z\n"),
                "z\r",
                json!("z\r"),
                "n\r\n",
                json!("n\r\n")
            )
            .is_none()
        );
    }

    #[test]
    fn retained_split_tail_distinguishes_missing_from_empty() {
        let check = |body, arg, output| {
            propose(
                body,
                json!("payload"),
                "header\npayload\n ",
                json!("payload\n "),
                arg,
                output,
            )
        };
        let line = r"v.split('\n')[1] ?? null";
        let guarded = r"v.includes('\n') ? v.slice(v.indexOf('\n') + 1) : null";
        assert_eq!(
            check(line, "no header", Value::Null).as_deref(),
            Some(guarded)
        );
        assert_eq!(check(line, "header\n", json!("")).as_deref(), Some(guarded));
        assert!(check(line, "header\n", Value::Null).is_none());
        assert!(check(r"v.split('\n')[1] ?? handle()", "header\n", json!("")).is_none());
        assert_eq!(
            propose(
                r"v.split('\uD83D\uDCA1')[1] ?? 'missing'",
                json!("left"),
                "head💡left💡right",
                json!("left💡right"),
                "head",
                json!("missing"),
            )
            .as_deref(),
            Some(
                r"v.includes('\uD83D\uDCA1') ? v.slice(v.indexOf('\uD83D\uDCA1') + 2) : 'missing'"
            )
        );
    }

    #[test]
    fn collapse_run_inference_escapes_punctuation_and_preserves_other_text() {
        let check = |body, expected| {
            propose(
                body,
                json!("a..b.c"),
                "a...b.c",
                json!("a.b.c"),
                "x..☁...y",
                expected,
            )
        };
        let body = "v.replaceAll('..', '.')";
        assert_eq!(
            check(body, json!("x.☁.y")).as_deref(),
            Some(r"v.replace(/\x2E{2,}/g, '.')")
        );
        assert!(check(body, json!("x☁y")).is_none());
        assert!(check("v.replaceAll('..', get())", json!("x.☁.y")).is_none());
    }
}
