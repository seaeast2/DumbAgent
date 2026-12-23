//! Web results are evidence, not permission to change a project. Match only
//! user text (including explicit steering), never tool output or model prose.
use super::{TaskContract, ToolCall, any, modified, scope};

fn named(user: &str, target: &str) -> bool {
    if target.trim().is_empty() {
        return false;
    }
    user.match_indices(target).any(|(i, _)| {
        let left = &user[..i];
        let right = &user[i + target.len()..];
        let boundary = |c: char| {
            c.is_whitespace()
                || matches!(c, ',' | ';' | '"' | '\'' | '\x60' | '“' | '”' | '‘' | '’')
        };
        (left.is_empty() || left.ends_with(boundary) || left.ends_with(['(', '[', '<']))
            && (right.is_empty()
                || right.starts_with(boundary)
                || right.starts_with([')', ']', '>'])
                || right
                    .strip_prefix('.')
                    .is_some_and(|s| s.is_empty() || s.starts_with(char::is_whitespace))
                || ["만", "에", "에서", "로", "으로", "과", "와", "을", "를"]
                    .iter()
                    .any(|suffix| {
                        right
                            .strip_prefix(suffix)
                            .is_some_and(|s| s.is_empty() || s.starts_with(boundary))
                    }))
    })
}

// A mentioned input is not necessarily an output. "Read source.txt and
// save to report.txt" must not make source.txt writable.
fn destination(user: &str, path: &str) -> bool {
    if !named(user, path) {
        return false;
    }
    let quotes = ['"', '\'', '\x60', '“', '”', '‘', '’'];
    user.match_indices(path).any(|(i, _)| {
        let before = user[..i].trim_end_matches(quotes);
        let after = user[i + path.len()..]
            .trim_start_matches(quotes)
            .trim_start();
        if !before.is_empty() && !before.ends_with(char::is_whitespace) {
            return false;
        }
        if after.starts_with("에서") {
            return false;
        }
        after.starts_with(['에', '로'])
            || after.starts_with("으로")
            || before.split_whitespace().next_back().is_some_and(|s| {
                matches!(
                    s,
                    "to" | "into"
                        | "as"
                        | "in"
                        | "save"
                        | "write"
                        | "create"
                        | "edit"
                        | "modify"
                        | "update"
                        | "patch"
                        | "fix"
                )
            })
            || [
                "수정",
                "변경",
                "교체",
                "바꿔",
                "고쳐",
                "생성",
                "저장",
                "작성",
                "만들어",
            ]
            .iter()
            .any(|verb| {
                after
                    .trim_start_matches(['를', '을', '만'])
                    .trim_start()
                    .starts_with(verb)
            })
    })
}

impl TaskContract {
    pub(crate) fn requested_web_output(&self, user: &str, call: &ToolCall) -> bool {
        if !matches!(
            call.name.as_str(),
            "create_file" | "apply_patch" | "apply_changes"
        ) {
            return false;
        }
        let text = user.to_lowercase().replace('\\', "/");
        let flat = text.split_whitespace().collect::<String>();
        if any(
            &flat,
            &[
                "저장하지",
                "저장금지",
                "기록하지",
                "작성하지",
                "만들지마",
                "donotsave",
                "don'tsave",
                "donotwrite",
                "don'twrite",
                "withoutsaving",
            ],
        ) {
            return false;
        }
        let save = any(
            &text,
            &[
                "저장해",
                "저장하",
                "기록해",
                "작성해",
                "만들어",
                "써 줘",
                "save ",
                "write ",
                "create ",
            ],
        );
        if !self.edit && !save {
            return false;
        }
        let paths = modified(call);
        !paths.is_empty()
            && paths.iter().all(|path| {
                if let Some(only) = &self.only_path {
                    return scope::matches_path(only, path);
                }
                let path = path.to_lowercase().replace('\\', "/");
                let path = path.trim_start_matches("./");
                destination(&text, path)
                    || destination(&text, &format!("./{path}"))
                    || path
                        .strip_prefix("~/")
                        .is_some_and(|home_relative| destination(&text, home_relative))
            })
    }

    pub(crate) fn requests_separate_web_searches(user: &str) -> bool {
        let text = user.to_lowercase();
        let flat = text.split_whitespace().collect::<String>();
        any(
            &flat,
            &[
                "각각검색",
                "여러번검색",
                "두번검색",
                "여러검색어",
                "두검색어",
                "두가지검색어",
                "추가검색",
                "다시검색",
            ],
        ) || any(
            &text,
            &[
                "search separately",
                "search both",
                "search again",
                "multiple searches",
                "search twice",
            ],
        )
    }

    pub(crate) fn requested_web_lookup(user: &str, call: &ToolCall) -> bool {
        match call.name.as_str() {
            "fetch_url" => call.args["url"]
                .as_str()
                .is_some_and(|url| named(user, url)),
            "web_search" | "web_search_diagnose" => {
                let Some(query) = call.args["query"].as_str() else {
                    return false;
                };
                let text = user.to_lowercase();
                let flat = text.split_whitespace().collect::<String>();
                if any(
                    &flat,
                    &[
                        "검색하지",
                        "검색은금지",
                        "검색금지",
                        "한번만검색",
                        "donotsearch",
                        "don'tsearch",
                        "searchonlyonce",
                    ],
                ) {
                    return false;
                }
                if call.name == "web_search_diagnose" {
                    return named(user, query) && any(&text, &["진단", "diagnos"]);
                }
                if named(user, query) && any(&text, &["검색", "조사", "찾아", "search", "look up"])
                {
                    return true;
                }
                call.name == "web_search" && Self::requests_separate_web_searches(user)
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Mode;
    use serde_json::json;

    #[test]
    fn scope_keeps_inputs_distinct_from_user_requested_outputs() {
        for (task, target) in [
            (
                "원문과 input.txt를 비교해서 ‘문서 폴더/결과.txt’에 저장해",
                "문서 폴더/결과.txt",
            ),
            ("Compare input.txt and save to report.txt", "report.txt"),
            (
                "공개 문서와 input.txt를 대조하고 report.txt만 수정해",
                "report.txt",
            ),
        ] {
            let plan = TaskContract::new("web", task, Mode::Edit, None);
            let write = |path| ToolCall {
                name: "create_file".into(),
                args: json!({"path":path,"content":"sample"}),
            };
            assert!(plan.requested_web_output(task, &write(target)), "{task}");
            if !target.contains('/') {
                assert!(
                    plan.requested_web_output(task, &write(&format!("~/{target}"))),
                    "{task}"
                );
            }
            for forbidden in ["input.txt", "other.txt", "결과.txt", "report.txt.bak"] {
                assert!(!plan.requested_web_output(task, &write(forbidden)));
            }
            assert!(!plan.requested_web_output(
                task,
                &ToolCall {
                    name: "apply_changes".into(),
                    args: json!({"files":[{"path":target},{"path":"other.txt"}]})
                }
            ));
        }
    }

    #[test]
    fn additional_search_requires_user_intent_and_keeps_url_boundaries() {
        let query = ToolCall {
            name: "web_search".into(),
            args: json!({"query":"Rust docs"}),
        };
        for text in [
            "Rust docs",
            "추가 검색하지 마",
            "Do not search again for Rust docs",
            "검색어는 Rust docs2",
        ] {
            assert!(!TaskContract::requested_web_lookup(text, &query), "{text}");
        }
        for text in [
            "Search again for official references",
            "두 가지 검색어로 조사해",
            "Rust docs 검색해 줘",
        ] {
            assert!(TaskContract::requested_web_lookup(text, &query), "{text}");
        }
        let page = ToolCall {
            name: "fetch_url".into(),
            args: json!({"url":"https://docs.example.org/one"}),
        };
        assert!(!TaskContract::requested_web_lookup(
            "https://docs.example.org/one-more",
            &page
        ));
        assert!(TaskContract::requested_web_lookup(
            "https://docs.example.org/one 에서 찾아 줘",
            &page
        ));
    }
}
