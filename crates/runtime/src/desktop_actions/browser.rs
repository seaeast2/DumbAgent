//! An opt-in local WebDriver can only create a new private Firefox session.
//! Never enumerate existing sessions, connect a profile or request page text.
mod scroll;
#[cfg(test)]
#[path = "browser_tests.rs"]
mod tests;
use super::*;
use reqwest::{Client, Method};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::time::Duration;

const ELEMENT: &str = "element-6066-11e4-a52e-4f735466cecf";

pub(super) struct Session {
    client: Client,
    endpoint: String,
    project: PathBuf,
    url: String,
    tab: String,
    document: String,
}

#[derive(Deserialize)]
#[serde(tag = "name", content = "args", deny_unknown_fields)]
enum Operation {
    #[serde(rename = "desktop_browser_open")]
    Open { url: String },
    #[serde(rename = "desktop_browser_observe")]
    Observe { element: String },
    #[serde(rename = "desktop_browser_scroll")]
    Scroll {
        element: String,
        direction: Direction,
    },
    #[serde(rename = "desktop_browser_source")]
    Source { element: String },
    #[serde(rename = "desktop_browser_close")]
    Close {},
}

fn segment(value: &Value) -> Result<String> {
    let s = value.as_str().context("식별자 누락")?;
    ensure!(
        (1..=160).contains(&s.len())
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'),
        "식별자 형식 오류"
    );
    Ok(s.to_owned())
}

async fn request(client: &Client, url: &str, body: Option<Value>, method: Method) -> Result<Value> {
    let req = client.request(method, url);
    let req = if let Some(json) = body {
        req.json(&json)
    } else {
        req
    };
    let mut response = req
        .send()
        .await
        .map_err(|_| anyhow::anyhow!("시험 브라우저 연결 실패 · 전송 결과 불명"))?;
    ensure!(response.status().is_success(), "시험 브라우저 작업 미확인");
    let mut buffer = vec![];
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| anyhow::anyhow!("브라우저 응답 손상"))?
    {
        ensure!(
            buffer.len().saturating_add(chunk.len()) <= 64 * 1024,
            "브라우저 응답 한도 초과"
        );
        buffer.extend_from_slice(&chunk);
    }
    let mut raw: Value =
        serde_json::from_slice(&buffer).map_err(|_| anyhow::anyhow!("브라우저 응답 형식 오류"))?;
    raw.as_object_mut()
        .and_then(|v| v.remove("value"))
        .context("브라우저 응답 누락")
}

impl Session {
    async fn get(&self, suffix: &str) -> Result<Value> {
        request(
            &self.client,
            &format!("{}/{}", self.endpoint, suffix),
            None,
            Method::GET,
        )
        .await
    }
    async fn marker(&self, selector: &str) -> Result<String> {
        let matches = request(
            &self.client,
            &format!("{}/elements", self.endpoint),
            Some(json!({"using":"css selector","value":selector})),
            Method::POST,
        )
        .await?;
        ensure!(
            matches.as_array().is_some_and(|a| a.len() == 1),
            "시험 항목이 없거나 중복됩니다."
        );
        segment(&matches[0][ELEMENT])
    }
    async fn verify(&self) -> Result<()> {
        ensure!(
            self.get("window/handles").await? == json!([self.tab])
                && self.get("window").await? == self.tab
                && self.get("url").await? == self.url
                && self.marker("html").await? == self.document,
            "창, 페이지 또는 문서가 변경되었습니다."
        );
        Ok(())
    }
    async fn observe(&self, id: &str) -> Result<Value> {
        self.verify().await?;
        let marker = self.marker(&format!("[data-dumbagent='{id}']")).await?;
        let tag = self.get(&format!("element/{marker}/name")).await?;
        ensure!(
            matches!(tag.as_str(), Some("div" | "p" | "span" | "li")),
            "입력 필드를 관찰할 수 없습니다."
        );
        let rect = self.get(&format!("element/{marker}/rect")).await?;
        let visible = self.get(&format!("element/{marker}/displayed")).await?;
        ensure!(
            visible == true
                && ["x", "y", "width", "height"]
                    .iter()
                    .all(|key| rect[*key].is_number())
                && rect["width"].as_f64().is_some_and(|n| n > 0.)
                && rect["height"].as_f64().is_some_and(|n| n > 0.),
            "표시된 항목만 허용합니다."
        );
        self.verify().await?;
        Ok(json!([
            self.endpoint,
            self.tab,
            self.url,
            self.document,
            marker,
            rect,
            tag
        ]))
    }
    /// Only an explicitly published data attribute, never arbitrary DOM text,
    /// input values, active browser tabs, page scripts or cookies.
    async fn published(&self, id: &str) -> Result<(String, Value)> {
        let seen = self.observe(id).await?;
        let marker = segment(&seen[4])?;
        let field = self
            .get(&format!("element/{marker}/attribute/data-dumbagent-source"))
            .await?;
        let text = field
            .as_str()
            .context("페이지에 공개된 자료 속성이 없습니다")?
            .trim();
        ensure!(
            !text.is_empty()
                && text.len() <= 4096
                && !agent_core::sensitive(text)
                && !text.chars().any(|c| c.is_control()
                    || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')),
            "이 자료 속성은 인용할 수 없습니다"
        );
        ensure!(self.observe(id).await? == seen, "페이지 변경으로 확인 만료");
        Ok((text.into(), json!([seen, text])))
    }
    async fn terminate(&self) -> Result<()> {
        request(&self.client, &self.endpoint, None, Method::DELETE).await?;
        Ok(())
    }
}

fn validate(cfg: &Config, url: &str) -> Result<String> {
    let Target::Browser(url) = resolve(
        cfg,
        &ToolCall {
            name: "desktop_open_url".into(),
            args: json!({"url":url}),
        },
    )?
    else {
        anyhow::bail!("허용한 주소가 아닙니다.");
    };
    Ok(url)
}

pub(super) async fn prepare(rt: &Runtime, guard: &StopGuard, call: &ToolCall) -> Result<Prepared> {
    let active = guard.browser.lock().await;
    ensure!(!guard.halted.is_cancelled(), "PC 조작 중지됨");
    let (proposal, _) = prepare_locked(rt, call, active.as_ref()).await?;
    ensure!(!guard.halted.is_cancelled(), "PC 조작 중지됨");
    Ok(proposal)
}

async fn prepare_locked(
    rt: &Runtime,
    call: &ToolCall,
    active: Option<&Session>,
) -> Result<(Prepared, Option<scroll::Step>)> {
    let cfg = &rt.config;
    let port = cfg
        .desktop_actions
        .driver_port
        .filter(|p| *p > 0)
        .context("전용 로컬 WebDriver 포트가 필요합니다.")?;
    if let Some(session) = active {
        ensure!(
            session.project == cfg.workspace
                && session
                    .endpoint
                    .starts_with(&format!("http://127.0.0.1:{port}/session/")),
            "다른 시험 세션입니다."
        );
    }
    let operation: Operation = serde_json::from_value(serde_json::to_value(call)?)?;
    let mut step = None;
    let (preview, snapshot) = match operation {
        Operation::Open { url } => {
            ensure!(active.is_none(), "기존 시험 창을 먼저 닫으세요.");
            let url = validate(cfg, &url)?;
            (
                format!(
                    "전용 Firefox 비공개 세션 열기 · 127.0.0.1:{port}\n{url}\n로그인하지 마세요. 다른 탭이나 프로필에 연결하지 않습니다."
                ),
                json!([port, url]),
            )
        }
        Operation::Observe { element } => {
            safe_id(&cfg.desktop_actions, &element)?;
            let session = active.context("시험 창 없음")?;
            let url = validate(cfg, &session.url)?;
            let snapshot = session.observe(&element).await?;
            (
                format!(
                    "전용 Firefox · {url}\n시험 항목 {element} 표시 상태 확인 · 화면과 입력값 제외"
                ),
                snapshot,
            )
        }
        Operation::Scroll { element, direction } => {
            ensure!(
                cfg.desktop_actions.browser_scroll,
                "시험 영역 스크롤 비활성화"
            );
            safe_id(&cfg.desktop_actions, &element)?;
            let session = active.context("시험 창 없음")?;
            let url = validate(cfg, &session.url)?;
            let pending = scroll::Step::review(session, &element, direction).await?;
            let preview = pending.preview(&url, &element);
            let snapshot = pending.snapshot();
            step = Some(pending);
            (preview, snapshot)
        }
        Operation::Source { element } => {
            ensure!(
                rt.sources.count("original")? < 3,
                "한 턴에 원문 3개까지 허용합니다."
            );
            safe_id(&cfg.desktop_actions, &element)?;
            let session = active.context("시험 창 없음")?;
            let url = validate(cfg, &session.url)?;
            let (text, snapshot) = session.published(&element).await?;
            (
                format!(
                    "동적 공개 자료 인용 · {url}\n표식 {element} · 아래 문구는 검증할 자료입니다. 승인 시 현재 턴의 모델과 보고서에 공유합니다.\n{text}"
                ),
                snapshot,
            )
        }
        Operation::Close {} => {
            let session = active.context("시험 창 없음")?;
            (
                format!("전용 Firefox 시험 세션 닫기 · {}", session.url),
                json!([session.endpoint, session.project]),
            )
        }
    };
    Ok((
        Prepared {
            call: call.clone(),
            state: json!(format!("{:x}", Sha256::digest(snapshot.to_string()))),
            preview,
        },
        step,
    ))
}

pub(super) async fn close(guard: &StopGuard) {
    if let Some(session) = guard.browser.lock().await.take() {
        let _ = session.terminate().await;
    }
}

pub(super) async fn execute(
    rt: &Runtime,
    guard: &StopGuard,
    prepared: Prepared,
    cancel: CancellationToken,
) -> Result<ToolResult> {
    execute_checked(
        rt,
        guard,
        prepared,
        cancel,
        Config::load,
        Duration::from_secs(4),
    )
    .await
}

#[cfg(test)]
async fn execute_with_config(
    rt: &Runtime,
    guard: &StopGuard,
    prepared: Prepared,
    cancel: CancellationToken,
    current: &Config,
) -> Result<ToolResult> {
    execute_checked(
        rt,
        guard,
        prepared,
        cancel,
        || Ok(current.clone()),
        Duration::ZERO,
    )
    .await
}

async fn execute_checked(
    rt: &Runtime,
    guard: &StopGuard,
    prepared: Prepared,
    cancel: CancellationToken,
    load: impl Fn() -> Result<Config>,
    focus_delay: Duration,
) -> Result<ToolResult> {
    ensure!(
        !cancel.is_cancelled() && !guard.halted.is_cancelled(),
        "PC 조작 중지됨"
    );
    let current = load()?;
    let same_policy =
        |cfg: &Config| cfg.desktop_actions == rt.config.desktop_actions && cfg.web == rt.config.web;
    ensure!(same_policy(&current), "설정 변경으로 승인 만료");
    let operation: Operation = serde_json::from_value(serde_json::to_value(&prepared.call)?)?;
    // Do not release the session lock between the final observation and
    // dispatch. A queued close/open could otherwise replace the reviewed tab.
    let mut active = guard.browser.lock().await;
    ensure!(
        !cancel.is_cancelled() && !guard.halted.is_cancelled(),
        "PC 조작 중지됨"
    );
    // The approval belongs to CLI/GPUI. Give the user one bounded opportunity
    // to return to Firefox, then check focus once. Never bring it forward.
    if matches!(operation, Operation::Scroll { .. }) {
        tokio::select! {
            _ = tokio::time::sleep(focus_delay) => {}
            _ = cancel.cancelled() => anyhow::bail!("작업 중단"),
            _ = guard.halted.cancelled() => anyhow::bail!("PC 조작 중지됨"),
        }
    }
    let (check, step) = prepare_locked(rt, &prepared.call, active.as_ref()).await?;
    ensure!(
        check.state == prepared.state && check.preview == prepared.preview,
        "승인한 시험 페이지가 변경되었습니다."
    );
    ensure!(
        !cancel.is_cancelled() && !guard.halted.is_cancelled(),
        "PC 조작 중지됨"
    );
    match operation {
        Operation::Scroll { element, .. } => {
            let session = active.as_ref().context("시험 창 없음")?;
            let step = step.context("시험 영역 확인 실패")?;
            ensure!(same_policy(&load()?), "설정 변경으로 승인 만료");
            step.dispatch(session, &element, &cancel, &guard.halted)
                .await
        }
        Operation::Source { element } => {
            let session = active.as_ref().context("시험 창 없음")?;
            let (text, snapshot) = session.published(&element).await?;
            ensure!(
                prepared.state == json!(format!("{:x}", Sha256::digest(snapshot.to_string())))
                    && !cancel.is_cancelled()
                    && !guard.halted.is_cancelled(),
                "자료가 바뀌었거나 중지되었습니다"
            );
            Ok(ToolResult::ok(
                json!({"source":session.url,"element":element,"content":text,
                "retrieved_at":chrono::Utc::now().to_rfc3339(),"rendered":true})
                .to_string(),
            ))
        }
        Operation::Observe { element } => Ok(ToolResult::ok(format!(
            "시험 항목 {element} · 표시됨 · 페이지 일치"
        ))),
        Operation::Close {} => {
            let session = active.as_ref().context("시험 창 없음")?;
            session.terminate().await?;
            *active = None;
            Ok(ToolResult::ok("전용 시험 세션을 닫았습니다."))
        }
        Operation::Open { url } => {
            ensure!(active.is_none(), "이미 시험 세션이 있습니다.");
            let url = validate(&current, &url)?;
            let port = current
                .desktop_actions
                .driver_port
                .context("WebDriver 설정 필요")?;
            let endpoint = format!("http://127.0.0.1:{port}/session");
            let client = Client::builder()
                .no_proxy()
                .retry(reqwest::retry::never())
                .redirect(reqwest::redirect::Policy::none())
                .timeout(Duration::from_secs(8))
                .build()?;
            let body = json!({"capabilities":{"alwaysMatch":{"browserName":"firefox",
                "moz:firefoxOptions":{"args":["-private"],"prefs":{"signon.rememberSignons":false,"browser.privatebrowsing.autostart":true}}}}});
            ensure!(
                !cancel.is_cancelled() && !guard.halted.is_cancelled(),
                "PC 조작 중지됨"
            );
            let created = request(&client, &endpoint, Some(body), Method::POST)
                .await
                .and_then(|data| segment(&data["sessionId"]))
                .inspect_err(|_| guard.halted.cancel())?;
            let mut session = Session {
                client,
                endpoint: format!("{endpoint}/{created}"),
                project: rt.config.workspace.clone(),
                url,
                tab: String::new(),
                document: String::new(),
            };
            let outcome = async {
                session.tab = segment(&session.get("window").await?)?;
                ensure!(
                    session.get("window/handles").await? == json!([session.tab]),
                    "전용 창이 아닙니다."
                );
                ensure!(
                    !cancel.is_cancelled() && !guard.halted.is_cancelled(),
                    "PC 조작 중지됨"
                );
                request(
                    &session.client,
                    &format!("{}/url", session.endpoint),
                    Some(json!({"url":session.url})),
                    Method::POST,
                )
                .await?;
                session.document = session.marker("html").await?;
                session.verify().await?;
                ensure!(
                    !cancel.is_cancelled() && !guard.halted.is_cancelled(),
                    "PC 조작 중지됨"
                );
                Ok::<(), anyhow::Error>(())
            }
            .await;
            if let Err(err) = outcome {
                if session.terminate().await.is_err() {
                    guard.halted.cancel();
                }
                return Err(err);
            }
            *active = Some(session);
            Ok(ToolResult::ok(
                "전용 시험 페이지의 탭과 문서를 확인했습니다.",
            ))
        }
    }
}
