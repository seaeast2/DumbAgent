//! Per-turn recovery. Observations are data, never authorization.
use crate::{ModelReply, ModelRequest, ToolCall, ToolResult, prompt, sensitive};
use anyhow::{Result, ensure};
use serde::Deserialize;
use serde_json::{Value, json};

pub(crate) const MAX_SEARCHES: usize = 3;
pub(crate) const MAX_PAGES: usize = 3;
pub(crate) const MAX_DECISIONS: usize = 10;

// Attach as anyhow context at the adapter boundary. Never infer policy from
// arbitrary stderr, web content or a model-supplied error string.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolFailure {
    InvalidArgs,
    Unsupported,
    Undefined,
    Timeout,
    Unavailable,
}
impl std::fmt::Display for ToolFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::InvalidArgs => "invalid_args",
            Self::Unsupported => "unsupported",
            Self::Undefined => "undefined",
            Self::Timeout => "timeout",
            Self::Unavailable => "unavailable",
        })
    }
}

pub(crate) fn classify(name: &str, result: &ToolResult, failure: Option<ToolFailure>) -> String {
    if !result.success {
        return failure.map_or_else(|| "failed".into(), |f| f.to_string());
    }
    if result.truncated {
        return "truncated".into();
    }
    match name {
        "web_search" => match serde_json::from_str::<Value>(&result.output)
            .ok()
            .and_then(|v| v["content"].as_array().map(Vec::len))
        {
            Some(0) => "empty",
            None => "no_evidence",
            _ => "success",
        },
        "research_report" if !prompt::has_verified_web_quotes(&result.output) => "no_evidence",
        _ if result.output.trim().is_empty() => "empty",
        _ => "success",
    }
    .into()
}

pub(crate) fn next(status: &str) -> &'static str {
    match status {
        "unsupported" => {
            "도구 지원 범위 밖이다. 다른 허용 도구나 직접 풀이를 선택하고 직접 계산한 경우 이를 밝혀라."
        }
        "undefined" => {
            "수학적으로 정의되지 않는 연산이다. 임의의 값을 만들지 말고 이유를 설명하라."
        }
        "invalid_args" => "입력 형식을 확인하고 인자를 고쳐라. 필요한 정보가 없으면 질문하라.",
        "success" => {
            "목표 충족 여부를 확인하라. 정확한 수치와 근거를 보존하고 부족한 부분만 추가로 확인하라."
        }
        _ => {
            "결과가 불충분하다. 같은 호출을 반복하지 말고 허용된 다른 방법을 선택하거나 한계를 밝혀라."
        }
    }
}

pub(crate) fn normalize(s: &str) -> String {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

pub(crate) fn search_forbidden(task: &str) -> bool {
    let flat = normalize(task).replace(' ', "");
    [
        "검색하지",
        "검색은금지",
        "검색금지",
        "검색없이",
        "웹사용금지",
        "donotsearch",
        "don'tsearch",
        "withoutsearch",
        "nowebsearch",
    ]
    .iter()
    .any(|p| flat.contains(p))
}

pub(crate) fn repeat_allowed(task: &str) -> bool {
    let flat = normalize(task).replace(' ', "");
    !search_forbidden(task)
        && prompt::literal_web_query(task).is_none()
        && ![
            "한번만검색",
            "검색은한번",
            "검색한번만",
            "searchonlyonce",
            "searchonce",
            "그대로검색",
            "exactsearchquery",
        ]
        .iter()
        .any(|p| flat.contains(p))
}

pub(crate) fn explicit_evidence(task: &str) -> bool {
    let flat = normalize(task).replace(' ', "");
    [
        "출처",
        "인용",
        "원문",
        "근거",
        "최신",
        "현재",
        "실시간",
        "검증",
        "공식",
        "확인된",
        "source",
        "citation",
        "current",
        "latest",
        "realtime",
        "real-time",
        "verified",
    ]
    .iter()
    .any(|p| flat.contains(p))
}

pub(crate) fn requires_evidence(task: &str) -> bool {
    let flat = normalize(task).replace(' ', "");
    explicit_evidence(task)
        || [
            "오늘",
            "내일",
            "지금",
            "어제",
            "검색해",
            "검색해서",
            "찾아봐",
            "검색해줘",
            "웹검색",
            "searchtheweb",
            "순위",
            "주차",
            "1위",
            "날짜",
            "몇월",
            "며칠",
            "몇일",
            "예보",
            "뉴스",
            "주가",
            "가격",
            "환율",
            "대통령",
            "최근",
            "의학",
            "의료",
            "약물",
            "복용",
            "진단",
            "치료",
            "안전",
            "위험",
            "법률",
            "법적",
            "세금",
            "금융",
            "투자",
            "대출",
            "보험",
            "medical",
            "health",
            "legal",
            "safety",
            "finance",
            "price",
            "ranking",
            "today",
            "tomorrow",
            "yesterday",
        ]
        .iter()
        .any(|p| flat.contains(p))
}

// Only a small, stable, non-personal fact can bypass web verification.
pub(crate) fn direct_fact(task: &str, answer: &str) -> bool {
    let flat = normalize(task).replace(' ', "");
    !requires_evidence(task)
        && !search_forbidden(task)
        && !flat.chars().any(|c| c.is_numeric())
        && [
            "수도는",
            "수도가",
            "수도를",
            "수도어디",
            "capitalof",
            "대륙에",
            "화학기호",
            "행성의이름",
        ]
        .iter()
        .any(|s| flat.contains(s))
        && ![
            "미확인",
            "모르겠",
            "불확실",
            "://",
            "](",
            "www.",
            "출처",
            "조회 시각",
        ]
        .iter()
        .any(|s| answer.contains(s))
        && !answer.trim().is_empty()
        && !sensitive(task)
        && !sensitive(answer)
}

// Suppress a looping suffix before it can become another network request.
pub(crate) fn repeated_phrase(query: &str) -> bool {
    let chars: Vec<_> = normalize(query).replace(' ', "").chars().rev().collect();
    (1..=chars.len() / 4).any(|n| {
        chars[..4 * n]
            .chunks_exact(n)
            .all(|part| part == &chars[..n])
            && !chars[..n].iter().all(char::is_ascii_digit)
    })
}

pub(crate) fn count(items: &[Value], name: &str) -> usize {
    items.iter().filter(|v| v["name"] == name).count()
}

// Persist only the approved queries and counts. Untrusted snippets belong to
// the live presentation and must not become assistant text in the next turn.
pub(crate) fn search_receipt(items: &[Value]) -> String {
    let mut lines = String::new();
    for item in items.iter().filter(|item| item["name"] == "web_search") {
        let Some(query) = item["args"]["query"].as_str().filter(|q| !sensitive(q)) else {
            continue;
        };
        let data = item["result"]
            .as_str()
            .and_then(|s| serde_json::from_str::<Value>(s).ok());
        let result = if item["ok"] != true {
            match item["status"].as_str() {
                Some("timeout") => "검색 시간 초과".into(),
                Some("unavailable") => "검색 서버 연결 실패".into(),
                _ => "검색 요청 실패".into(),
            }
        } else if let Some(data) = data
            && let Some(hits) = data["content"].as_array()
        {
            let mut count = format!("검색 후보 {}건", hits.len());
            if let Some(n) = data["unresponsive_engines"].as_u64().filter(|&n| n > 0) {
                count.push_str(&format!(" · 검색 엔진 {n}곳 응답 불가"));
            }
            count
        } else {
            "결과를 읽지 못했습니다".into()
        };
        lines.push_str(&format!("\n- {} · {result}", prompt::clipped(query, 100)));
    }
    if !lines.is_empty() {
        lines.insert(0, '\n');
    }
    lines
}

#[derive(Default)]
pub(crate) struct State {
    pub enabled: bool,
    pub automatic: bool,
    decisions: usize,
    pub insufficient: bool,
    pub retry: Option<ToolCall>,
    pub unverified: bool,
    pub proposal: bool,
    pub drafted: bool,
    pub exhausted: bool,
    pub stable: bool,
}

impl State {
    pub fn new(enabled: bool) -> Self {
        Self {
            enabled,
            ..Default::default()
        }
    }
    pub fn last_decision(&self) -> bool {
        self.decisions + 1 >= MAX_DECISIONS
    }
    pub fn charge_decision(&mut self) -> Result<()> {
        if self.decisions >= MAX_DECISIONS {
            return Err(Budget.into());
        }
        self.decisions += 1;
        Ok(())
    }

    // No history, workspace, draft, tool output, source, session prefix or
    // free-form correction text may enter this request.
    pub fn request(&self, task: &str, items: &[Value], can_search: bool) -> ModelRequest {
        if !can_search {
            // Independent local answer. Failed search terms can reinforce
            // the very premise that needs correcting.
            return ModelRequest{
                system:r#"질문에 잘못된 전제가 있으면 바로잡고 정확하게 답하라. JSON {"answer":"한국어 답변","topic":"학문 분야"}. topic은 history, culture, geography, science, health, finance, law, safety, current, other 중 하나다. 최신 정보나 검증 요구는 current, 모르면 other. 링크는 쓰지 않는다."#.into(),
                user:task.into(),json:true,max_tokens:256,..Default::default()
            };
        }
        let tried: Vec<_> = items
            .iter()
            .filter(|v| v["name"] == "web_search")
            .map(|v| json!({"query":v["args"]["query"],"status":v["status"]}))
            .collect();
        let reason = if self.insufficient {
            "no_evidence"
        } else {
            items
                .last()
                .and_then(|v| v["status"].as_str())
                .unwrap_or("failed")
        };
        let system = r#"공개 자료를 다시 찾기 위한 검색어를 작성한다. tried는 이미 실패한 검색어 목록이다. task에서 가정된 관계와 수식어를 제거하고 조사할 핵심 대상의 이름만 한두 단어로 추출하라. 대상 이름만 이미 시도했다면 확인할 속성을 추가하라. 전제가 틀려도 검색을 계속한다. 출력은 {"query":"핵심 대상"} 하나. 개인정보나 비공개 자료가 필요할 때만 {"stop":true}."#;
        ModelRequest {
            system: system.into(),
            user: json!({"task":task,"tried":tried,"reason":reason}).to_string(),
            json: true,
            max_tokens: 128,
            decision: Some(crate::DecisionFormat::Replan),
            ..Default::default()
        }
    }

    pub fn decide(
        &mut self,
        reply: &ModelReply,
        items: &[Value],
        can_search: bool,
    ) -> Result<Option<prompt::Action>> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Decision {
            query: Option<String>,
            stop: Option<bool>,
            topic: Option<String>,
            answer: Option<String>,
        }
        ensure!(reply.finish_reason == "stop", "재계획 응답이 잘렸습니다");
        let d: Decision = serde_json::from_str(&reply.text)?;
        if can_search {
            let obj: Value = serde_json::from_str(&reply.text)?;
            ensure!(
                obj.as_object().is_some_and(|m| m.len() == 1)
                    && (d.query.is_some() || d.stop == Some(true)),
                "재검색 형식 오류"
            );
        }
        if can_search && let Some(q) = d.query {
            let query = q.trim();
            ensure!(
                d.stop.is_none()
                    && d.answer.is_none()
                    && d.topic.is_none()
                    && !query.is_empty()
                    && query.len() <= 192
                    && !repeated_phrase(query)
                    && !query.chars().any(char::is_control)
                    && !sensitive(query),
                "재검색 형식 오류"
            );
            if !items.iter().any(|o| {
                o["name"] == "web_search"
                    && o["args"]["query"].as_str().is_some_and(|old| {
                        normalize(old).replace(' ', "") == normalize(query).replace(' ', "")
                    })
            }) {
                let name = "web_search".to_owned();
                let args = json!({"query":query});
                self.retry = Some(ToolCall {
                    name: name.clone(),
                    args: args.clone(),
                });
                self.insufficient = false;
                return Ok(Some(prompt::Action::Tool { name, args }));
            }
            self.exhausted = true;
            return Ok(None);
        } else if self.stable
            && !can_search
            && d.query.is_none()
            && matches!(
                d.topic.as_deref(),
                Some("history" | "culture" | "geography" | "science")
            )
            && d.stop.is_none()
            && let Some(answer) = d.answer
            && !sensitive(&answer)
            && !answer.contains("](")
        {
            let mut local = reply.clone();
            local.text = answer;
            let prompt::Action::Final { text } = prompt::parse_web_answer(&local, &[])? else {
                unreachable!()
            };
            self.unverified = true;
            return Ok(Some(prompt::Action::Final {
                text: format!("웹 미확인 · 모델 자체 답변\n{text}"),
            }));
        }
        Ok(Some(self.unverified_answer()))
    }

    pub fn unverified_answer(&mut self) -> prompt::Action {
        self.unverified = true;
        prompt::Action::Final {
            text: "웹 미확인 · 원문에서 답변을 뒷받침할 근거를 확인하지 못했습니다.".into(),
        }
    }
}

#[derive(Debug)]
pub(crate) struct Budget;
impl std::fmt::Display for Budget {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "모델 판단 횟수 한도 도달 · {MAX_DECISIONS}회")
    }
}
impl std::error::Error for Budget {}

#[test]
fn reserve_last_decision_without_extending_limit() {
    let mut state = State::default();
    for _ in 1..MAX_DECISIONS {
        assert!(!state.last_decision());
        state.charge_decision().unwrap();
    }
    assert!(state.last_decision());
    state.charge_decision().unwrap();
    assert!(state.charge_decision().unwrap_err().is::<Budget>());
}

#[test]
fn replan_requires_a_single_public_decision() {
    for text in [
        r#"{"stop":true,"query":"x"}"#,
        r#"{"query":" "}"#,
        r#"{"query":"x","topic":null}"#,
        r#"{"stop":false}"#,
        r#"{"query":"password=abc"}"#,
        r#"{"query":"날씨 날씨 날씨 날씨"}"#,
    ] {
        assert!(
            State::new(true)
                .decide(
                    &ModelReply {
                        text: text.into(),
                        finish_reason: "stop".into(),
                        ..Default::default()
                    },
                    &[],
                    true
                )
                .is_err()
        );
    }
}
#[test]
fn model_cannot_override_evidence_policy() {
    assert!(direct_fact("프랑스의 수도는 어디야?", "파리입니다."));
    for question in [
        "프랑스의 수도는? 출처 필수",
        "프랑스의 수도는 현재 안전해?",
        "프랑스 수도의 투자 위험",
        "오늘 프랑스 수도의 날씨",
        "프랑스 수도의 주차별 순위",
    ] {
        assert!(!direct_fact(question, "파리입니다."));
    }
    assert!(!direct_fact(
        "프랑스의 수도는?",
        "[파리](https://example.org)"
    ));
}
