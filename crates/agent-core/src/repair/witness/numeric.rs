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
    Literal(Value),
    Finite,
    Integer,
    Compare {
        boundary: f64,
        greater: bool,
        inclusive: bool,
        offset: usize,
    },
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
            Self::Literal(v) => v.clone(),
            Self::Finite => Value::Bool(input.as_f64().is_some_and(f64::is_finite)),
            Self::Integer => Value::Bool(input.as_f64().is_some_and(|x| x.fract() == 0.0)),
            Self::Compare {
                boundary,
                greater,
                inclusive,
                offset,
            } => {
                let x = input.as_f64()?;
                Value::Bool(if x == *boundary {
                    *inclusive ^ (edit == Some(*offset))
                } else {
                    (x > *boundary) == *greater
                })
            }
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
    failed: f64,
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
            .find([' ', '\t', '(', ')', '<', '>', '&', '|', '?', ':'])
            .unwrap_or(self.rest.len());
        let token = &self.rest[..end];
        self.eat(token);
        if token == self.param {
            return Some(Expr::Input);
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
        let Some(op) = ["<=", ">=", "<", ">"].into_iter().find(|op| self.eat(op)) else {
            return Some(left);
        };
        let (literal, reversed) = match (left, self.atom(depth)?) {
            (Expr::Input, Expr::Literal(n)) => (n, false),
            (Expr::Literal(n), Expr::Input) => (n, true),
            _ => return None,
        };
        let boundary = literal.as_f64()?;
        if boundary == self.failed {
            self.edits.push(offset);
        }
        Some(Expr::Compare {
            boundary,
            greater: op.starts_with('>') ^ reversed,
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
        failed: number(&fail.input)?,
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
