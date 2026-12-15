//! Local, typed edits for a single expression. Parse both versions and
//! interpret a closed subset over the observed literals. No JavaScript VM,
//! property dispatch on project objects, executable callbacks or generated tests.
use super::{super::syntax, Example};
use serde_json::{Value, json};
use tree_sitter::{Node, Tree};

#[cfg(test)]
mod adjustment_tests;
mod adjustments;
pub(super) use adjustments::{code_point, surrogate};

#[derive(Clone, Copy)]
struct Expr<'a> {
    code: &'a str,
    node: Node<'a>,
}

struct Comparator<'a> {
    left: Expr<'a>,
    right: Expr<'a>,
    field: Option<&'a str>,
    ascending: bool,
}

impl<'a> Expr<'a> {
    fn root(code: &'a str, tree: &'a Tree) -> Option<Self> {
        let stmt = tree.root_node().named_child(0)?;
        if stmt.kind() != "expression_statement" || stmt.named_child_count() != 1 {
            return None;
        }
        let node = stmt.named_child(0)?;
        (code.trim() == code.get(node.byte_range())?).then_some(Self { code, node })
    }

    fn child(self, name: &str) -> Option<Self> {
        Some(Self {
            node: self.node.child_by_field_name(name)?,
            ..self
        })
    }

    fn nth(self, index: u32) -> Option<Self> {
        Some(Self {
            node: self.node.named_child(index)?,
            ..self
        })
    }

    fn text(self) -> &'a str {
        &self.code[self.node.byte_range()]
    }

    fn plain_member(self) -> Option<(Self, &'a str)> {
        if self.node.kind() != "member_expression" || self.node.child_count() != 3 {
            return None;
        }
        let key = self.child("property")?.text();
        super::selection::safe_key(key).then_some((self.child("object")?, key))
    }

    fn method(self) -> Option<(Self, Self, Self)> {
        if self.node.kind() != "call_expression" || self.node.child_count() != 2 {
            return None;
        }
        let fun = self.child("function")?;
        let args = self.child("arguments")?;
        if fun.node.kind() != "member_expression"
            || fun.node.child_count() != 3
            || args.node.kind() != "arguments"
        {
            return None;
        }
        Some((fun.child("object")?, fun.child("property")?, args))
    }

    // Move a fixed-width slice across the collection. Only rewrite plain
    // arguments. In particular -0 would select the entire collection.
    fn opposite_slice_args(self) -> Option<(&'static str, String)> {
        let (width, last) = match (self.node.child_count(), self.node.named_child_count()) {
            (3, 1) => (self.nth(0)?.text().strip_prefix('-')?, false),
            (5, 2) if self.nth(0)?.text() == "0" && self.nth(1)?.node.kind() == "number" => {
                (self.nth(1)?.text(), true)
            }
            _ => return None,
        };
        if !matches!(width.as_bytes().first(), Some(b'1'..=b'9')) || width.parse::<u32>().is_err() {
            return None;
        }
        Some(if last {
            (
                "Keep the last items in order, or all if shorter.",
                format!("(-{width})"),
            )
        } else {
            (
                "Keep the first items in order, or all if shorter.",
                format!("(0, {width})"),
            )
        })
    }

    // A length check can return the original collection on one side and
    // a bounded slice on the other. Only describe the changed branch.
    fn guarded_slice_change(self, revised: Self, param: &str) -> Option<&'static str> {
        if self.node.kind() != "ternary_expression"
            || revised.node.kind() != "ternary_expression"
            || self.child("condition")?.text() != revised.child("condition")?.text()
        {
            return None;
        }
        let (keep, edit) = if self.child("alternative")?.text() == param {
            ("alternative", "consequence")
        } else {
            ("consequence", "alternative")
        };
        if self.child(keep)?.text() != param || revised.child(keep)?.text() != param {
            return None;
        }
        let (obj, method, args) = self.child(edit)?.method()?;
        let (new_obj, new_method, new_args) = revised.child(edit)?.method()?;
        let (_, replacement) = args.opposite_slice_args()?;
        if obj.text() != param
            || new_obj.text() != param
            || method.text() != "slice"
            || new_method.text() != "slice"
            || new_args.text() != replacement
        {
            return None;
        }
        Some(if replacement.starts_with("(-") {
            "Keep the last items in order when slicing. Preserve the guard and return the original otherwise."
        } else {
            "Keep the first items in order when slicing. Preserve the guard and return the original otherwise."
        })
    }

    // Compare two parameters, or the same direct numeric field of each.
    fn numeric_comparator(self) -> Option<Comparator<'a>> {
        let params = self.child("parameters")?;
        let body = self.child("body")?;
        if self.node.kind() != "arrow_function"
            || self.node.child_count() != 3
            || params.node.child_count() != 5
            || params.node.named_child_count() != 2
            || body.node.kind() != "binary_expression"
            || body.node.child_count() != 3
            || body.child("operator")?.text() != "-"
        {
            return None;
        }
        let first = params.nth(0)?;
        let second = params.nth(1)?;
        let left = body.child("left")?;
        let right = body.child("right")?;
        if [first, second]
            .iter()
            .any(|node| node.node.kind() != "identifier" || !super::identifier(node.text()))
            || first.text() == second.text()
        {
            return None;
        }
        let operand = |expr: Self| {
            if expr.node.kind() == "identifier" {
                return Some((expr.text(), None));
            }
            let (base, field) = expr.plain_member()?;
            (base.node.kind() == "identifier" && expr.node.child(1)?.kind() == ".")
                .then_some((base.text(), Some(field)))
        };
        let (a, field) = operand(left)?;
        let (b, other) = operand(right)?;
        if field != other {
            return None;
        }
        let ascending = if (a, b) == (first.text(), second.text()) {
            true
        } else if (a, b) == (second.text(), first.text()) {
            false
        } else {
            return None;
        };
        Some(Comparator {
            left,
            right,
            field,
            ascending,
        })
    }

    fn nonempty_guard(self, param: &str) -> Option<Self> {
        if self.node.kind() != "binary_expression" || self.child("operator")?.text() != "&&" {
            return None;
        }
        let lhs = self.child("left")?;
        let (receiver, key) = lhs.child("left")?.plain_member()?;
        (lhs.node.kind() == "binary_expression"
            && lhs.child("operator")?.text() == ">"
            && lhs.child("right")?.text() == "0"
            && receiver.text() == param
            && key == "length")
            .then_some(lhs)
    }

    fn sorted_copy(self, param: &str) -> Option<Self> {
        let (obj, method, args) = self.method()?;
        let source = match method.text() {
            "toSorted" => obj,
            "sort" => {
                let (source, method, args) = obj.method()?;
                (method.text() == "slice" && args.node.child_count() == 2).then_some(source)?
            }
            _ => return None,
        };
        (source.node.kind() == "identifier" && source.text() == param).then_some(args)
    }

    // Only a direct property predicate; no destructuring, implicit coercion
    // of record fields, statements, or calls in the copied callback.
    fn predicate(self) -> Option<(&'a str, Self)> {
        let mut variable = self
            .child("parameter")
            .or_else(|| self.child("parameters"))?;
        if variable.node.kind() == "formal_parameters" && variable.node.named_child_count() == 1 {
            variable = variable.nth(0)?;
        }
        (self.node.kind() == "arrow_function"
            && self.node.child_count() == 3
            && variable.node.kind() == "identifier"
            && super::identifier(variable.text()))
        .then_some((variable.text(), self.child("body")?))
    }

    fn projection(self, allow_negation: bool) -> Option<(&'a str, bool)> {
        let (variable, mut body) = self.predicate()?;
        let negated = allow_negation
            && body.node.kind() == "unary_expression"
            && body.child("operator")?.text() == "!";
        if negated {
            body = body.child("argument")?;
        }
        let (receiver, key) = body.plain_member()?;
        (receiver.text() == variable && body.node.child(1)?.kind() == ".").then_some((key, negated))
    }

    fn read(self, param: &str, input: &Value, depth: u8) -> Option<Value> {
        let depth = depth.checked_sub(1)?;
        let eval = |expr: Self| expr.read(param, input, depth);
        match self.node.kind() {
            "identifier" if self.text() == param => Some(input.clone()),
            "number" | "string" | "true" | "false" | "null" | "unary_expression" => {
                let v = super::primitive(self.text())?;
                if v.is_number() {
                    integer(&v)?;
                }
                Some(v)
            }
            "parenthesized_expression" if self.node.named_child_count() == 1 => eval(self.nth(0)?),
            "member_expression" if self.node.child_count() == 3 => {
                let receiver = eval(self.child("object")?)?;
                let key = self.child("property")?.text();
                match (&receiver, key) {
                    (Value::String(s), "length") => Some(json!(s.encode_utf16().count())),
                    (Value::Array(list), "length") => Some(json!(list.len())),
                    (Value::Object(m), key) if super::selection::safe_key(key) => {
                        m.get(key).cloned()
                    }
                    _ => None,
                }
            }
            "binary_expression" => {
                let lhs = self.child("left")?;
                let op = self.child("operator")?.text();
                let rhs = self.child("right")?;
                if op == "&&" {
                    // Interpret the guard added to a collection predicate.
                    // Leave staged numeric boundary repairs to their own
                    // approval and verification flow.
                    input.as_array()?;
                    let left = eval(self.nonempty_guard(param)?)?;
                    return if truthy(&left)? {
                        eval(rhs)
                    } else {
                        Some(left)
                    };
                }
                if matches!(op, "||" | "??") {
                    let left = if let Some((receiver, key)) = lhs.plain_member()
                        && receiver.text() == param
                        && input.is_object()
                    {
                        input.get(key).cloned().unwrap_or(Value::Null)
                    } else {
                        eval(lhs)?
                    };
                    return if left.is_null() || (op == "||" && !truthy(&left)?) {
                        eval(rhs)
                    } else {
                        Some(left)
                    };
                }
                let left = eval(lhs)?;
                let right = eval(rhs)?;
                let (x, y) = (integer(&left)?, integer(&right)?);
                match op {
                    "%" if y > 0 && !(x < 0 && x % y == 0) => Some(json!(x % y)),
                    "+" | "-" | "*" => {
                        let v = json!(match op {
                            "+" => x.checked_add(y)?,
                            "-" => x.checked_sub(y)?,
                            // Do not approximate negative zero with an integer.
                            "*" if (x == 0 && y < 0) || (x < 0 && y == 0) => return None,
                            _ => x.checked_mul(y)?,
                        });
                        integer(&v)?;
                        Some(v)
                    }
                    ">" => Some(json!(x > y)),
                    "<" => Some(json!(x < y)),
                    ">=" => Some(json!(x >= y)),
                    "<=" => Some(json!(x <= y)),
                    _ => None,
                }
            }
            "ternary_expression" => {
                let branch = if truthy(&eval(self.child("condition")?)?)? {
                    "consequence"
                } else {
                    "alternative"
                };
                eval(self.child(branch)?)
            }
            "call_expression" if self.node.child_count() == 2 => {
                let callee = self.child("function")?.text();
                let args = self.child("arguments")?;
                let n = args.node.named_child_count();
                match (callee, n) {
                    ("String", 1) if param != "String" => {
                        Some(Value::String(stringify(&eval(args.nth(0)?)?)?))
                    }
                    ("Array.from", 1) if param != "Array" => {
                        let value = eval(args.nth(0)?)?;
                        match value {
                            Value::String(s) => {
                                Some(Value::Array(s.chars().map(|c| json!(c)).collect()))
                            }
                            Value::Array(_) => Some(value),
                            _ => None,
                        }
                    }
                    ("Math.min" | "Math.max", 1..=4) if param != "Math" => {
                        let mut values = Vec::new();
                        for i in 0..n as u32 {
                            let arg = args.nth(i)?;
                            if arg.node.kind() == "spread_element" {
                                let list = eval(arg.nth(0)?)?;
                                values.extend(
                                    list.as_array()?
                                        .iter()
                                        .map(integer)
                                        .collect::<Option<Vec<_>>>()?,
                                );
                            } else {
                                values.push(integer(&eval(arg)?)?);
                            }
                        }
                        Some(json!(if callee == "Math.min" {
                            values.into_iter().min()?
                        } else {
                            values.into_iter().max()?
                        }))
                    }
                    _ => {
                        let (object, method, args) = self.method()?;
                        let v = eval(object)?;
                        let arg = |i| eval(args.nth(i)?);
                        match (method.text(), n) {
                            ("slice", 0) if v.is_array() || v.is_string() => Some(v),
                            ("slice", 1 | 2) => {
                                let start = integer(&arg(0)?)?;
                                let end = if n == 2 {
                                    Some(integer(&arg(1)?)?)
                                } else {
                                    None
                                };
                                slice(v, start, end)
                            }
                            ("toString", 0) if !v.is_null() => Some(Value::String(stringify(&v)?)),
                            ("trim" | "trimStart" | "trimEnd", 0) => {
                                let s = v.as_str()?;
                                let white = super::js_space;
                                Some(json!(match method.text() {
                                    "trimStart" => s.trim_start_matches(white),
                                    "trimEnd" => s.trim_end_matches(white),
                                    _ => s.trim_matches(white),
                                }))
                            }
                            ("toUpperCase" | "toLowerCase", 0) => {
                                let s = v.as_str()?;
                                // ASCII case conversion also works with uncased text.
                                // Decline non-ASCII case mappings (including expansions).
                                if s.chars().any(|c| {
                                    !c.is_ascii()
                                        && (c.to_uppercase().ne([c]) || c.to_lowercase().ne([c]))
                                }) {
                                    return None;
                                }
                                Some(json!(if method.text() == "toUpperCase" {
                                    s.to_ascii_uppercase()
                                } else {
                                    s.to_ascii_lowercase()
                                }))
                            }
                            ("padStart" | "padEnd", 1 | 2) => {
                                let width = usize::try_from(integer(&arg(0)?)?).ok()?;
                                if width > 256 {
                                    return None;
                                }
                                let pad = if n == 2 {
                                    arg(1)?.as_str()?.to_owned()
                                } else {
                                    " ".into()
                                };
                                let s = v.as_str()?;
                                if pad.is_empty() || !pad.is_ascii() {
                                    return None;
                                }
                                let padding = pad
                                    .chars()
                                    .cycle()
                                    .take(width.saturating_sub(s.encode_utf16().count()))
                                    .collect::<String>();
                                Some(json!(if method.text() == "padStart" {
                                    format!("{padding}{s}")
                                } else {
                                    format!("{s}{padding}")
                                }))
                            }
                            ("indexOf" | "lastIndexOf", 1) => {
                                let first = method.text() == "indexOf";
                                let needle = arg(0)?;
                                let position = match &v {
                                    Value::String(s) => {
                                        let t = needle.as_str()?;
                                        (if first { s.find(t) } else { s.rfind(t) })
                                            .map(|i| s[..i].encode_utf16().count())
                                    }
                                    Value::Array(items)
                                        if !needle.is_object()
                                            && !needle.is_array()
                                            && items.iter().chain([&needle]).all(|v| {
                                                !v.is_number() || integer(v).is_some()
                                            }) =>
                                    {
                                        if first {
                                            items.iter().position(|a| a == &needle)
                                        } else {
                                            items.iter().rposition(|a| a == &needle)
                                        }
                                    }
                                    _ => return None,
                                };
                                Some(json!(position.map_or(-1, |i| i as i64)))
                            }
                            ("startsWith" | "endsWith" | "includes", 1) => {
                                let needle = arg(0)?;
                                let (s, t) = (v.as_str()?, needle.as_str()?);
                                Some(json!(match method.text() {
                                    "startsWith" => s.starts_with(t),
                                    "endsWith" => s.ends_with(t),
                                    _ => s.contains(t),
                                }))
                            }
                            ("replace" | "replaceAll", 2) => {
                                let literal = |index| {
                                    let argument = args.nth(index)?;
                                    let text = argument.text();
                                    (argument.node.kind() == "string").then_some(())?;
                                    super::scalar(text)
                                        .map(str::to_owned)
                                        .or_else(|| super::decode_literal(text))
                                };
                                let pattern = literal(0)?;
                                let replacement = literal(1)?;
                                if pattern.is_empty() || replacement.contains('$') {
                                    return None;
                                }
                                let text = v.as_str()?;
                                Some(json!(if method.text() == "replace" {
                                    text.replacen(&pattern, &replacement, 1)
                                } else {
                                    text.replace(&pattern, &replacement)
                                }))
                            }
                            ("some" | "every", 1) => {
                                let (key, _) = args.nth(0)?.projection(false)?;
                                let bits = v
                                    .as_array()?
                                    .iter()
                                    .map(|i| i.get(key)?.as_bool())
                                    .collect::<Option<Vec<_>>>()?;
                                Some(json!(if method.text() == "some" {
                                    bits.contains(&true)
                                } else {
                                    !bits.contains(&false)
                                }))
                            }
                            ("filter", 1) => {
                                let predicate = args.nth(0)?.filter_condition()?;
                                let Value::Array(items) = v else {
                                    return None;
                                };
                                let mut kept = Vec::new();
                                for item in items {
                                    if predicate.matches(&item)? {
                                        kept.push(item);
                                    }
                                }
                                Some(Value::Array(kept))
                            }
                            ("sort" | "toSorted", 0 | 1) => {
                                self.sorted_copy(param)?;
                                let Value::Array(items) = v else {
                                    return None;
                                };
                                if n == 0 {
                                    let mut list =
                                        items.iter().map(integer).collect::<Option<Vec<_>>>()?;
                                    list.sort_by_key(|a| a.to_string());
                                    return Some(json!(list));
                                }
                                let order = args.nth(0)?.numeric_comparator()?;
                                let mut keyed = Vec::new();
                                for item in items {
                                    let key = integer(match order.field {
                                        Some(field) => item.as_object()?.get(field)?,
                                        None => &item,
                                    })?;
                                    keyed.push((key, item));
                                }
                                // Reversing a sorted list would reverse equal-key records too.
                                keyed.sort_by_key(
                                    |(key, _)| if order.ascending { *key } else { -*key },
                                );
                                Some(Value::Array(
                                    keyed.into_iter().map(|(_, item)| item).collect(),
                                ))
                            }
                            _ => None,
                        }
                    }
                }
            }
            _ => None,
        }
    }
}

fn integer(value: &Value) -> Option<i64> {
    let n = value.as_i64()?;
    (n.unsigned_abs() < 1 << 53).then_some(n)
}

fn truthy(value: &Value) -> Option<bool> {
    Some(match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::String(s) => !s.is_empty(),
        Value::Number(_) => integer(value)? != 0,
        _ => true,
    })
}

fn stringify(value: &Value) -> Option<String> {
    Some(match value {
        Value::String(s) => s.clone(),
        Value::Bool(_) | Value::Null => value.to_string(),
        Value::Number(_) => integer(value)?.to_string(),
        _ => return None,
    })
}

fn slice(value: Value, start: i64, end: Option<i64>) -> Option<Value> {
    let range = |len: usize| {
        let index = |n: i64| {
            let len = len as i64;
            let adjusted = if n < 0 { len + n } else { n };
            adjusted.clamp(0, len) as usize
        };
        let start = index(start);
        start..end.map_or(len, index).max(start)
    };
    match value {
        Value::Array(mut values) => {
            let bounds = range(values.len());
            Some(Value::Array(values.drain(bounds).collect()))
        }
        Value::String(text) => {
            let units: Vec<u16> = text.encode_utf16().collect();
            // JSON strings cannot represent an isolated UTF-16 surrogate.
            // In that case this subset cannot establish a result.
            String::from_utf16(&units[range(units.len())])
                .ok()
                .map(Value::String)
        }
        _ => None,
    }
}

fn edits(expr: Expr<'_>, changes: &mut Vec<String>, depth: u8) -> Option<()> {
    let depth = depth.checked_sub(1)?;
    let mut replace = |part: Expr<'_>, text: &str| {
        if text == part.text() {
            return Some(());
        }
        if changes.len() >= 32 || text.len() > 600 {
            return None;
        }
        let mut edited = part.code.to_owned();
        edited.replace_range(part.node.byte_range(), text);
        changes.push(edited);
        Some(())
    };
    match expr.node.kind() {
        "binary_expression" => {
            let op = expr.child("operator")?;
            match op.text() {
                "||" | "??" => {
                    replace(op, if op.text() == "||" { "??" } else { "||" })?;
                    let left = expr.child("left")?;
                    let right = expr.child("right")?;
                    if let Some((a, first)) = left.plain_member()
                        && let Some((b, second)) = right.plain_member()
                        && a.node.kind() == "identifier"
                        && a.text() == b.text()
                        && first != second
                    {
                        replace(expr, &format!("{} ?? {}", right.text(), left.text()))?;
                        if op.text() == "||" {
                            // Require an example that distinguishes zero,
                            // false or empty text before changing both rules.
                            replace(expr, &format!("{} || {}", right.text(), left.text()))?;
                        }
                    }
                }
                "%" => {
                    let left = expr.child("left")?;
                    let right = expr.child("right")?;
                    if left.node.kind() == "identifier"
                        && right.node.kind() == "number"
                        && right.text().parse::<u32>().ok()? > 0
                    {
                        replace(
                            expr,
                            &format!("(({}) + {}) % {}", expr.text(), right.text(), right.text()),
                        )?;
                    }
                }
                _ => (),
            }
        }
        "member_expression" if expr.child("property")?.text() == "length" => {
            let obj = expr.child("object")?;
            if obj.node.kind() == "identifier" {
                replace(obj, &format!("Array.from({})", obj.text()))?;
            }
        }
        "call_expression" => {
            if let Some((obj, method, args)) = expr.method() {
                if obj.node.kind() == "identifier"
                    && method.text() == "slice"
                    && let Some((_, replacement)) = args.opposite_slice_args()
                {
                    replace(args, &replacement)?;
                }
                if method.text() == "filter"
                    && args.node.named_child_count() == 1
                    && let Some(callback) = args.nth(0)
                    && let Some((_, negated)) = callback.projection(true)
                    && let Some(predicate) = callback.child("body")
                {
                    if negated {
                        replace(predicate, predicate.child("argument")?.text())?;
                    } else {
                        replace(predicate, &format!("!{}", predicate.text()))?;
                    }
                }
                let names: &[&str] = match method.text() {
                    "indexOf" | "lastIndexOf" => &["indexOf", "lastIndexOf"],
                    "some" | "every" => &["some", "every"],
                    "padStart" | "padEnd" => &["padStart", "padEnd"],
                    "toUpperCase" | "toLowerCase" => &["toUpperCase", "toLowerCase"],
                    "trim" | "trimStart" | "trimEnd" => &["trim", "trimStart", "trimEnd"],
                    "replace" | "replaceAll" => &["replace", "replaceAll"],
                    "startsWith" | "endsWith" | "includes" => {
                        &["startsWith", "endsWith", "includes"]
                    }
                    _ => &[],
                };
                for name in names {
                    replace(method, name)?;
                }
                // With padded input, widening an anchored test to "contains"
                // can agree with every example yet change interior matches.
                // Consider normalizing the relevant boundary as well. When
                // both fit, infer() must leave the two possibilities open.
                if obj.node.kind() == "identifier"
                    && matches!(method.text(), "startsWith" | "endsWith")
                    && args.node.named_child_count() == 1
                {
                    let boundary = if method.text() == "startsWith" {
                        "trimStart"
                    } else {
                        "trimEnd"
                    };
                    replace(obj, &format!("{}.{boundary}()", obj.text()))?;
                }
                if obj.node.kind() == "identifier"
                    && matches!(method.text(), "startsWith" | "endsWith" | "includes")
                    && args.node.named_child_count() == 1
                    && let Some(needle) = args.nth(0).and_then(|arg| super::primitive(arg.text()))
                    && let Some(needle) = needle.as_str().filter(|needle| needle.is_ascii())
                {
                    let upper = needle.bytes().any(|byte| byte.is_ascii_uppercase());
                    let lower = needle.bytes().any(|byte| byte.is_ascii_lowercase());
                    let conversion = match (upper, lower) {
                        (true, false) => Some("toUpperCase"),
                        (false, true) => Some("toLowerCase"),
                        _ => None,
                    };
                    if let Some(conversion) = conversion {
                        replace(obj, &format!("{}.{conversion}()", obj.text()))?;
                    }
                }
                if matches!(method.text(), "sort" | "toSorted")
                    && (method.text() == "toSorted"
                        || obj.method().is_some_and(|(_, m, a)| {
                            m.text() == "slice" && a.node.named_child_count() == 0
                        }))
                {
                    if args.node.named_child_count() == 0 {
                        for order in ["a - b", "b - a"] {
                            replace(args, &format!("((a, b) => {order})"))?;
                        }
                    } else if args.node.child_count() == 3
                        && let Some(callback) = args.nth(0)
                        && let Some(Comparator { left, right, .. }) = callback.numeric_comparator()
                    {
                        replace(
                            callback.child("body")?,
                            &format!("{} - {}", right.text(), left.text()),
                        )?;
                    }
                }
                // A seed can floor a maximum or cap a minimum. Remove one
                // constant only under a guard that still covers an empty input.
                if obj.text() == "Math"
                    && matches!(method.text(), "min" | "max")
                    && args.node.named_child_count() == 2
                    && let Some(test) = expr.node.parent()
                    && test.kind() == "ternary_expression"
                    && test.child_by_field_name("consequence") == Some(expr.node)
                {
                    for i in 0..2 {
                        let spread = args.nth(i)?;
                        if spread.node.kind() == "spread_element"
                            && spread.nth(0)?.node.kind() == "identifier"
                            && args.nth(1 - i)?.node.kind() == "number"
                            && expr
                                .code
                                .get(test.child_by_field_name("condition")?.byte_range())?
                                == format!("{}.length", spread.nth(0)?.text())
                        {
                            replace(args, &format!("({})", spread.text()))?;
                        }
                    }
                }
            }
        }
        "comment"
        | "template_string"
        | "assignment_expression"
        | "statement_block"
        | "sequence_expression" => return None,
        _ => (),
    }
    let mut cursor = expr.node.walk();
    for child in expr.node.named_children(&mut cursor) {
        edits(
            Expr {
                node: child,
                ..expr
            },
            changes,
            depth,
        )?;
    }
    Some(())
}

pub(in crate::repair) fn supported_callback(param: &str, body: &str) -> bool {
    let Some(tree) = syntax::parse(body) else {
        return false;
    };
    let Some(root) = Expr::root(body, &tree) else {
        return false;
    };
    if let Some(args) = root.sorted_copy(param) {
        return args.node.child_count() == 3
            && args.nth(0).and_then(Expr::numeric_comparator).is_some();
    }
    let (call, count) = match root.plain_member() {
        Some((receiver, "length")) => (receiver, true),
        _ if root.nonempty_guard(param).is_some() => {
            let Some(rhs) = root.child("right") else {
                return false;
            };
            (rhs, false)
        }
        _ => (root, false),
    };
    call.method().is_some_and(|(obj, name, args)| {
        if !count && name.text() == "filter" {
            return obj.text() == param
                && args.node.child_count() == 3
                && args.nth(0).and_then(Expr::filter_condition).is_some();
        }
        let accept = if count {
            name.text() == "filter"
        } else {
            matches!(name.text(), "some" | "every")
        };
        obj.text() == param
            && accept
            && args.node.named_child_count() == 1
            && args
                .nth(0)
                .and_then(|callback| callback.projection(count))
                .is_some()
    })
}

pub(super) fn infer(
    param: &str,
    body: &str,
    examples: &[Example<'_>],
    actual: &Value,
) -> Option<(&'static str, String)> {
    if examples.len() < 2 || body.len() > 600 {
        return None;
    }
    let tree = syntax::parse(body)?;
    let original = Expr::root(body, &tree)?;
    if original.read(param, &examples[0].input, 16)? != *actual || actual == &examples[0].output {
        return None;
    }
    let fits = |source: &str| {
        let Some(tree) = syntax::parse(source) else {
            return false;
        };
        let Some(expr) = Expr::root(source, &tree) else {
            return false;
        };
        examples
            .iter()
            .all(|ex| expr.read(param, &ex.input, 16).as_ref() == Some(&ex.output))
    };
    // When the empty collection is an observed failure, keep the predicate
    // for non-empty collections. Swapping every/some would also affect their
    // contents and can happen to pass the other visible examples.
    if examples[0].input.as_array().is_some_and(Vec::is_empty)
        && examples[0].output == Value::Bool(false)
        && examples.iter().all(|ex| ex.input.is_array())
        && let Some((receiver, method, args)) = original.method()
        && receiver.text() == param
        && method.text() == "every"
        && args.node.named_child_count() == 1
        && args
            .nth(0)
            .and_then(|callback| callback.projection(false))
            .is_some()
    {
        let guard = format!("{param}.length > 0 && {body}");
        if guard.len() <= 600 && fits(&guard) {
            return Some(("Preserve the predicate for non-empty lists", guard));
        }
    }
    let mut changes = Vec::new();
    // A flipped conditional is distinguishable from a constant replacement
    // only with observations for both branches. Limit arms to data and literals.
    if original.node.kind() == "ternary_expression" && original.node.child_count() == 5 {
        let condition = original.child("condition")?;
        let yes = original.child("consequence")?;
        let no = original.child("alternative")?;
        let field = |expr: Expr<'_>| {
            expr.plain_member()
                .is_some_and(|(receiver, _)| receiver.text() == param)
        };
        let simple = |expr: Expr<'_>| field(expr) || super::primitive(expr.text()).is_some();
        if field(condition) && simple(yes) && simple(no) {
            let mut seen = [false; 2];
            for ex in examples {
                let active = condition.read(param, &ex.input, 16)?.as_bool()?;
                seen[usize::from(active)] = true;
            }
            if seen == [true, true] {
                changes.push(format!(
                    "{} ? {} : {}",
                    condition.text(),
                    no.text(),
                    yes.text()
                ));
            }
        }
    }
    edits(original, &mut changes, 16)?;
    let adjustments = original.adjustments(param, examples);
    changes.extend(adjustments.iter().map(|(code, _)| code.clone()));
    changes.sort();
    changes.dedup();
    let mut matches = changes.into_iter().filter(|source| fits(source));
    let change = matches.next()?;
    if matches.next().is_some() {
        return None;
    }
    // Describe the untested boundary as well as the observed result.
    let revised_tree = syntax::parse(&change)?;
    let revised = Expr::root(&change, &revised_tree)?;
    let description = if let Some((_, reason)) =
        adjustments.iter().find(|(code, _)| code == &change)
    {
        *reason
    } else if let Some(args) = revised.sorted_copy(param) {
        if args.nth(0)?.numeric_comparator()?.ascending {
            "Sort a copy in ascending numeric order. The input stays unchanged."
        } else {
            "Sort a copy in descending numeric order. The input stays unchanged."
        }
    } else if revised.node.kind() == "ternary_expression"
        && original.node.kind() == "ternary_expression"
        && original.child("consequence")?.text() == revised.child("alternative")?.text()
        && original.child("alternative")?.text() == revised.child("consequence")?.text()
    {
        "Swap the two observed results. Keep the condition and input unchanged."
    } else if revised.nonempty_guard(param).is_some() {
        match revised.child("right")?.method()?.1.text() {
            "every" => "Require all items to match. An empty list stays false.",
            "some" => "Require at least one match. An empty list stays false.",
            _ => return None,
        }
    } else if let Some(description) = original.guarded_slice_change(revised, param) {
        description
    } else if revised.node.kind() == "binary_expression"
        && revised.child("operator")?.text() == "??"
        && original.child("operator")?.text() == "??"
        && original.child("left")?.text() == revised.child("right")?.text()
        && original.child("right")?.text() == revised.child("left")?.text()
    {
        "Give the second field priority, including 0, false and empty text. Fall back to the first only for null or missing values."
    } else if revised.node.kind() == "binary_expression"
        && revised.child("operator")?.text() == "??"
        && original.child("operator")?.text() == "||"
    {
        "Use the default only for null or missing values. Preserve 0, false and empty strings."
    } else if let Some((call, "length")) = revised.plain_member()
        && let Some((obj, method, args)) = call.method()
        && method.text() == "filter"
        && obj.text() == param
        && let Some((_, negated)) = args.nth(0)?.projection(true)
    {
        if negated {
            "Count items with a falsy or missing field, including false."
        } else {
            "Count items with a truthy field. Skip false and missing values."
        }
    } else {
        match original.method() {
            Some((obj, method, args)) if obj.text() == param => match method.text() {
                "every" => "At least one matching item is enough. An empty list returns false.",
                "some" => "All items must match. An empty list returns true.",
                "slice" => args
                    .opposite_slice_args()
                    .map_or("Matches all observed examples", |v| v.0),
                _ => "Matches all observed examples",
            },
            _ => "Matches all observed examples",
        }
    };
    Some((description, change))
}

// Disprove an offered edit only when the observed failure was reproduced
// in this subset. A missing interpretation conveys no evidence of success.
pub(in crate::repair) fn contradiction(
    param: &str,
    old: &str,
    proposed: &str,
    facts: &str,
    tests: &str,
) -> Option<usize> {
    let (examples, actual) = super::observations(facts, tests)?;
    if examples.len() < 2 {
        return None;
    }
    let tree = syntax::parse(old)?;
    if Expr::root(old, &tree)?.read(param, &examples.first()?.input, 16)? != actual {
        return None;
    }
    let tree = syntax::parse(proposed)?;
    let expr = Expr::root(proposed, &tree)?;
    examples.iter().position(|ex| {
        expr.read(param, &ex.input, 16)
            .is_some_and(|value| value != ex.output)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::repair::witness;
    fn derive(
        expression: &str,
        input: Value,
        actual: Value,
        expected: Value,
        second: (Value, Value),
    ) -> Option<String> {
        let first = format!("assert.deepEqual(parse({input}),{expected});");
        let tests = format!(
            "{first}\nassert.deepEqual(parse({}),{});",
            second.0, second.1
        );
        let facts = format!("assertion: {first}\nexpected: {expected}\nactual: {actual}");
        witness::infer("data", expression, &facts, &tests).map(|row| row.1)
    }
    #[test]
    fn slice_uses_utf16_positions_and_clamps_both_ends() {
        for (input, start, end, result) in [
            (json!("a🦊ñ"), 1, Some(3), Some(json!("🦊"))),
            (json!("a🦊ñ"), 2, None, None),
            (json!("a🦊ñ"), -3, Some(-1), Some(json!("🦊"))),
            (json!("a🦊ñ"), 99, Some(-99), Some(json!(""))),
            (json!([2, 3, 4]), -9, Some(2), Some(json!([2, 3]))),
            (json!([2, 3, 4]), 2, Some(-9), Some(json!([]))),
        ] {
            assert_eq!(slice(input, start, end), result);
        }
    }

    #[test]
    fn moving_a_prefix_to_the_end_keeps_order_and_requires_corroborating_examples() {
        let choose = |expr, short| {
            derive(
                expr,
                json!([6, 5, 4, 3, 2]),
                json!([6, 5, 4]),
                json!([4, 3, 2]),
                (json!([9, 8]), short),
            )
        };
        assert_eq!(
            choose("data.slice(0,3)", json!([9, 8])).as_deref(),
            Some("data.slice(-3)")
        );
        assert!(choose("data.slice(0, 3)", json!([8, 9])).is_none());
        for expr in [
            "data.slice(1, 4)",
            "data.slice(0, 0)",
            "data.slice(0, width)",
            "data.slice(0, /* units */ 3)",
            "data.slice(0, 3, extra())",
        ] {
            let tree = syntax::parse(expr).unwrap();
            let (_, _, args) = Expr::root(expr, &tree).unwrap().method().unwrap();
            assert!(args.opposite_slice_args().is_none(), "{expr}");
        }
    }

    #[test]
    fn moving_a_slice_to_the_start_preserves_the_width_and_guard() {
        let original = "data.length > 4 ? data.slice(-4) : data";
        let choose = |second| {
            derive(
                original,
                json!("mapping"),
                json!("ping"),
                json!("mapp"),
                (json!("map"), second),
            )
        };
        assert_eq!(
            choose(json!("map")).as_deref(),
            Some("data.length > 4 ? data.slice(0, 4) : data")
        );
        assert!(choose(json!("m")).is_none());
    }

    #[test]
    fn replacement_scope_checks_literal_occurrences_and_rejects_substitutions() {
        let choose = |code, actual| {
            derive(
                code,
                json!("a\tb\tc"),
                actual,
                json!("a|b|c"),
                (json!("\t x"), json!("| x")),
            )
        };
        assert_eq!(
            choose(r"data.replace('\t', '|')", json!("a|b\tc")).as_deref(),
            Some(r"data.replaceAll('\t', '|')")
        );
        assert!(choose(r"data.replace(/\t/, '|')", json!("a|b\tc")).is_none());
        assert!(choose(r"data.replace('\t', '$&')", json!("a\tb\tc")).is_none());
    }

    #[test]
    fn complementary_filter_counts_treat_absent_fields_as_falsy() {
        let expr = "data.filter(row => row.shipped).length";
        let choose = |code, other| {
            derive(
                code,
                json!([{"shipped":true}, {"shipped":false}, {}]),
                json!(1),
                json!(2),
                (json!([]), other),
            )
        };
        assert!(supported_callback("data", expr));
        assert!(!supported_callback(
            "data",
            "data.filter(row => row.shipped()).length"
        ));
        assert!(!supported_callback(
            "data",
            "data.filter(row => row.constructor).length"
        ));
        assert_eq!(
            choose(expr, json!(0)).as_deref(),
            Some("data.filter(row => !row.shipped).length")
        );
        assert!(choose(expr, json!(1)).is_none());
    }

    #[test]
    fn uncased_text_keeps_ascii_case_and_javascript_trim_semantics() {
        let suffix = |name| {
            derive(
                "data.endsWith('.log')",
                json!(name),
                json!(false),
                json!(true),
                (json!("일지.log.tmp"), json!(false)),
            )
        };
        assert_eq!(
            suffix("기록📁.LoG").as_deref(),
            Some("data.toLowerCase().endsWith('.log')")
        );
        for name in ["ß.LOG", "İ.Log", "Σ.LoG"] {
            assert!(suffix(name).is_none());
        }
        assert_eq!(
            derive(
                "data.trim()",
                json!("\u{feff}\u{a0}한 글\u{3000}"),
                json!("한 글"),
                json!("한 글\u{3000}"),
                (json!("\u{85}끝"), json!("\u{85}끝")),
            )
            .as_deref(),
            Some("data.trimStart()")
        );
    }

    #[test]
    fn nested_string_search_and_case_normalization_use_observed_results() {
        assert_eq!(
            derive(
                "data.slice(data.indexOf('|') + 1)",
                json!("équipe|quart|fin"),
                json!("quart|fin"),
                json!("fin"),
                (json!("aucun"), json!("aucun")),
            )
            .as_deref(),
            Some("data.slice(data.lastIndexOf('|') + 1)")
        );
        assert_eq!(
            derive(
                "data.endsWith('.TXT') ? data.slice(0, -4) : data",
                json!("MiXeD.tXt"),
                json!("MiXeD.tXt"),
                json!("MiXeD"),
                (json!("a.TXT"), json!("a")),
            )
            .as_deref(),
            Some("data.toUpperCase().endsWith('.TXT') ? data.slice(0, -4) : data")
        );
        assert!(
            derive(
                "data.startsWith('go')",
                json!("  go"),
                json!(false),
                json!(true),
                (json!("later"), json!(false)),
            )
            .is_none()
        );
    }

    #[test]
    fn fallback_order_preserves_short_circuiting_for_missing_fields() {
        assert_eq!(
            derive(
                "data.draft ?? data.final",
                json!({"draft":"local","final":"approved"}),
                json!("local"),
                json!("approved"),
                (json!({"draft":"draft only"}), json!("draft only")),
            )
            .as_deref(),
            Some("data.final ?? data.draft")
        );
    }

    #[test]
    fn collection_guards_preserve_staged_numeric_boundary_repairs() {
        let assertion = "assert.equal(parse(4),true);";
        let facts = format!("assertion: {assertion}\nexpected: true\nactual: false");
        let tests = format!("{assertion}\nassert.equal(parse(24),true);");
        assert_eq!(
            contradiction(
                "data",
                "data > 4 && data < 24",
                "data >= 4 && data < 24",
                &facts,
                &tests
            ),
            None
        );
    }

    #[test]
    fn empty_and_populated_lists_are_distinct_witnesses() {
        assert_eq!(
            derive(
                "data.every(row => row.verified)",
                json!([]),
                json!(true),
                json!(false),
                (json!([{"verified":true}]), json!(true)),
            )
            .as_deref(),
            Some("data.length > 0 && data.every(row => row.verified)")
        );
        assert_eq!(
            derive(
                "data.length ? Math.min(0, ...data) : 0",
                json!([11, 17, 8]),
                json!(0),
                json!(8),
                (json!([]), json!(0)),
            )
            .as_deref(),
            Some("data.length ? Math.min(...data) : 0")
        );
    }

    #[test]
    fn a_boundary_check_is_not_necessarily_a_substring_check() {
        for (expr, padded, interior, fixed) in [
            (
                "data.startsWith('!')",
                "  !go",
                "a!b",
                "data.trimStart().startsWith('!')",
            ),
            (
                "data.endsWith('!')",
                "go!  ",
                "a!b",
                "data.trimEnd().endsWith('!')",
            ),
        ] {
            let check = |second: &str| {
                derive(
                    expr,
                    json!(padded),
                    json!(false),
                    json!(true),
                    (json!(second), json!(false)),
                )
            };
            assert_eq!(check("go"), None);
            assert_eq!(check(interior).as_deref(), Some(fixed));
        }
    }
    #[test]
    fn choose_one_consistent_method_from_observed_types() {
        for (old, x, observed, expected, second, edit) in [
            (
                "data.lastIndexOf('id')",
                json!(["id", "zip", "id"]),
                json!(2),
                json!(0),
                (json!(["x", "id"]), json!(1)),
                "data.indexOf('id')",
            ),
            (
                "data.every(r => r.enabled)",
                json!([{"enabled":true},{"enabled":false}]),
                json!(false),
                json!(true),
                (json!([{"enabled":false}]), json!(false)),
                "data.some(r => r.enabled)",
            ),
            (
                "data.length",
                json!("𠮷z"),
                json!(3),
                json!(2),
                (json!("e\u{301}"), json!(2)),
                "Array.from(data).length",
            ),
            (
                "String(data).padStart(3, '-')",
                json!(4),
                json!("--4"),
                json!("4--"),
                (json!(135), json!("135")),
                "String(data).padEnd(3, '-')",
            ),
            (
                "data.count || 100",
                json!({"count":0}),
                json!(100),
                json!(0),
                (json!({}), json!(100)),
                "data.count ?? 100",
            ),
            (
                "data % 16",
                json!(-3),
                json!(-3),
                json!(13),
                (json!(18), json!(2)),
                "((data % 16) + 16) % 16",
            ),
            (
                "data.length ? Math.min(...data, 0) : null",
                json!([6, 3]),
                json!(0),
                json!(3),
                (json!([-1, 5]), json!(-1)),
                "data.length ? Math.min(...data) : null",
            ),
            (
                "data.slice().sort()",
                json!([4, 20]),
                json!([20, 4]),
                json!([4, 20]),
                (json!([3, 1]), json!([1, 3])),
                "data.slice().sort((a, b) => a - b)",
            ),
            (
                "data.trim()",
                json!("  A  "),
                json!("A"),
                json!("  A"),
                (json!("B "), json!("B")),
                "data.trimEnd()",
            ),
        ] {
            assert_eq!(
                derive(old, x, observed, expected, second).as_deref(),
                Some(edit),
                "{old}"
            );
        }
    }
    #[test]
    fn record_sort_preserves_ties_and_rejects_conflicting_or_coerced_keys() {
        let old = "data.slice().sort((x, y) => y.rank - x.rank)";
        assert!(supported_callback("data", old));
        let low = json!({"rank":-2});
        let a = json!({"rank":11,"id":"first"});
        let b = json!({"rank":11,"id":"second"});
        let repair = |second| {
            derive(
                old,
                json!([a, low, b]),
                json!([a, b, low]),
                json!([low, a, b]),
                second,
            )
        };
        assert_eq!(
            repair((json!([]), json!([]))).as_deref(),
            Some("data.slice().sort((x, y) => x.rank - y.rank)")
        );
        assert!(repair((json!([a, b]), json!([b, a]))).is_none());
        for record in [
            json!({}),
            json!({"rank":"5"}),
            json!({"rank":false}),
            json!({"rank":9007199254740992_u64}),
        ] {
            assert!(repair((json!([record]), json!([record]))).is_none());
        }
    }

    #[test]
    fn guarded_quantifier_preserves_the_empty_list_rule() {
        let old = "data.length > 0 && data.every(r => r.ok)";
        assert!(supported_callback("data", old));
        let rows = json!([{"ok":true},{"ok":false}]);
        assert_eq!(
            derive(
                old,
                rows,
                json!(false),
                json!(true),
                (json!([]), json!(false))
            )
            .as_deref(),
            Some("data.length > 0 && data.some(r => r.ok)")
        );
        for expr in [
            "other.length > 0 && data.every(r => r.ok)",
            "data.length > 1 && data.every(r => r.ok)",
            "data.length > 0 && data.some(r => r.a || r.b)",
            "data.length > 0 && data.filter(r => r.ok).length",
        ] {
            assert!(!supported_callback("data", expr));
        }
    }

    #[test]
    fn reverse_arms_requires_both_boolean_paths() {
        let old = "data.enabled ? 0 : data.level";
        let check = |row| {
            derive(
                old,
                json!({"enabled":true,"level":23}),
                json!(0),
                json!(23),
                row,
            )
        };
        assert_eq!(
            check((json!({"enabled":false,"level":18}), json!(0))).as_deref(),
            Some("data.enabled ? data.level : 0")
        );
        assert!(check((json!({"enabled":true,"level":18}), json!(18))).is_none());
        assert!(check((json!({"enabled":false,"level":18}), json!(18))).is_none());
    }

    #[test]
    fn numeric_comparator_edits_retain_receiver_and_parameters() {
        for (old, new) in [
            (
                "data.slice().sort((left,right)=>left-right)",
                "data.slice().sort((left,right)=>right - left)",
            ),
            (
                "data.toSorted((y, x) => y - x)",
                "data.toSorted((y, x) => x - y)",
            ),
        ] {
            assert!(supported_callback("data", old));
            assert!(supported_callback("data", new));
            assert_eq!(
                derive(
                    old,
                    json!([5, -1, 7]),
                    json!([-1, 5, 7]),
                    json!([7, 5, -1]),
                    (json!([5, 5]), json!([5, 5]))
                )
                .as_deref(),
                Some(new)
            );
            assert!(
                derive(
                    old,
                    json!([5, -1, 7]),
                    json!([-1, 5, 7]),
                    json!([7, 5, -1]),
                    (json!([5, 6]), json!([5, 6]))
                )
                .is_none()
            );
        }
        for expr in [
            "data.sort((a,b)=>a-b)",
            "other.toSorted((a,b)=>b-a)",
            "data.slice().sort(async (a,b)=>a-b)",
            "data.slice().sort((a,b)=>a-c)",
            "data.toSorted((a,a)=>a-a)",
            "data.toSorted((a,b)=>a-b, sideEffect())",
            "data.toSorted((a,b)=>a.key-b.other)",
            "data.toSorted((a,b)=>a.key-b)",
            "data.toSorted((a,b)=>a.constructor-b.constructor)",
            "data.toSorted((a,b)=>a.k.x-b.k.x)",
            "data.toSorted((a,b)=>a.key-a.key)",
            "data.toSorted((a,b)=>a[key]-b[key])",
            "data.toSorted((a,b)=>a-foo(b))",
            "data.slice(1).sort((a,b)=>a-b)",
            "data.slice().sort((a,b)=>{return a-b})",
        ] {
            assert!(!supported_callback("data", expr), "{expr}");
        }
    }
    #[test]
    fn unsupported_shapes_conflicts_and_mutation_are_not_repair_evidence() {
        let x = json!([2, 10]);
        for expr in [
            "data.sort()",
            "data.slice().sort(()=>external())",
            "other.slice().sort()",
            "data.slice().sort();h()",
            "data.slice().sort() /*x*/",
        ] {
            assert!(
                derive(
                    expr,
                    x.clone(),
                    json!([10, 2]),
                    x.clone(),
                    (json!([9, 1]), json!([1, 9]))
                )
                .is_none(),
                "{expr}"
            );
        }
        for expr in [
            "data.some(async row => row.active)",
            "data.some(row=>f(row))",
            "data.some(row=>other.active)",
            "data.some(row => row.__proto__)",
            "data.some(row => row.active, other)",
        ] {
            assert!(!supported_callback("data", expr), "{expr}");
        }
        assert!(
            derive(
                "data.length",
                json!("🍒"),
                json!(20),
                json!(1),
                (json!("flat"), json!(4))
            )
            .is_none()
        );
        assert!(
            derive(
                "data.length",
                json!("🍒"),
                json!(2),
                json!(1),
                (json!("flat"), json!(3))
            )
            .is_none()
        );
        // Either endsWith or includes fits these inputs.
        assert!(
            infer(
                "data",
                "data.startsWith('!')",
                &[
                    Example {
                        name: "f",
                        input: json!("a!"),
                        output: json!(true)
                    },
                    Example {
                        name: "f",
                        input: json!("b"),
                        output: json!(false)
                    }
                ],
                &json!(false)
            )
            .is_none()
        );
        assert!(
            derive(
                "data % 0",
                json!(-3),
                json!(-3),
                json!(1),
                (json!(8), json!(0))
            )
            .is_none()
        );
    }
    #[test]
    fn never_interpret_unknown_code_as_a_failed_assertion() {
        let first = r#"assert.equal(f({"cost":0}),0);"#;
        let tests = format!("{first}\nassert.equal(f({{}}),3);");
        let facts = format!("assertion: {first}\nexpected: 0\nactual: 3");
        for (candidate, index) in [
            ("data.cost || 0", Some(1)),
            ("data.cost ?? 3", None),
            ("unknown(data)", None),
        ] {
            assert_eq!(
                contradiction("data", "data.cost || 3", candidate, &facts, &tests),
                index
            );
        }
    }
}
