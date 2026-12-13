//! Resolve an observed export to one return expression. The model never
//! supplies offsets or the surrounding source used for an approved patch.
use super::syntax;
use std::ops::Range;
use tree_sitter::{Node, Parser};

#[derive(Clone, Debug)]
pub(super) struct Function {
    pub(super) param: String,
    pub(super) expression: String,
    pub(super) original: String,
    source: String,
    slot: Slot,
}

#[derive(Clone, Debug)]
struct Slot {
    param: Range<usize>,
    expression: Range<usize>,
    fragment: Range<usize>,
}

fn one(node: Node<'_>) -> Option<Node<'_>> {
    (node.named_child_count() == 1).then(|| node.named_child(0))?
}

// Reject a second, indirect CommonJS export, including assignments inside
// conditionals. Do not treat strings or comments as identifiers.
fn check_commonjs(root: Node<'_>, source: &str, lhs: Option<Range<usize>>) -> Option<()> {
    let mut cursor = root.walk();
    loop {
        let node = cursor.node();
        if node.kind() == "export_statement" && node.parent()? != root {
            return None;
        }
        if node.kind() == "identifier"
            && matches!(source.get(node.byte_range())?, "module" | "exports")
            && !lhs.as_ref().is_some_and(|r| r.contains(&node.start_byte()))
        {
            return None;
        }
        if cursor.goto_first_child() {
            continue;
        }
        while !cursor.goto_next_sibling() {
            if !cursor.goto_parent() {
                return Some(());
            }
        }
    }
}

fn exported<'a>(root: Node<'a>, source: &str) -> Option<(Node<'a>, Node<'a>)> {
    let mut selected = None;
    let mut lhs = None;
    let mut cursor = root.walk();
    for stmt in root.named_children(&mut cursor) {
        let value = match stmt.kind() {
            "export_statement" => stmt
                .child_by_field_name("declaration")
                .or_else(|| stmt.child_by_field_name("value"))
                .or_else(|| {
                    // A local export clause may rename a single binding.
                    // A re-export also has a source and never fits here.
                    let clause = one(stmt)?;
                    if clause.kind() != "export_clause" {
                        return None;
                    }
                    one(clause)?.child_by_field_name("name")
                })?,
            "expression_statement" => {
                let assignment = one(stmt)?;
                if assignment.kind() != "assignment_expression" {
                    continue;
                }
                let left = assignment.child_by_field_name("left")?;
                let text = source.get(left.byte_range())?;
                if left.kind() != "member_expression"
                    || !(text == "module.exports"
                        || matches!(
                            source.get(left.child_by_field_name("object")?.byte_range())?,
                            "exports" | "module.exports"
                        ))
                {
                    return None;
                }
                lhs = Some(left.byte_range());
                assignment.child_by_field_name("right")?
            }
            _ => continue,
        };
        if selected.replace((stmt, value)).is_some() {
            return None;
        }
    }
    check_commonjs(root, source, lhs)?;
    let (mut declaration, mut value) = selected?;
    // Also handle "function f(x) { ... } module.exports = f". Resolve
    // only a single top-level binding. Do not follow calls or re-exports.
    if value.kind() == "identifier" {
        let name = source.get(value.byte_range())?;
        let mut found = None;
        for stmt in root.named_children(&mut cursor) {
            let def = match stmt.kind() {
                "function_declaration" => stmt,
                "lexical_declaration" if stmt.child(0)?.kind() == "const" => one(stmt)?,
                _ => continue,
            };
            if source.get(def.child_by_field_name("name")?.byte_range())? == name
                && found.replace(stmt).is_some()
            {
                return None;
            }
        }
        declaration = found?;
        value = declaration;
    }
    if value.kind() == "lexical_declaration" && value.child(0)?.kind() == "const" {
        let def = one(value)?;
        if def.child_by_field_name("name")?.kind() != "identifier" {
            return None;
        }
        value = def.child_by_field_name("value")?;
    }
    match value.kind() {
        "function_expression" | "function_declaration" => {
            value.child_by_field_name("name")?;
        }
        "arrow_function" => (),
        _ => return None,
    }
    Some((declaration, value))
}

fn single_line(text: &str) -> bool {
    !text.trim().is_empty()
        && text.len() <= 600
        && !text.contains(['\r', '\n', '\0', '\u{2028}', '\u{2029}'])
}

fn resolve(source: &str) -> Option<Slot> {
    let mut parser = Parser::new();
    parser
        .set_language(&tree_sitter_javascript::LANGUAGE.into())
        .ok()?;
    let tree = parser.parse(source, None)?;
    let root = tree.root_node();
    if root.has_error() {
        return None;
    }
    let (declaration, function) = exported(root, source)?;
    let param = function
        .child_by_field_name("parameter")
        .or_else(|| one(function.child_by_field_name("parameters")?))?;
    if param.kind() != "identifier" || !single_line(source.get(param.byte_range())?) {
        return None;
    }
    let body = function.child_by_field_name("body")?;
    let (fragment, expression) = if body.kind() == "statement_block" {
        let mut cursor = body.walk();
        let mut selected = None;
        for stmt in body.named_children(&mut cursor) {
            match stmt.kind() {
                "comment" => continue,
                "lexical_declaration" if selected.is_none() => (),
                "return_statement" if selected.is_none() => selected = Some(stmt),
                _ => return None,
            }
        }
        let statement = selected?;
        (statement, one(statement)?)
    } else {
        (declaration, body)
    };
    if fragment.byte_range().len() > 2048
        || !single_line(source.get(expression.byte_range())?)
        || matches!(
            expression.kind(),
            "sequence_expression" | "assignment_expression" | "arrow_function"
        )
    {
        return None;
    }
    Some(Slot {
        param: param.byte_range(),
        expression: expression.byte_range(),
        fragment: fragment.byte_range(),
    })
}

pub(super) fn locate(path: &str, observed: &str) -> Option<Function> {
    if ![".js", ".mjs", ".cjs"]
        .iter()
        .any(|ext| path.ends_with(ext))
        || path.contains(['\n', '\r', '\0'])
        || path.len() > 1024
        || observed.len() > 16 * 1024
    {
        return None;
    }
    let mut source = String::new();
    for (i, row) in observed.lines().enumerate() {
        let text = row.strip_prefix(&format!("{path}:{}: ", i + 1))?;
        if text.contains(['\r', '\0', '\u{2028}', '\u{2029}']) {
            return None;
        }
        source.push_str(text);
        source.push('\n');
    }
    let slot = resolve(&source)?;
    let original = source.get(slot.fragment.clone())?;
    if source.find(original)? != source.rfind(original)? {
        return None;
    }
    Some(Function {
        param: source.get(slot.param.clone())?.to_owned(),
        expression: source.get(slot.expression.clone())?.to_owned(),
        original: original.to_owned(),
        source,
        slot,
    })
}

impl Function {
    // Reconstruct only the exact fragment already applied in this turn. If
    // the edit can't be explained by our previous slot, a fresh read is needed.
    pub(super) fn after(&self, path: &str, fragment: &str) -> Option<Self> {
        if fragment.len() > 2048 {
            return None;
        }
        let mut source = self.source.clone();
        source.replace_range(self.slot.fragment.clone(), fragment);
        let numbered = source
            .lines()
            .enumerate()
            .map(|(i, row)| format!("{path}:{}: {row}\n", i + 1))
            .collect::<String>();
        let new = locate(path, &numbered)?;
        (new.original == fragment && self.replace(&new.expression)? == fragment).then_some(new)
    }

    pub(super) fn replace(&self, expression: &str) -> Option<String> {
        if !single_line(expression) {
            return None;
        }
        let expression = expression.trim();
        // A bare object after => is a block in JavaScript, even when the
        // parser can also reduce the tokens to an object literal.
        if expression.starts_with('{') && !self.original.starts_with("return ") {
            return None;
        }
        // Check only the editable subtree for syntax, no-ops and forbidden
        // statement shapes. Parentheses allow object literals in returns.
        let arrow = |s: &str| format!("x => ({s});");
        syntax::check(&arrow(&self.expression), &arrow(expression)).ok()?;
        let mut source = self.source.clone();
        source.replace_range(self.slot.expression.clone(), expression);
        // In its original context the proposed expression must occupy the
        // same slot and consume exactly the inserted bytes.
        let after = resolve(&source)?;
        if after.param != self.slot.param
            || after.expression.start != self.slot.expression.start
            || source.get(after.expression.clone())? != expression
            || after.fragment.start != self.slot.fragment.start
            || source.len() - after.fragment.end != self.source.len() - self.slot.fragment.end
        {
            return None;
        }
        Some(source.get(after.fragment)?.to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(source: &str) -> Option<Function> {
        let numbered = source
            .lines()
            .enumerate()
            .map(|(i, row)| format!("src/한 글.js:{}: {row}\n", i + 1))
            .collect::<String>();
        locate("src/한 글.js", &numbered)
    }

    #[test]
    fn isolate_named_returns_in_modules_and_keep_unrelated_code() {
        for source in [
            "const cap = 2;\nexport function keep(\n  value\n) {\n  return value + cap;\n}\n",
            "'use strict';\nfunction keep(value) {\n  return value + cap;\n}\nmodule.exports = keep;",
            "// exports.other = false\nmodule.exports = function keep(value) {\n return value + cap;\n};",
            "export const keep = (value) => {\n const cap = 3;\n return value + cap;\n};",
            "exports.keep = value => {\r\n  // 설명\r\n  return value + cap;\r\n};",
            "export default function keep(value) { return value + cap; }",
            "function keep(value) { return value + cap; }\nexport { keep as publicName };",
        ] {
            let f = read(source).unwrap_or_else(|| panic!("{source}"));
            assert_eq!(f.param, "value");
            assert_eq!(f.expression, "value + cap");
            assert_eq!(f.original, "return value + cap;");
            assert_eq!(
                f.replace("value - cap").as_deref(),
                Some("return value - cap;")
            );
        }
    }

    #[test]
    fn multiline_arrow_preserves_header_and_trailing_semicolon() {
        let source = "export const size = (\n    list\n) =>\n    list.length;";
        let f = read(source).unwrap();
        assert_eq!(f.original, source);
        assert_eq!(
            f.replace("list.length + 1"),
            Some(source.replace("length", "length + 1"))
        );
        assert!(f.replace("{ answer: list.length }").is_none());
    }

    #[test]
    fn only_one_unambiguous_export_and_return() {
        for source in [
            "function helper(x) { return x; }",
            "export function f(x, y) { return x; }",
            "export function f({a}) { return a; }",
            "export function f(x) { if (x) return x; return 0; }",
            "export function f(x) { return\n x; }",
            "export function f(x) { return x +\n 2; }",
            "export function f(x) { return x; }\n// return x;",
            "export function f(x) { return x; }\nexport const other = 2;",
            "module.exports = x => x;\nif (extra) exports.other = another;",
            "exports.x = x => x;\nexports.y = y => y;",
            "const f = x => x;\nexport { f } from './other.js';",
            "const f = x => x;\nexport { f, f as alias };",
            "const f = x => x;\nmodule.exports = other;",
            "export const f = x => x;\nconst broken = ;",
        ] {
            assert!(read(source).is_none(), "{source}");
        }
        assert!(
            locate(
                "a.js",
                "a.js:1: export function f(x) {\na.js:3: return x; }"
            )
            .is_none()
        );
        assert!(locate("a.js", "b.js:1: export default x => x;").is_none());
    }

    #[test]
    fn reject_non_changes_and_changes_outside_the_slot() {
        let f = read("export function f(x) {\n    return x + 1;\n}").unwrap();
        for proposed in [
            "x+1",
            "((x + 1))",
            "",
            "x +",
            "x * 2;",
            "x += 2",
            "(x++, x)",
            "x * 2\n",
            "x /* note */",
            "x;\nrun()",
            "x; } function g() { return 2",
        ] {
            assert!(f.replace(proposed).is_none(), "{proposed}");
        }
        assert!(f.replace(&"x".repeat(601)).is_none());
        assert_eq!(
            f.replace("{ result: x }").as_deref(),
            Some("return { result: x };")
        );
    }
}
