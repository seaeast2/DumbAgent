//! Small arithmetic grammar. Keep decimals exact, including intermediate values.
use agent_core::ToolFailure;
use anyhow::{Result, ensure};
use num_bigint::BigInt;
use num_rational::BigRational;

pub(super) fn calculate(expression: &str) -> Result<String> {
    ensure!(expression.len() <= 256, "expression exceeds 256 bytes");
    if expression
        .chars()
        .any(|c| !c.is_ascii_digit() && !c.is_whitespace() && !".+-*/×÷()%".contains(c))
    {
        return Err(anyhow::anyhow!("unsupported operation").context(ToolFailure::Unsupported));
    }
    calculate_valid(expression).map_err(|err| {
        if err.is::<ToolFailure>() {
            err
        } else {
            err.context(ToolFailure::InvalidArgs)
        }
    })
}

fn calculate_valid(expression: &str) -> Result<String> {
    let mut parser = Parser(expression);
    let value = parser.sum(0)?;
    ensure!(
        parser.0.trim().is_empty(),
        "unexpected character in expression"
    );
    // Report a fraction instead of silently rounding repeating or long decimals.
    let mut scale = BigInt::from(1);
    for places in 0..=32 {
        if &scale % value.denom() == BigInt::from(0) {
            let digits = (value.numer() * scale / value.denom()).to_string();
            if places == 0 {
                return Ok(digits);
            }
            let sign = if digits.starts_with('-') { "-" } else { "" };
            let digits = format!(
                "{:0>width$}",
                digits.trim_start_matches('-'),
                width = places + 1
            );
            let (whole, part) = digits.split_at(digits.len() - places);
            return Ok(format!("{sign}{whole}.{part}"));
        }
        scale *= 10;
    }
    Ok(value.to_string())
}

struct Parser<'a>(&'a str);

impl Parser<'_> {
    fn take(&mut self, token: char) -> bool {
        if let Some(rest) = self.0.trim_start().strip_prefix(token) {
            self.0 = rest;
            true
        } else {
            false
        }
    }

    fn sum(&mut self, depth: usize) -> Result<BigRational> {
        let mut value = self.product(depth)?;
        loop {
            if self.take('+') {
                value += self.product(depth)?;
            } else if self.take('-') {
                value -= self.product(depth)?;
            } else {
                return Ok(value);
            }
        }
    }

    fn product(&mut self, depth: usize) -> Result<BigRational> {
        let mut value = self.factor(depth)?;
        loop {
            if self.take('*') || self.take('×') {
                value *= self.factor(depth)?;
            } else if self.take('/') || self.take('÷') {
                let divisor = self.factor(depth)?;
                if divisor == BigRational::from_integer(0.into()) {
                    return Err(anyhow::anyhow!("division by zero").context(ToolFailure::Undefined));
                }
                value /= divisor;
            } else {
                return Ok(value);
            }
        }
    }

    fn factor(&mut self, depth: usize) -> Result<BigRational> {
        ensure!(depth <= 16, "too many nested parentheses");
        let minus = self.take('-');
        if !minus {
            self.take('+');
        }
        let mut value = if self.take('(') {
            let value = self.sum(depth + 1)?;
            ensure!(self.take(')'), "missing closing parenthesis");
            value
        } else {
            let input = self.0.trim_start();
            let end = input
                .bytes()
                .take_while(|b| b.is_ascii_digit() || *b == b'.')
                .count();
            let (token, rest) = input.split_at(end);
            self.0 = rest;
            let (whole, decimal) = token.split_once('.').unwrap_or((token, ""));
            ensure!(
                !decimal.contains('.') && !(whole.is_empty() && decimal.is_empty()),
                "expected decimal number"
            );
            let numerator = format!("{whole}{decimal}").parse::<BigInt>()?;
            BigRational::new(numerator, BigInt::from(10).pow(decimal.len() as u32))
        };
        if self.take('%') {
            value /= BigInt::from(100);
        }
        Ok(if minus { -value } else { value })
    }
}
