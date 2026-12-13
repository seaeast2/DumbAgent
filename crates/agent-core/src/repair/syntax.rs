//! Check a proposed single-line repair without running project code. The
//! parser is a syntax guard, not a proof of behavior or a security boundary.
use anyhow::{Result, ensure};
use tree_sitter::{Node, Parser, Tree};

pub(super) fn parse(source: &str) -> Option<Tree> {
    let mut parser = Parser::new();
    parser
        .set_language(&tree_sitter_javascript::LANGUAGE.into())
        .ok()?;
    let tree = parser.parse(source, None)?;
    let root = tree.root_node();
    (!root.has_error() && root.named_child_count() == 1).then_some(tree)
}

// Return the body only if the whole statement is an arrow declaration,
// its export, or its assignment. Do not select a nested callback.
fn body(tree: &Tree) -> Option<Node<'_>> {
    let mut node = tree.root_node().named_child(0)?;
    for _ in 0..8 {
        node = match node.kind() {
            "export_statement" => node
                .child_by_field_name("declaration")
                .or_else(|| node.child_by_field_name("value"))?,
            "expression_statement"
            | "parenthesized_expression"
            | "lexical_declaration"
            | "variable_declaration"
                if node.named_child_count() == 1 =>
            {
                node.named_child(0)?
            }
            "variable_declarator" => node.child_by_field_name("value")?,
            "assignment_expression" => node.child_by_field_name("right")?,
            "arrow_function" => return node.child_by_field_name("body"),
            _ => return None,
        };
    }
    None
}

// Compare syntax, including operators and literal spelling. Parentheses
// that alter operator grouping still produce a different subtree.
fn shape(node: Node<'_>, source: &str, level: u8, result: &mut Vec<(u16, String)>) -> Option<()> {
    let level = level.checked_sub(1)?;
    if node.kind() == "comment" || node.kind() == "empty_statement" {
        return None;
    }
    if node.kind() == "parenthesized_expression" && node.named_child_count() == 1 {
        return shape(node.named_child(0)?, source, level, result);
    }
    if node.kind() == "string" {
        let quoted = source.get(node.byte_range())?;
        let inner = quoted.get(1..quoted.len().checked_sub(1)?)?;
        if !inner.contains('\\') {
            result.push((node.kind_id(), inner.to_owned()));
            return Some(());
        }
    }
    if node.child_count() == 0 {
        if node.kind() != ";" {
            result.push((node.kind_id(), source.get(node.byte_range())?.to_owned()));
        }
        return Some(());
    }
    result.push((node.kind_id(), String::new()));
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        shape(child, source, level, result)?;
    }
    result.push((u16::MAX, String::new()));
    Some(())
}

fn fingerprint(node: Node<'_>, source: &str) -> Option<Vec<(u16, String)>> {
    let mut result = Vec::new();
    shape(node, source, 64, &mut result)?;
    Some(result)
}

fn single_expression(node: Node<'_>, depth: u8) -> bool {
    if depth == 0
        || matches!(
            node.kind(),
            "statement_block"
                | "sequence_expression"
                | "assignment_expression"
                | "augmented_assignment_expression"
                | "update_expression"
                | "class"
                | "function_expression"
                | "generator_function"
                | "yield_expression"
                | "await_expression"
                | "comment"
        )
    {
        return false;
    }
    let mut cursor = node.walk();
    node.named_children(&mut cursor)
        .all(|child| single_expression(child, depth - 1))
}

pub(super) fn check(original: &str, candidate: &str) -> Result<()> {
    let before =
        parse(original).ok_or_else(|| anyhow::anyhow!("기존 문장 범위를 확인할 수 없습니다"))?;
    let after = parse(candidate)
        .ok_or_else(|| anyhow::anyhow!("문법 오류 없는 JavaScript 문장 한 개가 필요합니다"))?;
    let (old, new) = if let Some(lhs) = body(&before) {
        let rhs = body(&after).ok_or_else(|| anyhow::anyhow!("기존 화살표 함수가 필요합니다"))?;
        let edges = |s: &str, n: Node<'_>| {
            (
                s[..n.start_byte()].trim_end().to_owned(),
                s[n.end_byte()..]
                    .trim()
                    .trim_end_matches(';')
                    .trim()
                    .to_owned(),
            )
        };
        ensure!(
            edges(original, lhs) == edges(candidate, rhs),
            "기존 함수의 선언과 매개변수를 유지하세요"
        );
        ensure!(
            single_expression(rhs, 64),
            "부수 동작을 추가하지 말고 반환식만 변경하세요"
        );
        (lhs, rhs)
    } else {
        (before.root_node(), after.root_node())
    };
    let prev = fingerprint(old, original)
        .ok_or_else(|| anyhow::anyhow!("기존 구문을 단일 변경으로 대조할 수 없습니다"))?;
    let next = fingerprint(new, candidate)
        .ok_or_else(|| anyhow::anyhow!("새 구문을 단일 변경으로 대조할 수 없습니다"))?;
    ensure!(
        prev != next,
        "실패한 연산을 바꾸세요. 공백, 괄호, 따옴표 또는 끝 기호만 달라졌습니다"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compare_real_subtrees_not_just_stripped_source() {
        let old = "module.exports = x => x / (3 * 7);";
        assert!(check(old, "module.exports = x => x / 3 * 7;").is_ok());
        assert!(check(old, "module.exports = x => ((x/(3*7)))").is_err());
        assert!(
            check(
                "const f = x => x.trim() + 'x';",
                "const f = x => x.trim()+\"x\""
            )
            .is_err()
        );
        assert!(
            check(
                "export default x => x;",
                "export default x => x.map(v => v + 1);"
            )
            .is_ok()
        );
        assert!(
            check(
                "export const f = a => a;",
                "export const f = a => a ?? null;"
            )
            .is_ok()
        );
        assert!(
            check(
                "const f = x => x;",
                "const f = x => x.replace(/\\s+/g, ' ');"
            )
            .is_ok()
        );
    }

    #[test]
    fn one_expression_preserves_the_binding_and_rejects_trailing_statements() {
        for candidate in [
            "module.exports = value => value + ;",
            "module.exports = value => value + 1; other();",
            "module.exports = value => (other(), value + 1);",
            "module.exports = value => value = 1;",
            "module.exports = value => {return value + 1;};",
            "module.exports = value => value /* hidden */ + 1;",
            "module.exports = other => other + 1;",
            "other = value => value + 1;",
            "module.exports = value => value ++;",
            "module.exports = value => value + 1, other();",
        ] {
            assert!(
                check("module.exports = value => value;", candidate).is_err(),
                "{candidate}"
            );
        }
    }
}
