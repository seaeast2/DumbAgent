//! Ground explicit code references before asking a small model to act.
//! Paths and old text always come from the user's request and a recorded read.
use crate::{
    Mode, ModelReply, ModelRequest, ToolCall,
    prompt::{Action, Context},
};
use anyhow::{Result, ensure};
use serde::Deserialize;
use serde_json::json;

fn contains_any(text: &str, words: &[&str]) -> bool {
    words.iter().any(|w| text.contains(w))
}
fn identifier(task: &str) -> Option<&str> {
    let mut names = task
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .filter(|s| {
            s.len() >= 3
                && s.len() <= 96
                && !s.starts_with('_')
                && s.as_bytes()[0].is_ascii_alphabetic()
        })
        .filter(|s| s.contains('_') || s.chars().any(char::is_uppercase))
        .filter(|s| {
            !matches!(
                *s,
                "apply_patch"
                    | "read_file"
                    | "search_text"
                    | "run_process"
                    | "JSON"
                    | "UTF"
                    | "API"
                    | "ASCII"
                    | "URL"
            )
        });
    // A name followed by a comparison marker is usually the reference, not the target.
    let first = names.next()?;
    if task.split_once(first).is_some_and(|(_, tail)| {
        ["과 ", "와 ", "처럼 ", "보다 "]
            .iter()
            .any(|p| tail.starts_with(p))
    }) {
        names.next().or(Some(first))
    } else {
        Some(first)
    }
}
fn path(task: &str) -> Option<&str> {
    task.split(|c: char| !c.is_ascii_alphanumeric() && !"_./-".contains(c))
        .filter(|p| {
            !p.starts_with('/')
                && !p.contains("..")
                && [
                    ".rs", ".js", ".ts", ".cs", ".cpp", ".c", ".h", ".go", ".py", ".java", ".toml",
                    ".md",
                ]
                .iter()
                .any(|ext| p.ends_with(ext))
        })
        .max_by_key(|p| {
            (
                task.contains(&format!("{p}에 apply_patch")),
                p.contains('/'),
            )
        })
}
fn lookup(task: &str) -> bool {
    contains_any(
        task,
        &[
            "위치",
            "정의",
            "어디",
            "선언",
            "찾아",
            "검색",
            "locate",
            "where",
            "definition",
        ],
    ) && !contains_any(
        task,
        &[
            "수정",
            "고쳐",
            "바꿔",
            "변경해",
            "실행해",
            "테스트해",
            "replace",
            "rewrite",
        ],
    )
}
fn edit(task: &str) -> bool {
    contains_any(
        task,
        &[
            "수정",
            "바꿔",
            "고쳐",
            "변경해",
            "고치",
            "replace",
            "rewrite",
            "fix ",
            "apply_patch",
        ],
    )
}

pub(crate) fn first(ctx: &Context) -> Option<ToolCall> {
    if ctx.mode == Mode::Chat || !ctx.observations.is_empty() || !ctx.correction.is_empty() {
        return None;
    }
    let task = &ctx.task;
    if ctx.mode == Mode::Edit
        && edit(task)
        && let Some(file) = path(task)
    {
        return Some(ToolCall {
            name: "read_file".into(),
            args: json!({"path":file}),
        });
    }
    if lookup(task)
        && let Some(symbol) = identifier(task)
    {
        return Some(ToolCall {
            name: "search_text".into(),
            args: json!({"query":symbol}),
        });
    }
    None
}

fn defines(line: &str, symbol: &str) -> bool {
    let declaration = line.trim_start();
    if declaration.starts_with("//") || declaration.starts_with('#') {
        return false;
    }
    [
        "fn",
        "def",
        "class",
        "enum",
        "struct",
        "trait",
        "function",
        "func",
        "interface",
        "type",
        "const",
    ]
    .iter()
    .any(|kw| {
        declaration
            .split_once(&format!("{kw} {symbol}"))
            .is_some_and(|(left, tail)| {
                (left.is_empty() || left.ends_with(char::is_whitespace))
                    && !tail.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
            })
    })
}

fn location(line: &str) -> Option<(&str, &str)> {
    let (address, code) = line.split_once(": ")?;
    let (_, number) = address.rsplit_once(':')?;
    number.parse::<usize>().ok()?;
    Some((address, code))
}

pub(crate) enum Focus {
    Definitions(Vec<String>),
    Expression {
        path: String,
        signature: String,
        old: String,
    },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Replacement {
    new: serde_json::Value,
}

/// For a single literal, the model only supplies its value. Keep the syntax,
/// argument list and destination in the host, including quotation marks.
enum Slot<'a> {
    Integer,
    Quoted {
        before: &'a str,
        quote: char,
        after: &'a str,
    },
    Expression,
}
impl<'a> Slot<'a> {
    fn of(old: &'a str) -> Self {
        if !old.is_empty() && old.bytes().all(|b| b.is_ascii_digit()) {
            return Self::Integer;
        }
        for quote in ['"', '\''] {
            if let Some((before, rest)) = old.split_once(quote)
                && let Some((content, after)) = rest.split_once(quote)
                && !content.contains('\\')
                && !after.contains(quote)
                && (quote == '"' || content.chars().count() == 1)
                && (before.is_empty() || before.ends_with(['(', ' ', '=']))
                && (after.is_empty() || after.starts_with(')'))
            {
                return Self::Quoted {
                    before,
                    quote,
                    after,
                };
            }
        }
        Self::Expression
    }
    fn render(&self, value: serde_json::Value) -> Result<String> {
        if matches!(self, Self::Integer) {
            let number = if let Some(num) = value.as_u64() {
                num.to_string()
            } else {
                let num = value.as_str().unwrap_or_default();
                ensure!(
                    num.parse::<u64>().is_ok() && num.bytes().all(|b| b.is_ascii_digit()),
                    "정수 하나만 필요합니다"
                );
                num.to_string()
            };
            return Ok(number);
        }
        let value = value
            .as_str()
            .ok_or_else(|| anyhow::anyhow!("문자열이 필요합니다"))?;
        match self {
            Self::Quoted {
                before,
                quote,
                after,
            } => {
                ensure!(
                    !value.chars().any(char::is_control)
                        && value.len() <= 256
                        && !value.contains([*quote, '\\'])
                        && (*quote != '\'' || value.chars().count() == 1),
                    "새 리터럴의 값만 필요합니다"
                );
                Ok(format!("{before}{quote}{value}{quote}{after}"))
            }
            _ => Ok(value.trim().to_owned()),
        }
    }
}
fn edit_instruction(task: &str) -> &str {
    // Exclude a trailing tool directive, without dropping changes in later sentences.
    if let Some((goal, rest)) = task.split_once(". ")
        && rest.contains("apply_patch")
        && edit(goal)
        && !edit(&rest.replace("apply_patch", ""))
    {
        &task[..goal.len() + 1]
    } else {
        task
    }
}

impl Focus {
    pub fn from(ctx: &Context) -> Option<Self> {
        if ctx.mode == Mode::Chat
            || !(1..=2).contains(&ctx.observations.len())
            || ctx.task.contains("사용자 추가 입력")
        {
            return None;
        }
        let obs = ctx.observations.last()?;
        if obs["ok"] != true {
            return None;
        }
        let output = obs["result"].as_str()?;
        let symbol = identifier(&ctx.task)?;
        if lookup(&ctx.task)
            && ctx.observations[0]["name"] == "search_text"
            && ctx.observations[0]["args"]["query"] == symbol
            && (ctx.observations.len() == 1 || obs["name"] == "read_file")
            && !contains_any(
                &ctx.task,
                &[
                    "설명",
                    "분석",
                    "구현해",
                    "리뷰",
                    "비교",
                    "호출",
                    "동작",
                    "explain",
                    "review",
                ],
            )
        {
            let matches: Vec<_> = output
                .lines()
                .filter_map(location)
                .filter(|(_, line)| defines(line, symbol))
                .map(|(addr, line)| format!("{addr}: {}", line.trim()))
                .take(10)
                .collect();
            if !matches.is_empty() {
                return Some(Self::Definitions(matches));
            }
        }
        if ctx.observations.len() != 1
            || ctx.mode != Mode::Edit
            || !edit(&ctx.task)
            || obs["name"] != "read_file"
        {
            return None;
        }
        let file = path(&ctx.task)?;
        if obs["args"]["path"] != file {
            return None;
        }
        let lines: Vec<_> = output
            .lines()
            .filter_map(location)
            .map(|(_, s)| s)
            .collect();
        let mut snippets = lines.windows(3).filter(|s| {
            defines(s[0], symbol) && s[0].trim_end().ends_with('{') && s[2].trim() == "}"
        });
        let snippet = snippets.next()?;
        let old = snippet[1];
        if snippets.next().is_some()
            || old.trim().is_empty()
            || old.contains(['{', '}'])
            || old.len() > 320
            || snippet[0].len() > 320
        {
            return None;
        }
        if lines.iter().filter(|line| **line == old).count() != 1 {
            return None;
        }
        Some(Self::Expression {
            path: file.into(),
            signature: snippet[0].into(),
            old: old.into(),
        })
    }
    /// Reopen a unique declaration through the normal file policy. This also
    /// catches a moved definition between the search and the final answer.
    pub fn source_line(&self) -> Option<ToolCall> {
        let Self::Definitions(matches) = self else {
            return None;
        };
        let [hit] = matches.as_slice() else {
            return None;
        };
        let (address, _) = location(hit)?;
        let (path, line) = address.rsplit_once(':')?;
        let line = line.parse::<usize>().ok()?;
        Some(ToolCall {
            name: "read_file".into(),
            args: json!({"path":path,"start":line,"end":line}),
        })
    }

    pub fn request(&self, ctx: &Context) -> ModelRequest {
        let (system, user) = match self {
            Self::Definitions(lines) => (
                r#"검색이 완료되었다. 정의 위치를 원문의 파일명:줄번호 그대로 답해라. 출력 형식 {"kind":"final","text":"파일:줄번호"}"#,
                format!("{}\n확인한 정의\n{}", ctx.task, lines.join("\n")),
            ),
            Self::Expression { old, .. } => {
                let instruction = edit_instruction(&ctx.task);
                let code = old.trim();
                match Slot::of(code) {
                    Slot::Integer => (
                        "You are a Rust code editor. Return only a JSON object with a single key new. Its value is one number.",
                        format!("{instruction}\nOld number = {code}\nNew number ="),
                    ),
                    Slot::Quoted { quote: '"', .. } if !code.starts_with('"') => (
                        r#"JSON으로 바꿀 값만 답한다. 숫자와 문자도 모두 문자열로 답한다. 예시 {"new":"abc"}"#,
                        format!("{instruction}\n새 string 값은?"),
                    ),
                    Slot::Quoted { quote: '\'', .. } => (
                        r##"한 문자만 고른다. 새 문자 하나를 JSON으로 답한다. 예시 {"new":"!"}. 코드나 설명은 쓰지 않는다."##,
                        format!("{instruction}\n기존 코드 = {code}\n새 문자 ="),
                    ),
                    _ => (
                        r#"You are a Rust code editor. Return exactly {"new":"..."} with the edited line only. Keep everything else the same."#,
                        format!("{instruction}\nOld: {code}\nNew:"),
                    ),
                }
            }
        };
        let user = if ctx.instructions.is_empty() {
            user
        } else {
            json!({"task_and_source":user,"project_guidance":crate::prompt::clipped(&ctx.instructions, 1800)}).to_string()
        };
        ModelRequest {
            system: format!("{system}{}", ctx.correction),
            user,
            max_tokens: 192,
            json: true,
        }
    }
    pub fn parse(&self, reply: &ModelReply) -> Result<Action> {
        ensure!(reply.finish_reason == "stop", "잘린 코드 응답");
        match self {
            Self::Definitions(lines) => {
                let Action::Final { text } = crate::prompt::parse(reply, Mode::ReadOnly)? else {
                    anyhow::bail!("검색 결과 요약이 필요합니다")
                };
                // A model may choose among matches, but may not introduce a path or number.
                let mut evidence: Vec<_> = lines
                    .iter()
                    .filter(|line| {
                        line.split_once(": ")
                            .is_some_and(|(addr, _)| text.contains(addr))
                    })
                    .cloned()
                    .collect();
                if evidence.is_empty() {
                    evidence.clone_from(lines)
                }
                Ok(Action::Final {
                    text: format!("확인한 정의\n{}", evidence.join("\n")),
                })
            }
            Self::Expression {
                path,
                old,
                signature,
            } => {
                let Replacement { new } = serde_json::from_str(&reply.text)?;
                let edited = Slot::of(old.trim()).render(new)?;
                let line = edited.trim();
                ensure!(
                    !line.is_empty()
                        && line.len() <= 1024
                        && !line.contains(['\r', '\n', '\0'])
                        && !line.starts_with("\x60\x60\x60")
                        && !line.contains(signature.trim())
                        && !line.contains("apply_patch")
                        && !line.contains(['{', '}'])
                        && !line.contains("Old:")
                        && !line.contains("New:")
                        && !line.starts_with("//")
                        && line != old.trim(),
                    "변경된 코드 한 줄만 필요합니다"
                );
                let indent = &old[..old.len() - old.trim_start().len()];
                Ok(Action::Tool {
                    name: "apply_patch".into(),
                    args: json!({"path":path,"old":old,"new":format!("{indent}{line}")}),
                })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn symbol_boundaries_and_paths() {
        assert!(defines("pub fn load_rules() {", "load_rules"));
        assert!(!defines("pub fn load_rules_v2() {", "load_rules"));
        assert!(!defines("// fn load_rules()", "load_rules"));
        assert_eq!(
            identifier("설정을 읽는 load_rules가 어디야?"),
            Some("load_rules")
        );
        assert_eq!(path("modules/io.rs를 읽어"), Some("modules/io.rs"));
        assert!(path("../secrets.rs").is_none());
        assert_eq!(
            path("default_file 이름을 docs.md로 수정. core/files.rs에 적용"),
            Some("core/files.rs")
        );
    }
    #[test]
    fn fixes_only_the_existing_literal() -> Result<()> {
        let slot = Slot::of("value.ends_with('!')");
        assert_eq!(slot.render(json!("?"))?, "value.ends_with('?')");
        assert!(slot.render(json!("'); other()")).is_err());
        assert_eq!(
            Slot::of("name == \"test\"").render(json!("alpha"))?,
            "name == \"alpha\""
        );
        assert_eq!(Slot::of("200").render(json!(50))?, "50");
        assert!(Slot::of("200").render(json!({"value":"100"})).is_err());
        Ok(())
    }
    #[test]
    fn expression_fix_cannot_redirect_patch() {
        let focus = Focus::Expression {
            path: "source.rs".into(),
            signature: "fn number(){".into(),
            old: "    1".into(),
        };
        let mut reply = ModelReply {
            text: r#"{"new":"2","path":"other.rs"}"#.into(),
            finish_reason: "stop".into(),
            ..Default::default()
        };
        assert!(focus.parse(&reply).is_err());
        reply.text = r#"{"new":"2"}"#.into();
        let Action::Tool { args, .. } = focus.parse(&reply).unwrap() else {
            panic!()
        };
        assert_eq!(
            args,
            json!({"path":"source.rs","old":"    1","new":"    2"})
        );
        reply.finish_reason = "length".into();
        assert!(focus.parse(&reply).is_err());
    }
}
