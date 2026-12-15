//! Restricted edits inferred from observed input/output examples. No JS
//! execution, regular-expression compilation, or filesystem access.
use super::{field, scalar};
use serde_json::Value;

mod arithmetic;
pub(super) mod diagnostic;
mod numeric;
pub(super) mod operations;
pub(super) mod segments;
mod selection;

// Keep operators in the source separate from punctuation inside quoted
// literals. In particular a slash pair inside a string isn't a comment.
fn operators(body: &str) -> Option<String> {
    let mut shape = String::with_capacity(body.len());
    let mut quote = None;
    let mut escaped = false;
    for c in body.chars() {
        if matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}' | '\0') {
            return None;
        }
        if let Some(q) = quote {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == q {
                quote = None;
            }
            shape.push(' ');
        } else if matches!(c, '\'' | '"') {
            quote = Some(c);
            shape.push(' ');
        } else {
            shape.push(c);
        }
    }
    quote.is_none().then_some(shape)
}

pub(super) fn simple_expression(body: &str) -> bool {
    operators(body).is_some_and(|s| {
        !s.contains(['{', '}', '\u{60}', ';', '\\'])
            && !["=>", "//", "/*", "*/"].iter().any(|op| s.contains(op))
    })
}

pub(super) fn conjunction(body: &str) -> bool {
    operators(body).is_some_and(|s| {
        !s.contains(['?', '|', '!']) && s.split("&&").count() == body.split("&&").count()
    })
}

pub(super) fn number(s: &str) -> bool {
    matches!(serde_json::from_str::<Value>(s), Ok(Value::Number(n)) if n.as_f64().is_some_and(f64::is_finite))
}

// Only accept a single literal argument and literal expectation, never JS
// expressions. The JSON parser handles escaped controls and ')' in strings.
fn atom(s: &str) -> Option<(Value, &str)> {
    let s = s.trim_start();
    // A closing parenthesis isn't a JSON stream delimiter after a number,
    // null or boolean. Isolate the token first, keeping the JS delimiter.
    if !s.starts_with(['"', '[', '{']) {
        let end = s.find(')').unwrap_or(s.len());
        let value: Value = serde_json::from_str(s[..end].trim_end()).ok()?;
        return (!value.is_object() && !value.is_array()).then_some((value, &s[end..]));
    }
    let mut stream = serde_json::Deserializer::from_str(s).into_iter::<Value>();
    let value = stream.next()?.ok()?;
    let raw = &s[..stream.byte_offset()];
    if raw.len() > 512 || !literal_shape(&value, raw) {
        return None;
    }
    Some((value, s[stream.byte_offset()..].trim_start()))
}

// One homogeneous list, a flat record or a lookup pair (list + scalar).
// Count all keys so a repeated member lost by serde_json cannot become
// evidence for a replacement.
fn literal_shape(value: &Value, raw: &str) -> bool {
    let values = match value {
        Value::Array(items) => {
            if items.len() > 32 || (!items.is_empty() && !homogeneous(items)) {
                return false;
            }
            items.as_slice()
        }
        v => std::slice::from_ref(v),
    };
    let mut keys = 0;
    let mut records = false;
    for v in values {
        match v {
            Value::Array(_) => return false,
            Value::Object(fields) => {
                records = true;
                if fields.len() > 16
                    || fields.iter().any(|(k, item)| {
                        !identifier(k)
                            || !raw.contains(&format!("\"{k}\""))
                            || item.is_object()
                            || item.as_array().is_some_and(|list| {
                                !value.is_object()
                                    || fields.len() != 2
                                    || !fields
                                        .values()
                                        .any(|v| v.is_string() || v.is_number() || v.is_boolean())
                                    || list.len() > 32
                                    || (!list.is_empty() && !homogeneous(list))
                                    || list.iter().any(|v| v.is_array() || v.is_object())
                            })
                    })
                {
                    return false;
                }
                keys += fields.len();
            }
            _ => {}
        }
    }
    !records || (raw.matches(':').count() == keys && !raw.contains("\\u"))
}

fn homogeneous(items: &[Value]) -> bool {
    items.first().is_some_and(|first| {
        !first.is_null()
            && !first.is_array()
            && items
                .iter()
                .all(|item| std::mem::discriminant(first) == std::mem::discriminant(item))
    })
}

fn identifier(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with(|c: char| c.is_ascii_digit())
        && !matches!(name, "__proto__" | "prototype" | "constructor")
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'$'))
}

struct Example<'a> {
    name: &'a str,
    input: Value,
    output: Value,
}

fn assertion(line: &str) -> Option<Example<'_>> {
    let (_, call) = line.split_once("assert.")?;
    let (cmp, args) = call.split_once('(')?;
    if !matches!(
        cmp,
        "equal" | "strictEqual" | "deepEqual" | "deepStrictEqual"
    ) {
        return None;
    }
    let (name, rest) = args.split_once('(')?;
    let name = name.trim();
    if name.is_empty()
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'$'))
    {
        return None;
    }
    let (input, rest) = atom(rest)?;
    let (output, rest) = atom(rest.strip_prefix(')')?.trim_start().strip_prefix(',')?)?;
    rest.strip_prefix(')')?;
    // literal_shape already bounds homogeneous, flat records. Object arrays
    // need structural equality, never reference equality.
    if output.is_object()
        || (output
            .as_array()
            .is_some_and(|list| list.first().is_some_and(Value::is_object))
            && !(matches!(cmp, "deepEqual" | "deepStrictEqual") && input.is_array()))
    {
        return None;
    }
    Some(Example {
        name,
        input,
        output,
    })
}

pub(super) fn boundary(line: &str, n: &str) -> bool {
    // Some existing unit observations use JS single quoted expectations.
    if let Some(ex) = assertion(line) {
        return ex.input.as_f64().is_some_and(|x| n.parse::<f64>() == Ok(x));
    }
    line.contains(&format!("({n})"))
}

fn tap_literal(s: &str) -> Option<Value> {
    if s == "~" {
        return Some(Value::Null);
    }
    if let Some(text) = scalar(s) {
        return Some(Value::String(text.into()));
    }
    if let Some(text) = s.strip_prefix('\'').and_then(|x| x.strip_suffix('\''))
        && !text.contains(['\'', '"'])
    {
        return serde_json::from_str(&format!("\"{text}\"")).ok();
    }
    let (v, tail) = atom(s)?;
    tail.is_empty().then_some(v)
}

fn primitive(s: &str) -> Option<Value> {
    if let Some(content) = scalar(s) {
        return Some(Value::String(content.to_owned()));
    }
    if matches!(s, "true" | "false" | "null") || number(s) {
        return serde_json::from_str(s).ok();
    }
    None
}

fn literal_change(param: &str, body: &str, ex: &Example<'_>, actual: &Value) -> Option<String> {
    // Visit only a chain of exact equality lookups. Touch the return
    // position of the matching key, even when several entries share a value.
    let mut rest = body;
    while !rest.is_empty() {
        let after = rest
            .strip_prefix(param)?
            .trim_start()
            .strip_prefix("===")?
            .trim_start();
        let (key, branches) = after.split_once('?')?;
        let key = primitive(key.trim())?;
        let (then, otherwise) = branches.split_once(':')?;
        let token = then.trim();
        let value = primitive(token)?;
        if key == ex.input {
            if &value != actual || value == ex.output {
                return None;
            }
            let replacement = match (&value, &ex.output) {
                (Value::Bool(_), Value::Bool(_)) | (Value::Number(_), Value::Number(_)) => {
                    ex.output.to_string()
                }
                (Value::String(_), Value::String(data)) => {
                    super::literal(data, token.chars().next()?)?
                }
                _ => return None,
            };
            let pos = body.len() - branches.len() + then.len() - then.trim_start().len();
            return Some(format!(
                "{}{}{}",
                &body[..pos],
                replacement,
                &body[pos + token.len()..]
            ));
        }
        rest = otherwise.trim_start();
    }
    None
}

// ECMAScript trim includes BOM and excludes NEXT LINE.
fn js_space(c: char) -> bool {
    c == '\u{feff}' || (c != '\u{85}' && c.is_whitespace())
}

fn trim<'a>(s: &'a str, method: &str) -> Option<&'a str> {
    match method {
        "" => Some(s),
        ".trim()" => Some(s.trim_matches(js_space)),
        ".trimStart()" => Some(s.trim_start_matches(js_space)),
        ".trimEnd()" => Some(s.trim_end_matches(js_space)),
        _ => None,
    }
}

fn split_edit(param: &str, body: &str, actual: &Value, examples: &[Example<'_>]) -> Option<String> {
    let fail = examples.first()?;
    let (before, after) = (actual.as_str()?, fail.output.as_str()?);
    let guard = format!("{param}.includes(");
    let (expression, fallback) = if let Some(rest) = body.strip_prefix(&guard) {
        let (delimiter, branches) = rest.split_once(") ? ")?;
        let (main, fallback) = branches.rsplit_once(" : ")?;
        if !matches!(fallback, "null" | "undefined") && scalar(fallback).is_none() {
            return None;
        }
        (main, Some((delimiter, fallback)))
    } else {
        (body, None)
    };
    let call = expression.strip_prefix(&format!("{param}.split("))?;
    let (delimiter, tail) = call.split_once(')')?;
    let decoded = decode_literal(delimiter)?;
    let sep = decoded.as_str();
    if sep.is_empty()
        || sep.contains(['(', ')'])
        || !after.contains(sep)
        || fallback.is_some_and(|(d, _)| d != delimiter)
    {
        return None;
    }
    let (index, tail) = if let Some(t) = tail.strip_prefix("[0]") {
        (0, t)
    } else {
        (1, tail.strip_prefix("[1]")?)
    };
    let method = match tail {
        "" | ".trim()" | ".trimStart()" | ".trimEnd()" => tail,
        _ => return None,
    };
    let input = fail.input.as_str()?;
    if input.matches(sep).count() < 2 || trim(input.split(sep).nth(index)?, method)? != before {
        return None;
    }
    let keep_right = index == 1;
    for ex in examples {
        let arg = ex.input.as_str()?;
        let segment = match (keep_right, arg.contains(sep)) {
            (true, true) => arg.split_once(sep)?.1,
            (false, true) => arg.rsplit_once(sep)?.0,
            (_, false) if fallback.is_none() && !keep_right => arg,
            // A missing separator can produce null. It must never be
            // conflated with a present separator followed by an empty tail.
            (_, false) if fallback.and_then(|(_, f)| primitive(f)).as_ref() == Some(&ex.output) => {
                continue;
            }
            _ => return None,
        };
        if trim(segment, method)? != ex.output.as_str()? {
            return None;
        }
    }
    let retained = if keep_right {
        format!(
            "{param}.slice({param}.indexOf({delimiter}) + {}){method}",
            sep.encode_utf16().count()
        )
    } else {
        format!("{param}.slice(0, {param}.lastIndexOf({delimiter})){method}")
    };
    let missing = match fallback {
        Some((_, f)) => f.to_string(),
        None if !keep_right => format!("{param}{method}"),
        None => return None,
    };
    Some(format!("{guard}{delimiter}) ? {retained} : {missing}"))
}

fn string_edit(
    param: &str,
    body: &str,
    before: Option<&str>,
    after: &str,
    examples: &[(&str, &str)],
) -> Option<(&'static str, String)> {
    let (input, _) = *examples.first()?;
    // Require both a retained occurrence and an independent, discarded
    // occurrence at an edge. An arbitrary substring isn't a comment marker.
    if let Some(rest) = body.strip_prefix(&format!("{param}.includes("))
        && let Some((quoted, tail)) = rest.split_once(')')
        && let Some(mark) = scalar(quoted)
        && !mark.is_empty()
        && input.contains(mark)
        && after.contains(mark)
        && (after == input.trim_matches(js_space) || after == input)
        && tail.trim_start().starts_with("? null :")
    {
        let positive = examples
            .iter()
            .skip(1)
            .filter(|(x, y)| x.contains(mark) && *x != *y)
            .collect::<Vec<_>>();
        if !positive.is_empty()
            && positive
                .iter()
                .all(|(x, y)| y.is_empty() && x.trim_start().starts_with(mark))
            && examples
                .iter()
                .all(|(x, y)| x.trim_start().starts_with(mark) == y.is_empty())
        {
            let expr = format!("{param}.trimStart().startsWith({quoted}){tail}");
            return Some((
                "Recognize the marker only at the first non-space character",
                expr,
            ));
        }
    }
    let actual = before?;
    if input == after
        && let Some(call) = body.strip_prefix(&format!("{param}.replaceAll("))
        && let Some((quoted, empty)) = call.strip_suffix(')')?.rsplit_once(',')
        && scalar(empty.trim()) == Some("")
        && let Some(mark) = decode_literal(quoted.trim())
        && !mark.is_empty()
        && mark.encode_utf16().count() <= 16
        && input.replace(&mark, "") == actual
        && input != actual
    {
        let count = mark.encode_utf16().count();
        let left = examples
            .iter()
            .all(|(x, y)| x.strip_prefix(&mark).unwrap_or(x) == *y);
        let right = examples
            .iter()
            .all(|(x, y)| x.strip_suffix(&mark).unwrap_or(x) == *y);
        if left != right && examples.iter().any(|(x, y)| x != y) {
            let (guard, range) = if left {
                ("startsWith", count.to_string())
            } else {
                ("endsWith", format!("0, -{count}"))
            };
            return Some((
                "Remove a marker at one edge, preserving embedded occurrences",
                format!("{param}.{guard}({quoted}) ? {param}.slice({range}) : {param}"),
            ));
        }
    }
    // Demonstrated line terminators only, never turn an arbitrary slice
    // into unconditional whitespace stripping.
    if body == format!("{param}.slice(0, -1)") || body == format!("{param}.slice(0,-1)") {
        fn strip(x: &str) -> Option<&str> {
            x.strip_suffix("\r\n").or_else(|| x.strip_suffix('\n'))
        }
        if input.strip_suffix('\n') == Some(actual)
            && strip(input) == Some(after)
            && examples.iter().all(|(x, y)| strip(x).unwrap_or(x) == *y)
            && examples.iter().any(|(x, y)| !x.is_empty() && x == y)
        {
            return Some((
                "Consume one LF or CRLF, keeping unterminated input intact",
                format!(r"{param}.replace(/\r?\n$/, '')"),
            ));
        }
    }
    for old in [".trim()", ".trimEnd()", ".trimStart()", ""] {
        if body != format!("{param}{old}") || trim(input, old) != Some(actual) {
            continue;
        }
        let hits = [".trim()", ".trimStart()", ".trimEnd()", ""]
            .into_iter()
            .filter(|new| *new != old && examples.iter().all(|(x, y)| trim(x, new) == Some(*y)))
            .collect::<Vec<_>>();
        if let [method] = hits.as_slice() {
            return Some((
                "Remove whitespace only on the demonstrated side",
                format!("{param}{method}"),
            ));
        }
    }
    None
}

fn decode_literal(s: &str) -> Option<String> {
    let q = s.chars().next()?;
    let content = s.strip_prefix(q)?.strip_suffix(q)?;
    if !matches!(q, '\'' | '"') || content.contains(['\'', '"']) {
        return None;
    }
    serde_json::from_str(&format!("\"{content}\"")).ok()
}

fn assertions<'a>(facts: &'a str, tests: &'a str) -> Option<Vec<Example<'a>>> {
    let fail = assertion(field(facts, "assertion: ")?)?;
    let expected = tap_literal(field(facts, "expected: ")?)?;
    if expected != fail.output {
        return None;
    }
    let name = fail.name;
    let mut related = vec![fail];
    let mut matched = false;
    for item in tests
        .lines()
        .filter_map(assertion)
        .filter(|ex| ex.name == name)
    {
        if let Some(previous) = related.iter().find(|other| other.input == item.input) {
            if previous.output != item.output {
                return None;
            }
            matched |= item.input == related[0].input;
        } else {
            related.push(item);
        }
    }
    if !matched {
        return None;
    }
    Some(related)
}

fn observations<'a>(facts: &'a str, tests: &'a str) -> Option<(Vec<Example<'a>>, Value)> {
    let actual = tap_literal(field(facts, "actual: ")?)?;
    let related = assertions(facts, tests)?;
    (actual != related[0].output).then_some((related, actual))
}

// Present corroborated input/output examples in the repair request.
// Bound the data separately from the diagnostic text.
pub(super) fn samples(facts: &str, tests: &str) -> Option<Value> {
    let (examples, actual) = observations(facts, tests)?;
    let mut output = Vec::new();
    let mut total = 0;
    for (i, example) in examples.iter().take(4).enumerate() {
        let mut row =
            serde_json::json!({"example":i+1,"input":example.input,"expected":example.output});
        if i == 0 {
            row["actual"] = actual.clone();
        }
        total += row.to_string().len();
        if total > 800 {
            break;
        }
        output.push(row);
    }
    (!output.is_empty()).then_some(Value::Array(output))
}

pub(super) fn rounding_choices(
    param: &str,
    body: &str,
    facts: &str,
    tests: &str,
) -> Option<Vec<(&'static str, String)>> {
    let (examples, actual) = observations(facts, tests)?;
    arithmetic::rounding_choices(param, body, &examples, &actual)
}

pub(super) fn infer(
    param: &str,
    body: &str,
    facts: &str,
    tests: &str,
) -> Option<(&'static str, String)> {
    // A diagnostic may quote a lone UTF-16 unit. It cannot be decoded as
    // a JSON string, so verify the exact unit separately, without replacing it.
    if let Some(unit) = operations::surrogate(field(facts, "actual: ")?) {
        return operations::code_point(param, body, &assertions(facts, tests)?, unit);
    }
    let (related, actual) = observations(facts, tests)?;
    let fail = &related[0];
    if let Some(edit) = numeric::infer(param, body, &related, &actual)
        .or_else(|| arithmetic::infer(param, body, &related, &actual))
        .or_else(|| selection::infer(param, body, &related, &actual))
        .or_else(|| segments::infer(param, body, &related, &actual))
        .or_else(|| operations::infer(param, body, &related, &actual))
    {
        return Some(edit);
    }
    if let Some(code) = literal_change(param, body, fail, &actual) {
        return Some(("Update only the value of the matched lookup key", code));
    }
    // A falsy value may be explicitly configured. Only propose nullish
    // coalescing if an independent example demonstrates the missing case.
    if let Some(fallback) = body
        .strip_prefix(param)
        .and_then(|s| s.trim_start().strip_prefix("||"))
        .and_then(|s| primitive(s.trim()))
        && fallback == actual
        && fail.input == fail.output
        && (fail.input == false || fail.input == "" || fail.input.as_f64() == Some(0.0))
        && related
            .iter()
            .any(|e| e.input.is_null() && e.output == fallback)
        && related.iter().all(|e| {
            if e.input.is_null() {
                e.output == fallback
            } else {
                e.output == e.input
            }
        })
    {
        return Some((
            "Use the default only for missing values",
            body.replacen("||", "??", 1),
        ));
    }
    if related.len() >= 2
        && let Some(edit) = split_edit(param, body, &actual, &related)
    {
        return Some((
            "Keep nested separators within the selected text. Preserve the missing-delimiter fallback and trimming.",
            edit,
        ));
    }
    let input = fail.input.as_str()?;
    let after = fail.output.as_str()?;
    let mut examples = vec![(input, after)];
    for ex in &related {
        if let Some(x) = ex.input.as_str()
            && ex.input != fail.input
        {
            let y = if ex.output.is_null() && body.contains("? null :") {
                ""
            } else {
                ex.output.as_str()?
            };
            examples.push((x, y));
        }
    }
    string_edit(param, body, actual.as_str(), after, &examples)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn guarded_split_preserves_typed_fallback_and_trim_semantics() {
        let line = r#"assert.equal(f("name💡 x💡y "), "x💡y");"#;
        let facts = format!("assertion: {line}\nexpected: 'x💡y'\nactual: 'x'");
        let body = "s.includes('💡') ? s.split('💡')[1].trim() : null";
        let choose =
            |body, other| infer("s", body, &facts, &format!("{line}\n{other}")).map(|x| x.1);
        let missing = r#"assert.equal(f("plain"),null);"#;
        assert_eq!(
            choose(body, missing).as_deref(),
            Some("s.includes('💡') ? s.slice(s.indexOf('💡') + 2).trim() : null")
        );
        for wrong in [
            r#"assert.equal(f("plain"),"");"#,
            r#"assert.equal(f("name💡"),null);"#,
            r#"assert.equal(f("name💡\u0085"),"");"#,
            r#"assert.equal(f("name💡a💡b"),"a");"#,
            r#"assert.equal(f(3),null);"#,
            "",
        ] {
            assert!(choose(body, wrong).is_none(), "{wrong}");
        }
        assert!(choose(body, r#"assert.equal(f("name💡\ufeff"),"");"#).is_some());
        assert!(choose("s.includes('x') ? s.split('💡')[1].trim() : null", missing).is_none());
        assert!(
            choose(
                "s.includes('💡') ? s.split('💡')[1].trim() : fallback()",
                missing
            )
            .is_none()
        );
    }

    #[test]
    fn missing_and_falsy_are_separate_witnesses() {
        let line = "assert.equal(f(0),0);";
        let facts = format!("assertion: {line}\nexpected: 0\nactual: 20");
        for other in [
            "",
            "assert.equal(f(null),1);",
            "assert.equal(other(null),20);",
            "assert.equal(f(0),1);",
        ] {
            assert!(infer("n", "n || 20", &facts, &format!("{line}\n{other}")).is_none());
        }
        let tests = format!("{line}\nassert.equal(f(null),20);");
        assert_eq!(infer("n", "n || 20", &facts, &tests).unwrap().1, "n ?? 20");
        assert!(infer("n", "n || 20; extra()", &facts, &tests).is_none());
    }
    #[test]
    fn accepts_only_one_literal_input_and_a_bounded_output() {
        for invalid in [
            "assert.equal(f(sideEffect()),0)",
            "assert.equal(f(1,2),0)",
            "assert.equal(f(null),0+1)",
            "assert.equal(f(0),{})",
            r#"assert.equal(f({"a":1,"a":2}),1)"#,
            r#"assert.equal(f({"__proto__":2}),2)"#,
            r#"assert.equal(f({"x":[2]}),2)"#,
            r#"assert.equal(f("a"),["b",{}])"#,
            r#"assert.strictEqual(f([{"k":1}]),[{"k":1}])"#,
            r#"assert.deepEqual(f([{"k":1}]),[{"k":[1]}])"#,
        ] {
            assert!(assertion(invalid).is_none(), "{invalid}");
        }
        let ex = assertion(r#"assert.equal(f(")\n("),false)"#).unwrap();
        assert_eq!(ex.input, ")\n(");
        assert_eq!(ex.output, false);
    }

    #[test]
    fn an_empty_list_is_valid_boundary_evidence() {
        let example = assertion("assert.deepEqual(f([]),false);").unwrap();
        assert_eq!(example.input, serde_json::json!([]));
        assert_eq!(example.output, false);
    }
}
