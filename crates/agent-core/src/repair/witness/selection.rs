use super::Example;
use serde_json::Value;

fn membership(param: &str, body: &str, examples: &[Example<'_>], actual: &Value) -> Option<String> {
    let (fail, rest) = examples.split_first()?;
    if actual != true || fail.output != false || !rest.iter().any(|e| e.output == true) {
        return None;
    }
    let (list, arg) = body.strip_prefix('[')?.rsplit_once("].includes(")?;
    if arg.strip_suffix(')')?.trim() != param {
        return None;
    }
    let tokens = list.split(',').collect::<Vec<_>>();
    let mut values = tokens
        .iter()
        .map(|s| super::scalar(s.trim()))
        .collect::<Option<Vec<_>>>()?;
    let index = values.iter().position(|s| fail.input == *s)?;
    values.remove(index);
    for ex in examples {
        if values.contains(&ex.input.as_str()?) != ex.output.as_bool()? {
            return None;
        }
    }
    // Remove the literal and one adjacent comma. Keep the other literals verbatim.
    let mut kept = tokens;
    kept.remove(index);
    if index == 0 {
        kept[0] = kept[0].trim_start();
    }
    Some(format!("[{}{}", kept.join(","), &body[1 + list.len()..]))
}

pub(super) fn safe_key(key: &str) -> bool {
    super::identifier(key)
        && !key.starts_with("__")
        && !matches!(
            key,
            "constructor"
                | "hasOwnProperty"
                | "isPrototypeOf"
                | "propertyIsEnumerable"
                | "toLocaleString"
                | "toString"
                | "valueOf"
        )
}

fn member<'a>(param: &str, expr: &'a str) -> Option<&'a str> {
    let tail = expr.trim().strip_prefix(param)?;
    let key = tail.strip_prefix("?.").or_else(|| tail.strip_prefix('.'))?;
    safe_key(key).then_some(key)
}

enum Arm<'a> {
    Null,
    Field(&'a str, usize),
}

fn arm<'a>(param: &str, expr: &'a str, offset: usize) -> Option<Arm<'a>> {
    if expr.trim() == "null" {
        return Some(Arm::Null);
    }
    let expr = expr.trim_end();
    let expr = expr
        .strip_suffix("null")
        .and_then(|s| s.trim_end().strip_suffix("??"))
        .unwrap_or(expr)
        .trim_end();
    let key = member(param, expr)?;
    Some(Arm::Field(key, offset + expr.len() - key.len()))
}

// Parse both return positions and keep the guard outside the editable range.
fn returned<'a>(param: &str, body: &'a str, input: &Value) -> Option<Arm<'a>> {
    let Some((condition, branches)) = body.split_once(" ? ") else {
        return arm(param, body, 0);
    };
    let (yes, no) = branches.split_once(':')?;
    let yes = arm(param, yes, body.len() - branches.len())?;
    let no = arm(param, no, body.len() - no.len())?;
    let condition = condition.trim();
    let take_yes = match condition.strip_prefix(param)?.trim() {
        "" | "!= null" | "!== null" => true,
        "== null" | "=== null" => false,
        _ => {
            if let Some((field, literal)) = condition.split_once("===") {
                input.get(member(param, field)?)? == &super::primitive(literal.trim())?
            } else {
                input.get(member(param, condition)?)?.as_bool()?
            }
        }
    };
    Some(if take_yes { yes } else { no })
}

fn missing_or_empty(
    param: &str,
    body: &str,
    examples: &[Example<'_>],
    actual: &Value,
) -> Option<String> {
    // Extend only the demonstrated missing case. Using || instead would
    // also discard explicit false and zero settings.
    let (operand, default, corrected) = if actual == "" {
        let (left, right) = body.split_once("??")?;
        let (left, right) = (left.trim(), right.trim());
        let key = member(param, left)?;
        if !examples.iter().any(|ex| {
            ex.input
                .as_object()
                .is_some_and(|obj| obj.get(key).is_none_or(Value::is_null))
        }) {
            return None;
        }
        (
            left,
            right,
            format!("{left} == null || {left} === '' ? {right} : {left}"),
        )
    } else if actual.is_null() {
        let (condition, branches) = body.split_once(" ? ")?;
        let (operand, literal) = condition.split_once("===")?;
        let (default, retained) = branches.split_once(':')?;
        let operand = operand.trim();
        if super::scalar(literal.trim()) != Some("")
            || member(param, retained)? != member(param, operand)?
        {
            return None;
        }
        (operand, default, format!("{operand} == null || {body}"))
    } else {
        return None;
    };
    let key = member(param, operand)?;
    let fallback_key = member(param, default)?;
    if fallback_key == key || examples.first()?.input.get(key)? != actual {
        return None;
    }
    for ex in examples {
        let object = ex.input.as_object()?;
        let chosen = match object.get(key) {
            None | Some(Value::Null) => object.get(fallback_key),
            Some(Value::String(s)) if s.is_empty() => object.get(fallback_key),
            other => other,
        };
        if chosen != Some(&ex.output) {
            return None;
        }
    }
    Some(corrected)
}

pub(super) fn infer(
    param: &str,
    body: &str,
    examples: &[Example<'_>],
    actual: &Value,
) -> Option<(&'static str, String)> {
    let fail = examples.first()?;
    if examples.len() < 2 || fail.output == *actual {
        return None;
    }
    if fail.input.is_string() {
        return Some((
            "Remove the rejected entry and retain the observed members",
            membership(param, body, examples, actual)?,
        ));
    }
    if let Some(edit) = missing_or_empty(param, body, examples, actual) {
        return Some((
            "Use the default for missing, null or empty text. Keep whitespace, 0 and false.",
            edit,
        ));
    }
    let fields = fail.input.as_object()?;
    let Arm::Field(old, start) = returned(param, body, &fail.input)? else {
        return None;
    };
    if fields.get(old)? != actual {
        return None;
    }
    let mut keys = fields.keys().collect::<Vec<_>>();
    for ex in examples {
        let obj = ex.input.as_object()?;
        if obj
            .iter()
            .any(|(k, v)| !safe_key(k) || v.is_object() || v.is_array())
        {
            return None;
        }
        match returned(param, body, &ex.input)? {
            Arm::Field(_, at) if at == start => {
                obj.get(old)?;
                keys.retain(|k| obj.get(k.as_str()) == Some(&ex.output));
            }
            Arm::Field(key, _) if obj.get(key)? == &ex.output => (),
            Arm::Null if ex.output.is_null() => (),
            _ => return None,
        }
    }
    let [new] = keys.as_slice() else { return None };
    let mut edit = body.to_owned();
    edit.replace_range(start..start + old.len(), new);
    Some((
        "Return the unique field matching all observed outputs",
        edit,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn case(input: Value, output: Value) -> Example<'static> {
        Example {
            name: "pick",
            input,
            output,
        }
    }

    #[test]
    fn remove_only_a_demonstrated_nonmember() {
        let rows = [
            case(json!("ink"), json!(false)),
            case(json!("oak"), json!(true)),
        ];
        let choose = |s, rows: &[Example<'_>]| infer("v", s, rows, &json!(true)).map(|x| x.1);
        let expr = "['oak', 'ink', 'fir'].includes(v)";
        assert_eq!(
            choose(expr, &rows).as_deref(),
            Some("['oak', 'fir'].includes(v)")
        );
        assert!(choose(expr, &rows[..1]).is_none());
        assert!(choose("['ink', 'ink', 'oak'].includes(v)", &rows).is_none());
        assert!(choose("[name, 'ink', 'oak'].includes(v)", &rows).is_none());
    }

    #[test]
    fn field_must_be_unique_present_and_flat() {
        let choose = |other: Value| {
            let rows = [
                case(json!({"id":1,"cost":4,"tax":4}), json!(4)),
                case(other, json!(6)),
            ];
            infer("v", "v ? v?.id ?? null : null", &rows, &json!(1)).map(|x| x.1)
        };
        assert_eq!(
            choose(json!({"id":2,"cost":6,"tax":1})).as_deref(),
            Some("v ? v?.cost ?? null : null")
        );
        assert!(choose(json!({"id":2,"cost":6,"tax":6})).is_none());
        assert!(choose(json!({"id":2})).is_none());
        assert!(choose(json!({"id":2,"cost":6,"tax":{}})).is_none());
        assert!(choose(json!({"id":2,"cost":6,"constructor":1})).is_none());
    }

    #[test]
    fn replace_only_the_returned_key() {
        let rows = [
            case(json!({"tier":"A","level":3}), json!(3)),
            case(json!({"tier":"A","level":7}), json!(7)),
        ];
        let choose = |body| infer("v", body, &rows, &json!("A")).map(|x| x.1);
        assert_eq!(
            choose("v.tier === 'A' ? v.tier : null").as_deref(),
            Some("v.tier === 'A' ? v.level : null")
        );
        assert_eq!(
            choose("v == null ? null : v.tier").as_deref(),
            Some("v == null ? null : v.level")
        );
        assert!(choose("v?.missing ?? null").is_none());
        assert!(choose("v ? v.tier : v.__proto__").is_none());
    }

    #[test]
    fn unchanged_arm_must_already_match() {
        let choose = |output| {
            let rows = [
                case(json!({"live":false,"net":1,"gross":4}), json!(4)),
                case(json!({"live":true,"net":7}), output),
            ];
            infer(
                "v",
                "v.live ? v?.net ?? null : v?.net ?? null",
                &rows,
                &json!(1),
            )
            .map(|x| x.1)
        };
        assert_eq!(
            choose(json!(7)).as_deref(),
            Some("v.live ? v?.net ?? null : v?.gross ?? null")
        );
        assert!(choose(json!(8)).is_none());
    }

    #[test]
    fn a_nullish_default_can_extend_to_empty_text_without_discarding_zero() {
        let mut rows = [
            case(json!({"key":"","alt":"A"}), json!("A")),
            case(json!({"key":null,"alt":"B"}), json!("B")),
            case(json!({"alt":"C"}), json!("C")),
            case(json!({"key":0,"alt":"D"}), json!(0)),
            case(json!({"key":false,"alt":"D"}), json!(false)),
            case(json!({"key":" ","alt":"D"}), json!(" ")),
        ];
        let choose = |code, rows: &[Example<'_>]| infer("v", code, rows, &json!("")).map(|x| x.1);
        let code = "v.key ?? v.alt";
        assert_eq!(
            choose(code, &rows).as_deref(),
            Some("v.key == null || v.key === '' ? v.alt : v.key")
        );
        assert!(choose("v.key ?? elsewhere.alt", &rows).is_none());
        assert!(choose("v.key ?? v.alt()", &rows).is_none());
        assert!(choose("v.key ?? v.constructor", &rows).is_none());
        rows[3].output = json!("D");
        assert!(choose(code, &rows).is_none());
    }

    #[test]
    fn add_missing_to_an_empty_field_guard_without_coercing_retained_values() {
        let mut rows = [
            case(json!({"label":null,"common":"all"}), json!("all")),
            case(json!({"common":"site"}), json!("site")),
            case(json!({"label":"","common":"one"}), json!("one")),
            case(json!({"label":false,"common":"all"}), json!(false)),
            case(json!({"label":" ","common":"all"}), json!(" ")),
        ];
        let choose =
            |source, rows: &[Example<'_>]| infer("v", source, rows, &Value::Null).map(|x| x.1);
        let original = "v.label === '' ? v.common : v.label";
        assert_eq!(
            choose(original, &rows).as_deref(),
            Some("v.label == null || v.label === '' ? v.common : v.label")
        );
        assert!(choose("v.label === '' ? v.common : v.alt", &rows).is_none());
        rows[3].output = json!("all");
        assert!(choose(original, &rows).is_none());
    }
}
