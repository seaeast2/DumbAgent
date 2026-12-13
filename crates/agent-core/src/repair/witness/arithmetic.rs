//! Search a bounded set of one-operator changes. Only interpret a small
//! numeric subset over JSON values without evaluating any project code.
use super::{super::syntax, Example};
use serde_json::Value;
use tree_sitter::{Node, Tree};

fn finite(n: f64) -> Option<f64> {
    (n.is_finite() && n.abs() < (1u64 << 53) as f64 && !(n == 0.0 && n.is_sign_negative()))
        .then_some(n)
}

fn expression(tree: &Tree) -> Option<Node<'_>> {
    let statement = tree.root_node().named_child(0)?;
    if statement.kind() != "expression_statement" || statement.named_child_count() != 1 {
        return None;
    }
    statement.named_child(0)
}

fn eval(node: Node<'_>, source: &str, param: &str, input: &Value, depth: u8) -> Option<f64> {
    let depth = depth.checked_sub(1)?;
    let value = |child| eval(child, source, param, input, depth);
    let text = source.get(node.byte_range())?;
    let result = match node.kind() {
        "identifier" if text == param => input.as_f64()?,
        "member_expression" if node.child_count() == 3 && node.child(1)?.kind() == "." => {
            let receiver = node.child_by_field_name("object")?;
            let key = source.get(node.child_by_field_name("property")?.byte_range())?;
            if receiver.kind() != "identifier"
                || source.get(receiver.byte_range())? != param
                || !super::selection::safe_key(key)
            {
                return None;
            }
            input.as_object()?.get(key)?.as_f64()?
        }
        "number" => {
            let n = serde_json::from_str::<Value>(text).ok()?.as_f64()?;
            (n == text.parse::<f64>().ok()?).then_some(n)?
        }
        "parenthesized_expression" if node.named_child_count() == 1 => value(node.named_child(0)?)?,
        "unary_expression" => {
            let x = value(node.child_by_field_name("argument")?)?;
            match source.get(node.child_by_field_name("operator")?.byte_range())? {
                "-" => -x,
                "+" => x,
                _ => return None,
            }
        }
        "binary_expression" => {
            let a = value(node.child_by_field_name("left")?)?;
            let b = value(node.child_by_field_name("right")?)?;
            match source.get(node.child_by_field_name("operator")?.byte_range())? {
                "+" => a + b,
                "-" => a - b,
                "*" => a * b,
                "/" if b != 0.0 => a / b,
                "%" if b != 0.0 => a % b,
                _ => return None,
            }
        }
        "call_expression" if param != "Math" && node.child_count() == 2 => {
            let function = source.get(node.child_by_field_name("function")?.byte_range())?;
            let args = node.child_by_field_name("arguments")?;
            if args.kind() != "arguments" {
                return None;
            }
            let a = value(args.named_child(0)?)?;
            match (function, args.named_child_count()) {
                ("Math.floor", 1) => a.floor(),
                ("Math.ceil", 1) => a.ceil(),
                ("Math.trunc", 1) => a.trunc(),
                ("Math.abs", 1) => a.abs(),
                ("Math.round", 1) if a > -0.5 && a < 0.0 => return None,
                ("Math.round", 1) if a >= 0.0 || a.fract() != -0.5 => a.round(),
                ("Math.round", 1) if a != -0.5 => a.ceil(),
                ("Math.min", 2) => a.min(value(args.named_child(1)?)?),
                ("Math.max", 2) => a.max(value(args.named_child(1)?)?),
                _ => return None,
            }
        }
        _ => return None,
    };
    finite(result)
}

fn alternatives(node: Node<'_>, source: &str, edits: &mut Vec<String>, depth: u8) -> Option<()> {
    let depth = depth.checked_sub(1)?;
    let choice = match node.kind() {
        "binary_expression" => node.child_by_field_name("operator"),
        "call_expression" => node.child_by_field_name("function"),
        _ => None,
    };
    if let Some(item) = choice {
        let range = item.byte_range();
        let token = source.get(range.clone())?;
        let options: &[&str] = match token {
            "+" | "-" | "*" | "/" | "%" => &["+", "-", "*", "/", "%"],
            "Math.floor" | "Math.ceil" | "Math.trunc" | "Math.round" => {
                &["Math.floor", "Math.ceil", "Math.trunc", "Math.round"]
            }
            "Math.min" | "Math.max" => &["Math.min", "Math.max"],
            _ => &[],
        };
        for alternate in options {
            if *alternate != token {
                if edits.len() >= 40 {
                    return None;
                }
                let mut proposed = source.to_owned();
                proposed.replace_range(range.clone(), alternate);
                edits.push(proposed);
            }
        }
    }
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        alternatives(child, source, edits, depth)?;
    }
    Some(())
}

fn scale_alternative(
    expr: Node<'_>,
    source: &str,
    param: &str,
    (input, expected): (&Value, f64),
) -> Option<String> {
    if expr.kind() != "binary_expression" || expected == 0.0 {
        return None;
    }
    let left = expr.child_by_field_name("left")?;
    let right = expr.child_by_field_name("right")?;
    if right.kind() != "number" {
        return None;
    }
    // A record may represent a measured quantity or a difference of two
    // measurements. Never fit a scale to a constant or arbitrary call.
    match left.kind() {
        "identifier" | "member_expression" => (),
        "parenthesized_expression" if left.named_child_count() == 1 => {
            let pair = left.named_child(0)?;
            if pair.kind() != "binary_expression"
                || !matches!(
                    source.get(pair.child_by_field_name("operator")?.byte_range())?,
                    "+" | "-"
                )
                || pair.child_by_field_name("left")?.kind() != "member_expression"
                || pair.child_by_field_name("right")?.kind() != "member_expression"
            {
                return None;
            }
        }
        _ => return None,
    }
    let input = eval(left, source, param, input, 24)?;
    if input == 0.0 {
        return None;
    }
    let factor = match source.get(expr.child_by_field_name("operator")?.byte_range())? {
        "/" => input / expected,
        "*" => expected / input,
        _ => return None,
    };
    // Infer a positive integer scale only. Evaluation of every witness below
    // still checks the resulting operation and its exact observed outputs.
    if !(1.0..=1_000_000.0).contains(&factor) || factor.fract() != 0.0 {
        return None;
    }
    let old = source.get(right.byte_range())?.parse::<f64>().ok()?;
    if old == factor || old <= 0.0 {
        return None;
    }
    let mut candidate = source.to_owned();
    candidate.replace_range(right.byte_range(), &(factor as u32).to_string());
    Some(candidate)
}

fn matches(
    param: &str,
    source: &str,
    examples: &[Example<'_>],
    actual: &Value,
) -> Option<Vec<String>> {
    if !(2..=64).contains(&examples.len())
        || source.len() > 600
        || !super::simple_expression(source)
    {
        return None;
    }
    let actual = finite(actual.as_f64()?)?;
    let mut points: Vec<(&Value, f64)> = Vec::new();
    for ex in examples {
        let x = &ex.input;
        if !x.is_object() {
            finite(x.as_f64()?)?;
        }
        let y = finite(ex.output.as_f64()?)?;
        if points
            .iter()
            .any(|(p, _)| *p == x || x.is_number() && p.as_f64() == x.as_f64())
        {
            return None;
        }
        points.push((x, y));
    }
    let tree = syntax::parse(source)?;
    let original = expression(&tree)?;
    if points[0].1 == actual || eval(original, source, param, points[0].0, 24)? != actual {
        return None;
    }
    let mut options = vec![];
    alternatives(original, source, &mut options, 24)?;
    if let Some(scale) = scale_alternative(original, source, param, points[0]) {
        options.push(scale);
    }
    let mut matched = Vec::new();
    for candidate in options {
        // Reparse after substitution: changing operators can change precedence.
        let Some(tree) = syntax::parse(&candidate) else {
            continue;
        };
        let Some(expr) = expression(&tree) else {
            continue;
        };
        if points
            .iter()
            .all(|&(x, y)| eval(expr, &candidate, param, x, 24) == Some(y))
        {
            matched.push(candidate);
        }
    }
    matched.sort();
    matched.dedup();
    Some(matched)
}

pub(super) fn infer(
    param: &str,
    source: &str,
    examples: &[Example<'_>],
    actual: &Value,
) -> Option<(&'static str, String)> {
    let [candidate]: [String; 1] = matches(param, source, examples, actual)?.try_into().ok()?;
    Some((
        "Adjust the arithmetic expression to match the observed numeric examples",
        candidate,
    ))
}

pub(super) fn rounding_choices(
    param: &str,
    source: &str,
    examples: &[Example<'_>],
    actual: &Value,
) -> Option<Vec<(&'static str, String)>> {
    let (old, argument) = source.split_once('(')?;
    let meaning = |name: &str| match name {
        "Math.floor" => Some("내림 · toward negative infinity: floor(-1.7) = -2, floor(1.7) = 1"),
        "Math.ceil" => Some("올림 · toward positive infinity: ceil(-1.7) = -1, ceil(1.7) = 2"),
        "Math.trunc" => Some("소수부 버림 · toward zero: trunc(-1.7) = -1, trunc(1.7) = 1"),
        "Math.round" => Some(
            "반올림 · nearest, ties toward positive infinity: round(-1.7) = -2, round(1.7) = 2",
        ),
        _ => None,
    };
    meaning(old)?;
    let choices = matches(param, source, examples, actual)?;
    if !(2..=3).contains(&choices.len()) {
        return None;
    }
    choices
        .into_iter()
        .map(|candidate| {
            let (method, same_argument) = candidate.split_once('(')?;
            if same_argument != argument {
                return None;
            }
            Some((meaning(method)?, candidate))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn propose(source: &str, pairs: &[(i32, i32)], actual: Value) -> Option<String> {
        let cases = pairs
            .iter()
            .map(|&(x, y)| Example {
                name: "example",
                input: json!(x),
                output: json!(y),
            })
            .collect::<Vec<_>>();
        infer("v", source, &cases, &actual).map(|(_, code)| code)
    }

    #[test]
    fn record_scales_preserve_the_measured_expression() {
        let run = |expr, other| {
            let rows = [
                Example {
                    name: "f",
                    input: json!({"end":7400,"start":250}),
                    output: json!(7.15),
                },
                Example {
                    name: "f",
                    input: json!({"end":2,"start":2}),
                    output: json!(0),
                },
                Example {
                    name: "f",
                    input: json!({"end":99,"start":199}),
                    output: other,
                },
            ];
            infer("v", expr, &rows, &json!(71.5)).map(|p| p.1)
        };
        let old = "(v.end - v.start) / 100";
        assert_eq!(
            run(old, json!(-0.1)).as_deref(),
            Some("(v.end - v.start) / 1000")
        );
        assert!(run(old, json!(-1)).is_none());
        for bad in [
            "(v.end - x.start) / 100",
            "(v.end - v[key]) / 100",
            "(v.end - v.constructor) / 100",
            "(v.end - v.start()) / 100",
        ] {
            assert!(run(bad, json!(-0.1)).is_none());
        }
    }

    #[test]
    fn integer_scaling_needs_consistent_fractional_and_unaffected_outputs() {
        let inputs = |extra| {
            [
                (json!(750), json!(0.75)),
                (json!(0), json!(0)),
                (json!(-250), extra),
            ]
            .into_iter()
            .map(|(input, output)| Example {
                name: "example",
                input,
                output,
            })
            .collect::<Vec<_>>()
        };
        let examples = inputs(json!(-0.25));
        assert_eq!(
            infer("v", "v / 10", &examples, &json!(75)).map(|(_, code)| code),
            Some("v / 1000".into())
        );
        assert!(infer("v", "v / 10", &inputs(json!(-0.5)), &json!(75)).is_none());
        assert!(infer("v", "v / 10", &examples, &json!(74)).is_none());
    }

    #[test]
    fn single_change_reparses_precedence_and_keeps_nested_calls() {
        assert_eq!(
            propose("v * 2 - 7", &[(4, 15), (0, 7), (-2, 3)], json!(1)).unwrap(),
            "v * 2 + 7"
        );
        assert_eq!(
            propose("v + 3 * 2", &[(4, 24), (0, 0), (1, 6)], json!(10)).unwrap(),
            "v * 3 * 2"
        );
        assert_eq!(
            propose("Math.min(5, v + 1)", &[(0, 5), (9, 10)], json!(1)).unwrap(),
            "Math.max(5, v + 1)"
        );
        assert_eq!(
            propose("Math.floor(v / 7)", &[(8, 2), (14, 2), (-8, -1)], json!(1)).unwrap(),
            "Math.ceil(v / 7)"
        );
    }

    #[test]
    fn conflicting_or_unsupported_examples_leave_the_choice_open() {
        let pairs = [(3, 8), (5, 10)];
        assert!(propose("v - 5", &pairs, json!(42)).is_none());
        assert!(propose("v - 5", &pairs[..1], json!(-2)).is_none());
        assert!(propose("v - 5", &[(3, 8), (3, 9)], json!(-2)).is_none());
        assert!(propose("Math.floor(v / 10)", &[(9, 1), (10, 1)], json!(0)).is_none());
        for code in [
            "v / 0",
            "other(v) - 5",
            "Math.abs(v, 3) - 5",
            "v - '5'",
            "v - 5; alert(1)",
            "v - (5,5)",
            "v - (v=5)",
            "v - 05",
            "v - /*bad*/5",
        ] {
            assert!(propose(code, &pairs, json!(-2)).is_none(), "{code}");
        }
    }
}
