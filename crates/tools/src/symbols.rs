//! Syntax evidence only. Identically spelled names need disambiguation by
//! their caller. Cached trees never replace an on-disk version check.
use crate::{
    LocalTools, MAX_OUTPUT, digest,
    workspace::{MAX_FILE, relative, text},
};
use agent_core::ToolResult;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    ops::ControlFlow,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio_util::sync::CancellationToken;
use tree_sitter::{Language, Node, ParseOptions, Parser, Tree};

const PARSER_VERSION: &str = "ts-rust-0.24.2-csharp-0.24.0-cpp-0.23.4-v1";
const MAX_SCAN: usize = 64 * MAX_FILE;
const MAX_HITS: usize = 256;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub struct Position {
    /// 1-based line and UTF-16 code unit column. End positions are exclusive.
    pub line: usize,
    pub column: usize,
    pub byte: usize,
}
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum SymbolKind {
    Definition,
    Declaration,
    Alias,
    Call,
    Reference,
    Text,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SymbolHit {
    pub language: String,
    pub kind: SymbolKind,
    pub path: String,
    pub start: Position,
    pub end: Position,
    pub sha256: String,
    pub method: String,
    pub evidence: String,
    pub excerpt: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SymbolDiagnostic {
    pub path: String,
    pub sha256: String,
    pub start: Position,
    pub end: Position,
    pub message: String,
}

struct Cached {
    sha256: String,
    parser: &'static str,
    tree: Tree,
    bytes: usize,
}
#[derive(Clone, Default)]
pub(crate) struct SymbolIndex(Arc<Mutex<HashMap<PathBuf, Cached>>>);
impl std::fmt::Debug for SymbolIndex {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SymbolIndex")
    }
}
impl SymbolIndex {
    fn tree(
        &self,
        source: &Source<'_>,
        path: PathBuf,
        lang: Language,
        cancel: &CancellationToken,
    ) -> Result<Tree> {
        if let Some(entry) = self
            .0
            .lock()
            .map_err(|_| anyhow::anyhow!("index busy"))?
            .get(&path)
            && entry.sha256 == source.hash
            && entry.parser == PARSER_VERSION
        {
            return Ok(entry.tree.clone());
        }
        let mut parser = Parser::new();
        parser.set_language(&lang)?;
        let start = Instant::now();
        let mut interrupt = |_: &tree_sitter::ParseState| {
            if cancel.is_cancelled() || start.elapsed() > Duration::from_secs(2) {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        };
        let bytes = source.data.as_bytes();
        let tree = parser
            .parse_with_options(
                &mut |offset, _| bytes.get(offset..).unwrap_or_default(),
                None,
                Some(ParseOptions::new().progress_callback(&mut interrupt)),
            )
            .context("syntax parser interrupted")?;
        let mut index = self.0.lock().map_err(|_| anyhow::anyhow!("index busy"))?;
        if index.len() >= 256
            || index.values().map(|c| c.bytes).sum::<usize>() + bytes.len() > 4 * MAX_FILE
        {
            index.clear();
        }
        index.insert(
            path,
            Cached {
                sha256: source.hash.to_owned(),
                parser: PARSER_VERSION,
                tree: tree.clone(),
                bytes: bytes.len(),
            },
        );
        Ok(tree)
    }
}

pub(crate) fn language(path: &str) -> Option<&'static str> {
    let file = Path::new(path).file_name()?.to_str()?.to_lowercase();
    if file.ends_with(".g.cs")
        || file.ends_with(".generated.cs")
        || file.ends_with(".designer.cs")
        || file.ends_with(".generated.rs")
        || file.ends_with(".generated.cpp")
        || file.ends_with(".min.js")
    {
        return None;
    }
    Some(match file.rsplit_once('.')?.1 {
        "rs" => "rust",
        "cs" => "csharp",
        "cpp" | "cc" | "hpp" | "h" | "cxx" | "hxx" => "cpp",
        "js" | "mjs" | "jsx" | "ts" | "tsx" | "py" | "go" | "java" | "c" | "kt" | "lua"
        | "swift" => "text",
        _ => return None,
    })
}

pub(crate) fn validate_query(name: &str, path: Option<&str>) -> Result<()> {
    ensure!(
        !name.is_empty()
            && name.len() <= 256
            && name.chars().all(|c| c == '_' || c.is_alphanumeric()),
        "one symbol name required"
    );
    if let Some(p) = path {
        relative(p)?;
        ensure!(language(p).is_some(), "unsupported source path");
    }
    Ok(())
}

struct Source<'a> {
    path: &'a str,
    lang: &'a str,
    hash: &'a str,
    data: &'a str,
    lines: Vec<usize>,
}
impl<'a> Source<'a> {
    fn new(path: &'a str, lang: &'a str, hash: &'a str, data: &'a str) -> Self {
        Self {
            path,
            lang,
            hash,
            data,
            lines: std::iter::once(0)
                .chain(data.match_indices('\n').map(|(i, _)| i + 1))
                .collect(),
        }
    }
    fn position(&self, byte: usize) -> Position {
        let line = self.lines.partition_point(|&p| p <= byte);
        Position {
            line,
            column: self.data[self.lines[line - 1]..byte].encode_utf16().count() + 1,
            byte,
        }
    }
    fn hit(
        &self,
        kind: SymbolKind,
        start: usize,
        end: usize,
        method: &str,
        evidence: String,
    ) -> SymbolHit {
        let start = self.position(start);
        let left = self.lines[start.line - 1]
            .max(self.data.ceil_char_boundary(start.byte.saturating_sub(80)));
        let right = self
            .lines
            .get(start.line)
            .copied()
            .unwrap_or(self.data.len())
            .min(self.data.floor_char_boundary(end + 80));
        SymbolHit {
            language: self.lang.into(),
            kind,
            path: self.path.into(),
            start,
            end: self.position(end),
            sha256: self.hash.into(),
            method: method.into(),
            evidence,
            excerpt: self.data[left..right].trim().into(),
        }
    }
    fn text_candidates(&self, name: &str, results: &mut Search) {
        let boundary = |c: char| c == '_' || c.is_alphanumeric();
        for (offset, _) in self.data.match_indices(name) {
            let end = offset + name.len();
            if self.data[..offset]
                .chars()
                .next_back()
                .is_some_and(boundary)
                || self.data[end..].chars().next().is_some_and(boundary)
            {
                continue;
            }
            if results.hits.len() >= MAX_HITS {
                results.truncated = true;
                break;
            }
            results.hits.push(self.hit(
                SymbolKind::Text,
                offset,
                end,
                "literal",
                "unresolved token; inspect source".into(),
            ));
        }
    }
    fn syntax(
        &self,
        tree: &Tree,
        name: &str,
        results: &mut Search,
        cancel: &CancellationToken,
    ) -> Result<()> {
        let mut aliases = HashSet::new();
        if self.lang == "rust" {
            walk(tree, cancel, |node| {
                if node.kind() == "use_as_clause"
                    && let Some(path) = node.child_by_field_name("path")
                    && let Some(alias) = node.child_by_field_name("alias")
                    && self.data[path.byte_range()].rsplit("::").next() == Some(name)
                {
                    aliases.insert(&self.data[alias.byte_range()]);
                }
            })?;
        }
        walk(tree, cancel, |node| {
            if (node.is_error() || node.is_missing()) && results.diagnostics.len() < 10 {
                results.diagnostics.push(SymbolDiagnostic {
                    path: self.path.into(),
                    sha256: self.hash.into(),
                    start: self.position(node.start_byte()),
                    end: self.position(node.end_byte()),
                    message: if node.is_missing() {
                        format!("missing {}", node.kind())
                    } else {
                        "syntax error".into()
                    },
                });
            }
            if !matches!(
                node.kind(),
                "identifier"
                    | "type_identifier"
                    | "field_identifier"
                    | "namespace_identifier"
                    | "shorthand_field_identifier"
            ) {
                return;
            }
            let token = self.data[node.byte_range()]
                .trim_start_matches("r#")
                .trim_start_matches('@');
            let alias = token != name && aliases.contains(token);
            if token != name && !alias {
                return;
            }
            let Some(parent) = node.parent() else {
                return;
            };
            let kind = classify(node, parent);
            if results.hits.len() >= MAX_HITS {
                results.truncated = true;
                if kind != SymbolKind::Definition {
                    return;
                }
                let Some(idx) = results
                    .hits
                    .iter()
                    .rposition(|h| h.kind != SymbolKind::Definition)
                else {
                    return;
                };
                results.hits.swap_remove(idx);
            }
            let evidence = if alias {
                format!("{}; local alias candidate for {name}", parent.kind())
            } else {
                parent.kind().to_owned()
            };
            results.hits.push(self.hit(
                kind,
                node.start_byte(),
                node.end_byte(),
                "tree_sitter",
                evidence,
            ));
        })
    }
}

fn walk(tree: &Tree, cancel: &CancellationToken, mut visit: impl FnMut(Node<'_>)) -> Result<()> {
    let mut cursor = tree.walk();
    loop {
        ensure!(!cancel.is_cancelled(), "cancelled");
        let node = cursor.node();
        visit(node);
        if cursor.goto_first_child() {
            continue;
        }
        while !cursor.goto_next_sibling() {
            if !cursor.goto_parent() {
                return Ok(());
            }
        }
    }
}

fn classify(node: Node<'_>, parent: Node<'_>) -> SymbolKind {
    use SymbolKind::*;
    let named = parent.child_by_field_name("name") == Some(node);
    match parent.kind() {
        "function_item"
        | "struct_item"
        | "enum_item"
        | "union_item"
        | "type_item"
        | "const_item"
        | "static_item"
        | "trait_item"
        | "mod_item"
        | "macro_definition"
        | "enum_variant"
        | "field_declaration"
        | "class_declaration"
        | "struct_declaration"
        | "enum_declaration"
        | "interface_declaration"
        | "record_declaration"
        | "method_declaration"
        | "property_declaration"
        | "constructor_declaration"
        | "namespace_declaration"
        | "class_specifier"
        | "struct_specifier"
        | "enum_specifier"
        | "namespace_definition"
            if named =>
        {
            Definition
        }
        "function_signature_item" if named => Declaration,
        "use_as_clause" if parent.child_by_field_name("alias") == Some(node) => Alias,
        "variable_declarator" if named => Definition,
        "let_declaration" if parent.child_by_field_name("pattern") == Some(node) => Definition,
        _ => {
            let mut current = node;
            for _ in 0..6 {
                let Some(p) = current.parent() else {
                    break;
                };
                match p.kind() {
                    "scoped_identifier"
                    | "qualified_identifier"
                    | "member_access_expression"
                    | "field_expression"
                    | "generic_function"
                        if p.child_by_field_name("name") == Some(current)
                            || p.child_by_field_name("field") == Some(current) =>
                    {
                        current = p
                    }
                    "call_expression" | "invocation_expression"
                        if p.child_by_field_name("function") == Some(current) =>
                    {
                        return Call;
                    }
                    "function_declarator"
                        if p.child_by_field_name("declarator") == Some(current) =>
                    {
                        return if p
                            .parent()
                            .is_some_and(|n| n.kind() == "function_definition")
                        {
                            Definition
                        } else {
                            Declaration
                        };
                    }
                    _ => break,
                }
            }
            Reference
        }
    }
}

#[derive(Default, Serialize)]
struct Search {
    hits: Vec<SymbolHit>,
    diagnostics: Vec<SymbolDiagnostic>,
    ambiguous: bool,
    truncated: bool,
    skipped: usize,
}
impl Search {
    fn finish(mut self) -> Result<ToolResult> {
        self.hits.sort_by_key(|h| h.kind);
        self.ambiguous = self
            .hits
            .iter()
            .filter(|h| h.kind == SymbolKind::Definition)
            .count()
            != 1;
        loop {
            let output = serde_json::to_string(&self)?;
            if output.len() <= MAX_OUTPUT {
                return Ok(ToolResult {
                    truncated: self.truncated,
                    ..ToolResult::ok(output)
                });
            }
            self.truncated = true;
            if self.hits.len() > 1 {
                self.hits
                    .truncate((self.hits.len() * MAX_OUTPUT / output.len()).max(1));
            } else if self.diagnostics.pop().is_none() {
                self.hits.clear();
            }
        }
    }
}

impl LocalTools {
    pub(crate) fn find_symbol(
        &self,
        name: &str,
        path: Option<&str>,
        cancel: &CancellationToken,
    ) -> Result<ToolResult> {
        validate_query(name, path)?;
        let (paths, truncated, skipped) = if let Some(p) = path {
            (vec![p.replace('\\', "/")], false, 0)
        } else {
            let (paths, truncated, skipped) = self.symbol_paths(cancel.clone())?;
            let visible: HashSet<_> = paths.iter().map(|p| self.root.join(p)).collect();
            if let Ok(mut cache) = self.symbols.0.lock() {
                cache.retain(|key, _| visible.contains(key));
            }
            (paths, truncated, skipped)
        };
        let mut results = Search {
            truncated,
            skipped,
            ..Search::default()
        };
        let mut bytes = 0;
        for rel in paths {
            ensure!(!cancel.is_cancelled(), "cancelled");
            let lang = language(&rel).context("unsupported source path")?;
            let content = self.resolve(&rel).and_then(|p| text(&p));
            let data = match content {
                Ok(v) => v,
                Err(e) if path.is_some() => return Err(e),
                Err(_) => {
                    results.skipped += 1;
                    continue;
                }
            };
            bytes += data.len();
            if bytes > MAX_SCAN {
                results.truncated = true;
                break;
            }
            if !data.contains(name) && path.is_none() {
                continue;
            }
            let hash = digest(data.as_bytes());
            let source = Source::new(&rel, lang, &hash, &data);
            let grammar = match lang {
                "rust" => Some(tree_sitter_rust::LANGUAGE.into()),
                "csharp" => Some(tree_sitter_c_sharp::LANGUAGE.into()),
                "cpp" => Some(tree_sitter_cpp::LANGUAGE.into()),
                _ => None,
            };
            if let Some(grammar) = grammar
                && let Ok(tree) = self
                    .symbols
                    .tree(&source, self.root.join(&rel), grammar, cancel)
            {
                source.syntax(&tree, name, &mut results, cancel)?;
            } else {
                ensure!(!cancel.is_cancelled(), "cancelled");
                source.text_candidates(name, &mut results);
            }
        }
        results.finish()
    }
}
