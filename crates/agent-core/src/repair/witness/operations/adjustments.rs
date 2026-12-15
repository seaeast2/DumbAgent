//! Output adjustments require evidence on both sides of a boundary. All
//! proposed expressions go through the normal preview and approval flow.
use super::{Example, Expr, integer, syntax, truthy};
use serde_json::Value;

enum FieldTest {
    Truthy,
    Present,
}

pub(super) struct Predicate<'a> {
    key: &'a str,
    negated: bool,
    test: FieldTest,
}

impl Predicate<'_> {
    pub(super) fn matches(&self, item: &Value) -> Option<bool> {
        let field = item.as_object()?.get(self.key).unwrap_or(&Value::Null);
        let result = match self.test {
            FieldTest::Truthy => truthy(field)?,
            FieldTest::Present => !field.is_null(),
        };
        Some(result != self.negated)
    }
}

impl<'a> Expr<'a> {
    // A non-null JSON value can still be falsy. Keep these two tests
    // distinct. Only accept a direct projection of the callback argument.
    pub(super) fn filter_condition(self) -> Option<Predicate<'a>> {
        if let Some((key, negated)) = self.projection(true) {
            return Some(Predicate {
                key,
                negated,
                test: FieldTest::Truthy,
            });
        }
        let (name, body) = self.predicate()?;
        if body.node.kind() != "binary_expression"
            || body.node.child_count() != 3
            || body.child("right")?.node.kind() != "null"
        {
            return None;
        }
        let negated = match body.child("operator")?.text() {
            "==" => true,
            "!=" => false,
            _ => return None,
        };
        let left = body.child("left")?;
        let (receiver, key) = left.plain_member()?;
        (receiver.text() == name && left.node.child(1)?.kind() == ".").then_some(Predicate {
            key,
            negated,
            test: FieldTest::Present,
        })
    }

    fn predicate_edit(self, examples: &[Example<'_>]) -> Option<(String, &'static str)> {
        let (key, negated) = self.projection(true)?;
        let (_, body) = self.predicate()?;
        let mut absent = false;
        let mut falsy = false;
        for ex in examples {
            for row in ex.input.as_array()? {
                let field = row.as_object()?.get(key).unwrap_or(&Value::Null);
                absent |= field.is_null();
                falsy |= !field.is_null() && !truthy(field)?;
            }
        }
        if !absent || !falsy {
            return None;
        }
        let member = if negated {
            body.child("argument")?
        } else {
            body
        };
        let (op, description) = if negated {
            (
                "==",
                "Keep only records with a null or missing field. Exclude zero, false and empty strings.",
            )
        } else {
            (
                "!=",
                "Keep records with a present, non-null field, including zero, false and empty strings.",
            )
        };
        let mut result = self.code.to_owned();
        result.replace_range(
            body.node.byte_range(),
            &format!("{} {op} null", member.text()),
        );
        Some((result, description))
    }

    pub(super) fn adjustments(
        self,
        param: &str,
        examples: &[Example<'_>],
    ) -> Vec<(String, &'static str)> {
        let mut changes = Vec::new();
        if let Some((receiver, method, args)) = self.method()
            && args.node.child_count() == 3
            && method.text() == "filter"
            && receiver.text() == param
            && let Some((code, reason)) = args.nth(0).and_then(|cb| cb.predicate_edit(examples))
        {
            if code.len() <= 600 {
                changes.push((code, reason));
            }
            return changes;
        }
        // Re-evaluate the original for independent examples too. A wrapper
        // must not hide an unsupported operand behind its boundary.
        let Some(values) = examples
            .iter()
            .map(|ex| {
                Some((
                    integer(&self.read(param, &ex.input, 16)?)?,
                    integer(&ex.output)?,
                ))
            })
            .collect::<Option<Vec<_>>>()
        else {
            return changes;
        };
        if let Some((_, method, args)) = self.method()
            && matches!(method.text(), "indexOf" | "lastIndexOf")
            && args.node.child_count() == 3
            && values.contains(&(-1, 0))
            && values.iter().any(|&(x, _)| x >= 0)
            && values.iter().all(|&(x, y)| x + 1 == y)
        {
            changes.push((
                format!("{} + 1", self.text()),
                "Use one-based positions and return zero for a missing match.",
            ));
        }
        if param != "Math"
            && self.node.kind() == "binary_expression"
            && self
                .child("operator")
                .is_some_and(|op| matches!(op.text(), "-" | "+" | "*"))
        {
            let (observed, expected) = values[0];
            if observed != 0
                && expected == 0
                && values
                    .iter()
                    .any(|&(x, y)| x == y && x != 0 && x.signum() != observed.signum())
            {
                let (method, description) = if observed < 0 {
                    (
                        "max",
                        "Clamp negative results to zero. Leave positive results unchanged.",
                    )
                } else {
                    (
                        "min",
                        "Clamp positive results to zero. Leave negative results unchanged.",
                    )
                };
                changes.push((format!("Math.{method}(0, {})", self.text()), description));
            }
        }
        changes.retain(|(code, _)| code.len() <= 600);
        changes
    }
}

// Node escapes an unpaired UTF-16 code unit in a quoted TAP scalar. An
// escaped backslash, a replacement character or a valid pair is not one.
pub(in crate::repair::witness) fn surrogate(raw: &str) -> Option<u16> {
    let digits = raw.strip_prefix("'\\u")?.strip_suffix('\'')?;
    if digits.len() != 4 || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let unit = u16::from_str_radix(digits, 16).ok()?;
    (0xd800..=0xdfff).contains(&unit).then_some(unit)
}

pub(in crate::repair::witness) fn code_point(
    param: &str,
    body: &str,
    examples: &[Example<'_>],
    actual: u16,
) -> Option<(&'static str, String)> {
    if param == "Array" || examples.len() < 2 || body.len() > 600 {
        return None;
    }
    let tree = syntax::parse(body)?;
    let (receiver, method, args) = Expr::root(body, &tree)?.method()?;
    if receiver.text() != param || receiver.node.kind() != "identifier" {
        return None;
    }
    let last = match (method.text(), args.node.child_count()) {
        ("slice" | "substring", 5) if args.nth(0)?.text() == "0" && args.nth(1)?.text() == "1" => {
            false
        }
        ("charAt", 3) if args.nth(0)?.text() == "0" => false,
        ("slice", 3) if args.nth(0)?.text() == "-1" => true,
        _ => return None,
    };
    let fail = examples.first()?.input.as_str()?;
    let mut units = fail.encode_utf16();
    let observed = if last { units.last() } else { units.next() };
    if observed != Some(actual) {
        return None;
    }
    for ex in examples {
        let mut points = ex.input.as_str()?.chars();
        let point = if last {
            points.next_back()
        } else {
            points.next()
        };
        if ex.output.as_str()? != point.map(String::from).unwrap_or_default() {
            return None;
        }
    }
    let access = if last { ".at(-1)" } else { "[0]" };
    Some((
        "Read a whole Unicode code point at the same end. Empty text stays empty.",
        format!("Array.from({param}){access} ?? ''"),
    ))
}
