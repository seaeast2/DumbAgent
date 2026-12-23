//! Only user input may narrow a task. Model output never grants capabilities.
use crate::{Mode, Risk, ToolCall};
use serde::{Deserialize, Serialize};

mod scope;
mod web;

#[derive(Clone, Default, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct TaskContract {
    pub goal_id: String,
    pub version: u32,
    pub steps: Vec<String>,
    pub forbidden: Vec<String>,
    pub only_path: Option<String>,
    pub inspect: bool,
    pub show_photos: bool,
    pub edit: bool,
    pub reproduce: bool,
    pub verify: bool,
    pub regression: bool,
    pub no_process: bool,
    pub no_tests_edit: bool,
    pub no_write: bool,
    pub preserve_values: bool,
    pub ambiguous: bool,
}

#[derive(Clone, Default, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct CheckRun {
    pub id: String,
    pub command: String,
    pub input_version: u32,
    pub exit_code: Option<i32>,
    pub passed: Option<usize>,
    pub truncated: bool,
    pub reproduced: bool,
    pub current: bool,
    pub sequence: u32,
    pub focused: bool,
    pub independent: bool,
}

impl CheckRun {
    /// Conventional test names plus explicit test targets observed by the
    /// executor. Mere command labels supplied by a model never qualify.
    pub fn test_path(path: &str) -> bool {
        path.split(['/', '\\']).any(|name| {
            let lower = name.to_lowercase();
            lower
                .split(['.', '_', '-'])
                .any(|part| matches!(part, "test" | "tests" | "spec" | "specs"))
                || name.split('.').any(|part| {
                    ["Test", "Tests", "Spec", "Specs"]
                        .iter()
                        .any(|suffix| part.ends_with(suffix))
                })
        })
    }

    /// Only direct file selectors with unambiguous argument parsing. A
    /// dynamically discovered suite may pass but is not independent evidence.
    pub fn explicit_test_files(program: &str, args: &[String]) -> Vec<String> {
        let program = program
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        let program = program.trim_end_matches(".exe");
        let (selectors, extensions): (&[String], &[&str]) = match (program, args) {
            ("node", [test, rest @ ..]) if test == "--test" => {
                (rest, &["js", "mjs", "cjs", "ts", "cts", "mts"])
            }
            ("pytest", args) => (args, &["py"]),
            ("python" | "python3" | "py", [m, test, rest @ ..])
                if m == "-m" && matches!(test.as_str(), "pytest" | "unittest") =>
            {
                (rest, &["py"])
            }
            ("cargo", [command, rest @ ..]) if command == "test" => {
                let cleaned = rest
                    .iter()
                    .filter(|s| {
                        !matches!(
                            s.as_str(),
                            "--offline" | "--locked" | "--quiet" | "-q" | "--release"
                        )
                    })
                    .map(String::as_str)
                    .collect::<Vec<_>>();
                if let ["--test", target] = cleaned.as_slice()
                    && !target.is_empty()
                    && target
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
                {
                    return vec![format!("tests/{target}.rs")];
                }
                return vec![];
            }
            _ => return vec![],
        };
        let mut files = vec![];
        for selector in selectors {
            if matches!(
                selector.as_str(),
                "--test-reporter=tap"
                    | "--test-reporter=spec"
                    | "-q"
                    | "-v"
                    | "--quiet"
                    | "--verbose"
            ) {
                continue;
            }
            let relative = selector.replace('\\', "/");
            let relative = relative.strip_prefix("./").unwrap_or(&relative);
            if relative.starts_with('-')
                || relative.contains(['*', '?', '[', ']', ':'])
                || relative
                    .split('/')
                    .any(|part| matches!(part, "" | "." | ".."))
                || !relative
                    .rsplit_once('.')
                    .is_some_and(|(_, ext)| extensions.contains(&ext))
                || files.len() == 16
            {
                return vec![];
            }
            files.push(relative.to_owned());
        }
        files
    }
}

#[derive(Clone, Default, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct TaskOutcome {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub contract: Option<TaskContract>,
    pub state: String,
    pub satisfied: Vec<String>,
    pub outstanding: Vec<String>,
    pub checkpoints: Vec<String>,
    pub checks: Vec<CheckRun>,
    pub changed: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub changed_tests: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub omitted_files: Vec<String>,
    pub batch_changed: bool,
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub changed_sha256: std::collections::BTreeMap<String, String>,
    pub input_version: u32,
    pub format_retries: u8,
    pub edit_retries: u8,
    pub approval_ms: u64,
    pub previous_turn: Option<String>,
}

pub(crate) fn modified(call: &ToolCall) -> Vec<String> {
    if call.name == "worktree_apply"
        && let Some(paths) = call.args["paths"].as_array()
    {
        return paths
            .iter()
            .filter_map(|p| p.as_str().map(String::from))
            .collect();
    }
    if call.name == "apply_changes" {
        return call
            .args
            .get("selected")
            .and_then(|v| v.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_else(|| {
                call.args["files"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|v| v["path"].as_str().map(String::from))
                    .collect()
            });
    }
    if matches!(
        call.name.as_str(),
        "apply_patch" | "create_file" | "worktree_apply" | "export_draft"
    ) {
        return call.args["path"]
            .as_str()
            .map(|s| vec![s.to_string()])
            .unwrap_or_default();
    }
    vec![]
}

fn any(text: &str, words: &[&str]) -> bool {
    words.iter().any(|w| text.contains(w))
}

// A standalone instruction to preserve a runtime value may accompany an
// explicit code fix. Do not exempt file names or mixed prohibitions.
fn value_constraint(clause: &str) -> bool {
    let clause = clause.trim_end_matches(['.', '。']);
    let Some(subject) = clause
        .strip_suffix("수정하지마")
        .or_else(|| clause.strip_suffix("변경하지마"))
    else {
        return false;
    };
    ["저장값", "저장된값", "입력값", "원본값"]
        .iter()
        .any(|name| {
            subject
                .strip_prefix(name)
                .is_some_and(|tail| matches!(tail, "은" | "을" | "자체는" | "자체를"))
        })
}

fn source_or_check(call: &ToolCall, risk: Risk) -> bool {
    match (risk, call.name.as_str()) {
        (Risk::Read, _) => true,
        (Risk::Write, "apply_patch") => {
            let Some(path) = call.args["path"].as_str() else {
                return false;
            };
            let path = path.replace('\\', "/").to_lowercase();
            !path.contains(':')
                && !path
                    .split('/')
                    .any(|part| matches!(part, "" | ".." | ".git"))
                && !CheckRun::test_path(&path)
                && path.rsplit_once('.').is_some_and(|(_, ext)| {
                    matches!(
                        ext,
                        "rs" | "js"
                            | "mjs"
                            | "cjs"
                            | "jsx"
                            | "ts"
                            | "cts"
                            | "mts"
                            | "tsx"
                            | "py"
                            | "go"
                            | "java"
                            | "cs"
                            | "c"
                            | "cpp"
                            | "h"
                            | "hpp"
                    )
                })
        }
        (Risk::Process, "run_process") => {
            let Some(program) = call.args["program"].as_str() else {
                return false;
            };
            let Some(args) = call.args["args"].as_array().and_then(|items| {
                items
                    .iter()
                    .map(|v| v.as_str().map(String::from))
                    .collect::<Option<Vec<_>>>()
            }) else {
                return false;
            };
            !CheckRun::explicit_test_files(program, &args).is_empty()
        }
        _ => false,
    }
}

impl TaskContract {
    pub(crate) fn new(id: &str, text: &str, mode: Mode, prior: Option<&Self>) -> Self {
        let mut plan = Self {
            goal_id: id.into(),
            version: 1,
            no_tests_edit: prior.is_some_and(|p| p.no_tests_edit),
            ..Default::default()
        };
        plan.update(text, mode);
        plan
    }
    pub(crate) fn update(&mut self, text: &str, mode: Mode) {
        let direct = text.starts_with("/tool ");
        let t = if direct {
            String::new()
        } else {
            text.to_lowercase()
        };
        let flat = t.split_whitespace().collect::<String>();
        let coding = mode == Mode::Edit && !direct;
        if any(
            &flat,
            &["테스트파일변경허용", "테스트파일도수정해", "allowtestedits"],
        ) {
            self.no_tests_edit = false;
        }
        let test_words = &[
            "테스트파일",
            "테스트는",
            "tests/",
            "testfiles",
            "edittests",
            "changetests",
            "modifytests",
        ];
        let test_guard = any(&flat, test_words)
            && any(
                &flat,
                &[
                    "하지마",
                    "바꾸지마",
                    "건드리지",
                    "금지",
                    "donot",
                    "don't",
                    "never",
                ],
            );
        self.no_tests_edit |= test_guard;
        let explicit_fix = coding
            && (any(
                &flat,
                &[
                    "코드를고쳐",
                    "코드를수정해",
                    "소스를고쳐",
                    "소스를수정해",
                    "함수를고쳐",
                    "함수를수정해",
                ],
            ) || (flat.contains("재현")
                && flat.contains("수정후")
                && any(&flat, &["검사", "테스트"])));
        let mut prohibits_write = false;
        // A prohibition scoped to tests must not cancel a separate read-only instruction.
        for clause in t
            .split(['\n', ',', '!', ';', '。'])
            .flat_map(|part| part.split(". "))
        {
            let clause = clause.split_whitespace().collect::<String>();
            if explicit_fix && value_constraint(&clause) {
                self.preserve_values = true;
                continue;
            }
            prohibits_write |= any(
                &clause,
                &[
                    "수정하지마",
                    "변경하지마",
                    "don'tedit",
                    "donotedit",
                    "donotmodify",
                    "don'tmodify",
                ],
            ) && !(test_guard && any(&clause, test_words));
        }
        self.no_write |= prohibits_write || any(&flat, &["읽기전용", "조회만", "readonly"]);
        self.no_process |= any(
            &flat,
            &[
                "수정만",
                "실행하지마",
                "실행금지",
                "실행은내가",
                "검사하지마",
                "테스트하지마",
                "테스트는하지마",
                "실행은하지마",
                "내가할게",
                "내가실행",
                "직접테스트할",
                "donotrun",
                "don'trun",
                "i'llrun",
                "withouttesting",
                "editonly",
            ],
        );
        let edit = coding
            && any(
                &t,
                &[
                    "수정",
                    "바꿔",
                    "고쳐",
                    "고치",
                    "변경해",
                    "교체해",
                    "replace",
                    "rewrite",
                    "생성해",
                    "만들어",
                    "작성해",
                    "fix ",
                    "change ",
                    "apply_patch",
                    "create ",
                    "edit ",
                    "modify ",
                    "update only ",
                    "only update ",
                    "patch only ",
                    "only patch ",
                ],
            );
        self.edit = (self.edit
            || edit
                && (!test_guard
                    || any(
                        &flat,
                        &[
                            "고쳐",
                            "고치",
                            "바꿔",
                            "수정해",
                            "변경해",
                            "fix",
                            "replace",
                            "apply_patch",
                        ],
                    )))
            && !self.no_write;
        // A display requirement checks the delivered result; it never selects or authorizes a tool.
        self.show_photos |= mode == Mode::ReadOnly
            && !direct
            && any(
                &flat,
                &["사진", "이미지", "앨범커버", "photo", "image", "albumcover"],
            )
            && any(&flat, &["보여", "표시해", "띄워", "show", "display"])
            && !any(
                &flat,
                &[
                    "보여주지",
                    "표시하지",
                    "보여주는코드",
                    "보여주는프로그램",
                    "사진없이",
                    "이미지없이",
                    "donotshow",
                    "don'tshow",
                ],
            );
        self.inspect |= mode != Mode::Chat
            && !direct
            && (self.edit
                || any(
                    &t,
                    &[
                        "찾아",
                        "조사",
                        "위치",
                        "정의",
                        "검색해",
                        "검색을 해",
                        "웹 검색",
                        "웹검색",
                        "다시 검색",
                        "재검색",
                        "원문",
                        "분석",
                        "locate",
                        "find ",
                        "read file",
                        "inspect ",
                        "where ",
                    ],
                ));
        self.reproduce =
            (self.reproduce || coding && any(&t, &["재현", "reproduce"])) && !self.no_process;
        self.regression = (self.regression
            || coding
                && any(
                    &flat,
                    &[
                        "회귀",
                        "전체테스트",
                        "전체검사",
                        "regression",
                        "fullsuite",
                        "alltests",
                    ],
                ))
            && !self.no_process;
        self.verify = (self.verify
            || self.reproduce
            || self.regression
            || coding
                && (any(
                    &flat,
                    &[
                        "테스트까지",
                        "테스트해",
                        "테스트실행",
                        "검사해",
                        "검사를실행",
                        "runtest",
                        "runthetest",
                        "verify",
                        "retest",
                    ],
                ) || self.edit
                    && any(&flat, &["검사", "테스트", "확인", "검증", "test", "check"])))
            && !self.no_process;
        if coding && self.edit {
            match scope::extract(&t, self.ambiguous) {
                scope::Target::Specified(path) => {
                    self.only_path = Some(path);
                    self.ambiguous = false;
                }
                scope::Target::Clarify => self.ambiguous = true,
                scope::Target::Unspecified => {}
            }
        } else if self.no_write {
            self.ambiguous = false;
        }
        self.steps.clear();
        self.forbidden.clear();
        for (active, label) in [
            (self.inspect && !self.show_photos, "원문 조사"),
            (self.show_photos, "사진 표시"),
            (self.reproduce, "실패 재현"),
            (self.edit, "변경 검토 및 적용"),
            (self.verify, "동일 검사 확인"),
            (self.regression, "회귀 시험"),
            (true, "결과 보고"),
        ] {
            if active {
                self.steps.push(label.into());
            }
        }
        for (active, label) in [
            (self.no_process, "명령 실행 금지"),
            (self.no_tests_edit, "테스트 파일 변경 금지"),
            (self.no_write, "변경 금지"),
            (
                self.preserve_values,
                "입력값·저장값 변경 금지 · 소스 패치와 명시한 검사만 허용",
            ),
        ] {
            if active {
                self.forbidden.push(label.into());
            }
        }
        if let Some(path) = &self.only_path {
            self.forbidden.push(format!("{path} 이외 변경 금지"));
        }
    }
    pub(crate) fn allows(&self, call: &ToolCall, risk: Risk) -> bool {
        if self.no_process && risk == Risk::Process
            || (self.no_write || self.ambiguous) && risk != Risk::Read
            || self.preserve_values && !source_or_check(call, risk)
        {
            return false;
        }
        if risk != Risk::Write {
            return true;
        }
        let paths = modified(call);
        if (self.no_tests_edit || self.only_path.is_some()) && paths.is_empty() {
            return false;
        }
        paths.iter().all(|p| {
            let p = p.replace('\\', "/").to_lowercase();
            self.only_path
                .as_ref()
                .is_none_or(|only| scope::matches_path(only, &p))
                && !(self.no_tests_edit
                    && (CheckRun::test_path(&p)
                        || p.split('/').any(|part| {
                            part.contains("test") || part.contains("spec.") || part == "__specs__"
                        })))
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn creating_a_file_is_edit_work_even_without_the_word_edit() {
        for text in [
            "notes/field-note.md 파일을 만들어 줘",
            "Create notes/field-note.md with two lines",
            "보고서를 작성해 notes/report.md에 저장해",
        ] {
            let plan = TaskContract::new("a", text, Mode::Edit, None);
            assert!(plan.edit, "{text}");
            assert!(!plan.no_write, "{text}");
        }
        let plan = TaskContract::new("a", "notes/field-note.md를 읽어 줘", Mode::Edit, None);
        assert!(!plan.edit);
    }

    #[test]
    fn only_supported_direct_file_selectors_can_be_checked_independently() {
        for name in [
            "app.test.cjs",
            "api/PriceTests.cs",
            "test_price.py",
            "tests/a.rs",
            "src/__specs__/view.js",
        ] {
            assert!(CheckRun::test_path(name), "{name}");
        }
        for name in ["contest.rs", "src/latest.rs", "inspector.js"] {
            assert!(!CheckRun::test_path(name), "{name}");
        }
        for args in [
            vec!["--test", "../out.cjs"],
            vec!["--test", "a.cjs", "*.js"],
            vec!["--test", "--require", "override.cjs", "suite.cjs"],
        ] {
            assert!(
                CheckRun::explicit_test_files(
                    "node",
                    &args.into_iter().map(String::from).collect::<Vec<_>>()
                )
                .is_empty()
            );
        }
    }
    #[test]
    fn quoted_unicode_targets_and_conflicts_apply_to_actual_write_paths() {
        let patch = |p: &str| ToolCall {
            name: "apply_patch".into(),
            args: serde_json::json!({"path":p}),
        };
        for text in [
            "‘src/한글 파일.rs’만 수정해 줘",
            "수정은 `./src/한글 파일.rs` 만 해 줘",
            r#"Only edit "SRC\한글 파일.rs"."#,
            "Change only 'src/한글 파일.rs'",
        ] {
            let plan = TaskContract::new("a", text, Mode::Edit, None);
            assert_eq!(
                plan.only_path.as_deref(),
                Some("src/한글 파일.rs"),
                "{text}"
            );
            assert!(plan.allows(&patch("./src/한글 파일.rs"), Risk::Write));
            assert!(!plan.allows(&patch("src/다른 파일.rs"), Risk::Write));
            let batch = ToolCall {
                name: "apply_changes".into(),
                args: serde_json::json!({"files":[{"path":"src/한글 파일.rs"},{"path":"src/다른 파일.rs"}]}),
            };
            assert!(!plan.allows(&batch, Risk::Write));
        }
        for text in [
            "a.rs만, b.rs만 수정해",
            "둘 중 하나만 고쳐 줘",
            "only edit ../other.rs",
        ] {
            let mut plan = TaskContract::new("a", text, Mode::Edit, None);
            assert!(plan.ambiguous, "{text}");
            assert!(!plan.allows(&patch("src/현재.rs"), Risk::Write));
            plan.update("src/현재.rs", Mode::Edit);
            assert!(!plan.ambiguous);
            assert!(plan.allows(&patch("src/현재.rs"), Risk::Write));
            assert!(!plan.allows(&patch("src/다른.rs"), Risk::Write));
        }
    }
    #[test]
    fn preserve_values_does_not_grant_general_write_or_process_access() {
        let request = "입력값 자체는 변경하지 마. 오류를 재현하고 수정 후 테스트를 실행해";
        let mut plan = TaskContract::new("a", request, Mode::Edit, None);
        assert!(plan.edit && plan.verify && plan.preserve_values && !plan.no_write);
        let patch = |path: &str| ToolCall {
            name: "apply_patch".into(),
            args: serde_json::json!({"path":path}),
        };
        assert!(plan.allows(&patch("src/render.js"), Risk::Write));
        for path in [
            "store.json",
            "settings.toml",
            "../a.rs",
            "tests/a.js",
            "a.js:stream.js",
        ] {
            assert!(!plan.allows(&patch(path), Risk::Write));
        }
        let run = |args: &[&str]| ToolCall {
            name: "run_process".into(),
            args: serde_json::json!({"program":"node","args":args}),
        };
        assert!(plan.allows(&run(&["--test", "example.cjs"]), Risk::Process));
        assert!(!plan.allows(&run(&["write.js"]), Risk::Process));
        assert!(!plan.allows(&patch("src/render.js"), Risk::External));
        assert!(!plan.allows(
            &ToolCall {
                name: "save_draft".into(),
                args: serde_json::json!({})
            },
            Risk::Write
        ));
        plan.update("실행은 하지 마", Mode::Edit);
        assert!(!plan.allows(&run(&["--test", "example.cjs"]), Risk::Process));
        plan.update("파일은 수정하지 마", Mode::Edit);
        assert!(plan.no_write && !plan.allows(&patch("src/render.js"), Risk::Write));
        for text in [
            "저장값 자체는 수정하지 마",
            "코드를 고쳐. 입력값은 변경하지 마. 파일은 수정하지 마",
            "코드를 고쳐. 읽기 전용. 저장값은 수정하지 마",
            "코드를 고쳐. 설정 파일과 저장값은 변경하지 마",
            "소스를 수정해. 저장값.json은 수정하지 마",
        ] {
            let plan = TaskContract::new("a", text, Mode::Edit, None);
            assert!(plan.no_write && !plan.edit, "{text}");
        }
    }

    #[test]
    fn test_protection_does_not_weaken_read_only_or_clear_process_bans() {
        for message in [
            "테스트 파일은 건드리지 마. 다른 파일도 수정하지 마",
            "읽기 전용. 테스트 파일도 변경하지 마",
            "Do not edit tests. Do not modify source",
        ] {
            let plan = TaskContract::new("a", message, Mode::Edit, None);
            assert!(
                plan.no_tests_edit && plan.no_write && !plan.edit,
                "{message}"
            );
        }
        let plan = TaskContract::new(
            "a",
            "src/메인.rs만 수정해. 실행은 하지 마",
            Mode::Edit,
            None,
        );
        assert!(plan.no_process && plan.edit && !plan.verify);
        assert_eq!(plan.only_path.as_deref(), Some("src/메인.rs"));
    }
    #[test]
    fn constraints_are_enforced_outside_the_prompt() {
        let mut plan = TaskContract::new(
            "a",
            "src/a.rs만 수정해. 테스트 파일은 변경하지 마. 테스트까지 확인",
            Mode::Edit,
            None,
        );
        assert!(plan.verify && plan.no_tests_edit);
        let call = ToolCall {
            name: "apply_patch".into(),
            args: serde_json::json!({"path":"src/b.rs"}),
        };
        assert!(!plan.allows(&call, Risk::Write));
        plan.update("실행하지 마", Mode::Edit);
        assert!(!plan.verify && !plan.allows(&call, Risk::Process));
        assert!(TaskContract::new("b", "새 대화", Mode::Chat, Some(&plan)).no_tests_edit);
    }
}
