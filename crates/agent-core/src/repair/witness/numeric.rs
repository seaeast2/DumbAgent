//! A comparison can change inclusion only where its two operands are equal.
//! Parse the whole expression, including branches skipped by the examples.
use super::Example;
use serde_json::Value;

// Reject integers that may collapse to the same JS Number.
fn number(value: &Value) -> Option<f64> {
    let x = value.as_f64()?;
    (x.abs() < (1u64 << f64::MANTISSA_DIGITS) as f64).then_some(x)
}

enum Expr {
    Input,
    Field(String),
    Literal(Value),
    Finite,
    Integer,
    Compare {
        left: Box<Self>,
        right: Box<Self>,
        greater: bool,
        inclusive: bool,
        offset: usize,
    },
    Equal(Box<Self>, Box<Self>),
    Not(Box<Self>),
    And(Box<Self>, Box<Self>),
    Or(Box<Self>, Box<Self>),
    If(Box<Self>, Box<Self>, Box<Self>),
}

impl Expr {
    // Require boolean conditions. In particular, don't guess JS coercions
    // when a non-numeric example reaches a relational operator.
    fn eval(&self, input: &Value, edit: Option<usize>) -> Option<Value> {
        let eval = |e: &Self| e.eval(input, edit);
        Some(match self {
            Self::Input if input.is_number() || input.is_boolean() || input.is_null() => {
                input.clone()
            }
            Self::Input => return None,
            Self::Field(name) => input.get(name)?.clone(),
            Self::Literal(v) => v.clone(),
            Self::Finite => Value::Bool(input.as_f64().is_some_and(f64::is_finite)),
            Self::Integer => Value::Bool(input.as_f64().is_some_and(|x| x.fract() == 0.0)),
            Self::Compare {
                left,
                right,
                greater,
                inclusive,
                offset,
            } => {
                let x = number(&eval(left)?)?;
                let y = number(&eval(right)?)?;
                Value::Bool(if x == y {
                    *inclusive ^ (edit == Some(*offset))
                } else {
                    (x > y) == *greater
                })
            }
            Self::Equal(a, b) => Value::Bool(number(&eval(a)?)? == number(&eval(b)?)?),
            Self::Not(e) => Value::Bool(!eval(e)?.as_bool()?),
            Self::And(a, b) => Value::Bool(eval(a)?.as_bool()? && eval(b)?.as_bool()?),
            Self::Or(a, b) => Value::Bool(eval(a)?.as_bool()? || eval(b)?.as_bool()?),
            Self::If(test, a, b) => eval(if eval(test)?.as_bool()? { a } else { b })?,
        })
    }
}

struct Parser<'a> {
    param: &'a str,
    rest: &'a str,
    len: usize,
    examples: &'a [Example<'a>],
    edits: Vec<usize>,
}

impl Parser<'_> {
    fn eat(&mut self, token: &str) -> bool {
        if let Some(rest) = self.rest.strip_prefix(token) {
            self.rest = rest.trim_start_matches([' ', '\t']);
            true
        } else {
            false
        }
    }

    fn atom(&mut self, depth: u8) -> Option<Expr> {
        let next = depth.checked_sub(1)?;
        if self.eat("(") {
            let inner = self.expression(next)?;
            return self.eat(")").then_some(inner);
        }
        if self.eat("!") {
            return Some(Expr::Not(Box::new(self.atom(next)?)));
        }
        for (method, guard) in [
            ("Number.isInteger", Expr::Integer),
            ("Number.isFinite", Expr::Finite),
        ] {
            if self.param != "Number" && self.eat(method) {
                return (self.eat("(") && self.eat(self.param) && self.eat(")")).then_some(guard);
            }
        }
        let end = self
            .rest
            .find([' ', '\t', '(', ')', '<', '>', '&', '|', '?', ':', '=', '!'])
            .unwrap_or(self.rest.len());
        let token = &self.rest[..end];
        self.eat(token);
        if token == self.param {
            return Some(Expr::Input);
        }
        if let Some(key) = token
            .strip_prefix(self.param)
            .and_then(|s| s.strip_prefix('.'))
        {
            // Accept only direct own numeric properties on every observed
            // record. Check even operands skipped by a short-circuit guard.
            if self.examples.len() < 2
                || !super::identifier(key)
                || !self
                    .examples
                    .iter()
                    .all(|ex| ex.input.get(key).and_then(number).is_some())
            {
                return None;
            }
            return Some(Expr::Field(key.to_owned()));
        }
        if !matches!(token, "true" | "false" | "null")
            && !token.starts_with(|c: char| c == '-' || c.is_ascii_digit())
        {
            return None;
        }
        let value: Value = serde_json::from_str(token).ok()?;
        if value.is_number() && number(&value)? != token.parse::<f64>().ok()? {
            return None;
        }
        Some(Expr::Literal(value))
    }

    fn comparison(&mut self, depth: u8) -> Option<Expr> {
        if self.eat("typeof ") || self.eat("typeof\t") {
            self.eat(self.param).then_some(())?;
            let negated = self.eat("!==");
            (negated || self.eat("===")).then_some(())?;
            (self.eat("'number'") || self.eat("\"number\"")).then_some(())?;
            // JSON has no non-finite numbers.
            return Some(if negated {
                Expr::Not(Box::new(Expr::Finite))
            } else {
                Expr::Finite
            });
        }
        let left = self.atom(depth)?;
        let offset = self.len - self.rest.len() + 1;
        let Some(op) = ["<=", ">=", "<", ">", "===", "!=="]
            .into_iter()
            .find(|op| self.eat(op))
        else {
            return Some(left);
        };
        let right = self.atom(depth)?;
        let input = &self.examples.first()?.input;
        match (&left, &right) {
            (Expr::Field(a), Expr::Field(b)) if a != b => {}
            (Expr::Input | Expr::Field(_), Expr::Literal(_))
            | (Expr::Literal(_), Expr::Input | Expr::Field(_)) => {}
            _ => return None,
        }
        let x = number(&left.eval(input, None)?)?;
        let y = number(&right.eval(input, None)?)?;
        let (left, right) = (Box::new(left), Box::new(right));
        if matches!(op, "===" | "!==") {
            // Equality is a guard, never a candidate for changing inclusion.
            let equal = Expr::Equal(left, right);
            return Some(if op == "!==" {
                Expr::Not(Box::new(equal))
            } else {
                equal
            });
        }
        if x == y {
            self.edits.push(offset);
        }
        Some(Expr::Compare {
            left,
            right,
            greater: op.starts_with('>'),
            inclusive: op.ends_with('='),
            offset,
        })
    }

    fn conjunction(&mut self, depth: u8) -> Option<Expr> {
        let mut expr = self.comparison(depth)?;
        while self.eat("&&") {
            expr = Expr::And(Box::new(expr), Box::new(self.comparison(depth)?));
        }
        Some(expr)
    }

    fn expression(&mut self, depth: u8) -> Option<Expr> {
        let mut expr = self.conjunction(depth)?;
        while self.eat("||") {
            expr = Expr::Or(Box::new(expr), Box::new(self.conjunction(depth)?));
        }
        if self.eat("?") {
            let yes = self.expression(depth.checked_sub(1)?)?;
            self.eat(":").then_some(())?;
            let no = self.expression(depth - 1)?;
            expr = Expr::If(Box::new(expr), Box::new(yes), Box::new(no));
        }
        Some(expr)
    }
}

fn agrees(result: Option<Value>, expected: &Value) -> bool {
    let Some(result) = result else {
        return false;
    };
    if let (Some(a), Some(b)) = (number(&result), number(expected)) {
        return a.to_bits() == b.to_bits();
    }
    (expected.is_boolean() || expected.is_null()) && &result == expected
}

pub(super) fn infer(
    param: &str,
    body: &str,
    examples: &[Example<'_>],
    actual: &Value,
) -> Option<(&'static str, String)> {
    let (fail, other) = examples.split_first()?;
    if param.is_empty()
        || body.len() > 600
        || examples.len() > 128
        || body.contains(['\r', '\n'])
        || !body.contains(['<', '>'])
        || agrees(Some(actual.clone()), &fail.output)
        || examples
            .iter()
            .any(|e| e.input.is_number() && number(&e.input).is_none())
    {
        return None;
    }
    let mut parser = Parser {
        param,
        rest: body.trim_start_matches([' ', '\t']),
        len: body.len(),
        examples,
        edits: vec![],
    };
    let expr = parser.expression(16)?;
    if !parser.rest.is_empty()
        || !agrees(expr.eval(&fail.input, None), actual)
        || !other
            .iter()
            .all(|e| agrees(expr.eval(&e.input, None), &e.output))
    {
        return None;
    }
    let mut valid = parser.edits.into_iter().filter(|&pos| {
        examples
            .iter()
            .all(|e| agrees(expr.eval(&e.input, Some(pos)), &e.output))
    });
    let pos = valid.next()?;
    if valid.next().is_some() {
        return None;
    }
    let mut edited = body.to_owned();
    let inclusion = if body[pos..].starts_with('=') {
        edited.remove(pos);
        "Make the comparison strict: equal operands now give false"
    } else {
        edited.insert(pos, '=');
        "Make the comparison inclusive: equal operands now give true"
    };
    Some((inclusion, edited))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn example(input: Value, output: Value) -> Example<'static> {
        Example {
            name: "f",
            input,
            output,
        }
    }

    #[test]
    fn changes_only_the_observed_endpoint_in_a_conditional_chain() {
        let cases = [
            example(json!(-1.5), json!(0)),
            example(json!(-2), json!(-1)),
            example(json!(2), json!(1)),
            example(json!(null), json!(null)),
        ];
        let body = "!Number.isFinite(n) ? null : (-1.5 >= n) ? -1 : n < 2 ? 0 : 1";
        let edited = infer("n", body, &cases, &json!(-1)).unwrap().1;
        assert_eq!(
            edited,
            "!Number.isFinite(n) ? null : (-1.5 > n) ? -1 : n < 2 ? 0 : 1"
        );
    }

    #[test]
    fn observes_precedence_and_short_circuiting_in_guards() {
        let cases = [
            example(json!(4), json!(true)),
            example(json!("4"), json!(false)),
            example(json!(4.5), json!(false)),
            example(json!(-2), json!(true)),
            example(json!(9), json!(false)),
        ];
        let body = "Number.isInteger(x) && (x < 0 || (x)>4 && x < 9)";
        assert_eq!(
            infer("x", body, &cases, &json!(false)).unwrap().1,
            "Number.isInteger(x) && (x < 0 || (x)>=4 && x < 9)"
        );
        let body = "typeof x === 'number' && !(x <= 4 || x >= 9) && Number.isInteger(x)";
        assert_eq!(
            infer("x", body, &cases[..3], &json!(false)).unwrap().1,
            "typeof x === 'number' && !(x < 4 || x >= 9) && Number.isInteger(x)"
        );
    }

    #[test]
    fn compares_numeric_fields_without_editing_independent_guards() {
        let cases = [
            example(json!({"low":7, "high":7, "errors":0}), json!(false)),
            example(json!({"low":1, "high":8, "errors":0}), json!(true)),
            example(json!({"low":2, "high":8, "errors":1}), json!(false)),
        ];
        for (body, expected) in [
            (
                "r.low<=r.high && r.errors===0",
                "r.low<r.high && r.errors===0",
            ),
            (
                "1 !== r.errors && r.high >= r.low",
                "1 !== r.errors && r.high > r.low",
            ),
        ] {
            assert_eq!(infer("r", body, &cases, &json!(true)).unwrap().1, expected);
        }
        let limit = [
            example(json!({"count":3}), json!(true)),
            example(json!({"count":5}), json!(true)),
        ];
        assert_eq!(
            infer("r", "3 < r.count", &limit, &json!(false)).unwrap().1,
            "3 <= r.count"
        );
    }

    #[test]
    fn rejects_incomplete_or_ambiguous_record_comparisons() {
        let fail = || example(json!({"a":4,"b":4}), json!(false));
        let cases = [fail(), example(json!({"a":2,"b":4}), json!(true))];
        for expr in [
            "r.a<=r.b && r.a<=4",
            "r.a<=r.b && r.a==2",
            "r.a<=r.b || r.other===0",
            "r.a<=r.b || r.constructor===1",
            "r.a<=r.b || r.b.value===1",
            "r.a<=r.b || r['b']===0",
            "r.a<=other.b",
            "r.a<=r.a",
            "r.a<=r.b || call()",
        ] {
            assert!(infer("r", expr, &cases, &json!(true)).is_none(), "{expr}");
        }
        for invalid in [
            json!(null),
            json!("2"),
            json!({}),
            json!(9007199254740992u64),
        ] {
            let examples = [fail(), example(json!({"a":invalid,"b":4}), json!(true))];
            assert!(infer("r", "r.a<=r.b", &examples, &json!(true)).is_none());
        }
        assert!(infer("r", "r.a<=r.b", &[fail()], &json!(true)).is_none());
    }

    #[test]
    fn rejects_ambiguous_or_unverified_changes() {
        let cases = [
            example(json!(3), json!(true)),
            example(json!(2), json!(false)),
        ];
        for body in [
            "n>3 || n>3",
            "n>3 && n>3",
            "n>4",
            "n<3",
            "n>=3",
            "n>3 ? true : unknown()",
            "n>3 ? other : false",
            "n>3 && Number.isFinite(n,0)",
            "n>3 || (n+1)>6",
            "n>3 /*comment*/",
            "n>03",
            "n>3>1",
        ] {
            assert!(infer("n", body, &cases, &json!(false)).is_none(), "{body}");
        }
        assert!(infer("n", "n>3", &cases, &json!(true)).is_none());
        assert!(infer("n", "n>3", &cases, &json!(null)).is_none());
        assert!(
            infer(
                "n",
                &format!("{}n>3{}", "(".repeat(32), ")".repeat(32)),
                &cases,
                &json!(false)
            )
            .is_none()
        );
    }
}
