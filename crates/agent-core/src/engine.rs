use crate::prompt::{self, Action, Context};
use crate::*;
use anyhow::{bail, ensure};
use serde_json::json;
use std::{
    collections::HashSet,
    sync::Arc,
    time::{Duration, Instant},
};

#[derive(Debug, Clone)]
pub struct Limits {
    pub max_tools: usize,
    pub max_tokens: usize,
    pub timeout: Duration,
}
impl Default for Limits {
    fn default() -> Self {
        Self {
            max_tools: 12,
            max_tokens: 65536,
            timeout: Duration::from_secs(1800),
        }
    }
}

pub struct Agent {
    pub model: Arc<dyn ModelProvider>,
    pub tools: Arc<dyn ToolExecutor>,
    pub store: Arc<dyn SessionStore>,
    pub workspace: PathBuf,
    pub instructions: String,
    pub limits: Limits,
}

impl Agent {
    pub fn start(
        &self,
        session: Option<String>,
        prompt: String,
        mode: Mode,
    ) -> Result<AgentHandle> {
        ensure!(
            !prompt.trim().is_empty() && prompt.len() <= 1024 * 1024,
            "비어 있거나 너무 긴 요청"
        );
        let session_id = session.unwrap_or_else(id);
        let lease = self.store.acquire(&session_id, &self.workspace)?;
        let past = self.store.history(&session_id, 0)?;
        let turn_id = id();
        let (tx, rx) = mpsc::channel(32);
        let (out, events) = mpsc::channel(256);
        let cancel = CancellationToken::new();
        let control = Control {
            cancel: cancel.clone(),
            tx,
        };
        let handle = AgentHandle {
            session_id: session_id.clone(),
            turn_id: turn_id.clone(),
            events,
            control,
        };
        let mut turn = Turn {
            session_id,
            turn_id,
            model: self.model.clone(),
            tools: self.tools.clone(),
            store: self.store.clone(),
            context: Context {
                mode,
                task: prompt.clone(),
                prior: prompt::history(&past),
                observations: vec![],
                instructions: self.instructions.clone(),
                next: String::new(),
                correction: String::new(),
                scale: 100,
            },
            rx,
            out,
            cancel,
            limits: self.limits.clone(),
            specs: self
                .tools
                .specs()
                .into_iter()
                .filter(|s| mode == Mode::Edit || (mode == Mode::ReadOnly && s.risk == Risk::Read))
                .collect(),
            spent: 0,
            started: Instant::now(),
            waited: Duration::ZERO,
            corrections: 0,
        };
        turn.emit(EventData::TurnStarted { prompt, mode })?;
        tokio::spawn(async move {
            let result = turn.run().await;
            let (status, message) = match result {
                Ok(m) => m,
                Err(_) if turn.cancel.is_cancelled() || turn.out.is_closed() => {
                    (Status::Cancelled, "사용자 중단".to_string())
                }
                Err(err) => (Status::Failed, format!("{err:#}")),
            };
            // Release the session before making the terminal event observable.
            let end = turn.store.append(
                &turn.session_id,
                &turn.turn_id,
                EventData::TurnEnded { status, message },
            );
            drop(lease);
            if let Ok(event) = end {
                let _ = turn.out.send(event).await;
            }
        });
        Ok(handle)
    }
}

struct Turn {
    session_id: String,
    turn_id: String,
    model: Arc<dyn ModelProvider>,
    tools: Arc<dyn ToolExecutor>,
    store: Arc<dyn SessionStore>,
    context: Context,
    rx: mpsc::Receiver<Input>,
    out: mpsc::Sender<Event>,
    cancel: CancellationToken,
    limits: Limits,
    specs: Vec<ToolSpec>,
    spent: usize,
    started: Instant,
    waited: Duration,
    corrections: u8,
}

type End = (Status, String);

impl Turn {
    fn emit(&self, data: EventData) -> Result<()> {
        let event = self.store.append(&self.session_id, &self.turn_id, data)?;
        // A disconnected client may resume from the durable log. Never execute an
        // action if we could not deliver its authorization prompt.
        self.out
            .try_send(event)
            .map_err(|_| anyhow::anyhow!("이벤트 수신 지연 또는 연결 종료"))
    }
    fn guard(&self) -> Result<()> {
        ensure!(
            !self.cancel.is_cancelled() && !self.out.is_closed(),
            "중단됨"
        );
        Ok(())
    }
    fn remaining(&self) -> Duration {
        self.limits
            .timeout
            .saturating_sub(self.started.elapsed().saturating_sub(self.waited))
    }
    fn steer(&mut self, text: String) -> Result<()> {
        ensure!(text.len() <= 32768, "추가 지시가 너무 깁니다");
        self.context.task.push_str("\n사용자 추가 입력: ");
        self.context.task.push_str(&text);
        self.emit(EventData::UserInput { text })
    }
    fn pending(&mut self) -> Result<bool> {
        let mut changed = false;
        while let Ok(input) = self.rx.try_recv() {
            if let Input::Steer(text) = input {
                self.steer(text)?;
                changed = true
            }
        }
        Ok(changed)
    }
    async fn input(&mut self, key: &str, approval: bool) -> Result<Option<bool>> {
        let start = Instant::now();
        let result = loop {
            tokio::select! {
                biased;
                _=self.cancel.cancelled()=>bail!("중단됨"),
                _=self.out.closed()=>bail!("연결 종료"),
                value=self.rx.recv()=>match value {
                    Some(Input::Approval(id,allow)) if approval && id==key=>break Some(allow),
                    Some(Input::Answer(id,text)) if !approval && id==key=>{self.steer(text)?;break Some(true)},
                    Some(Input::Steer(text))=>{self.steer(text)?;break None},
                    None=>{self.cancel.cancel();bail!("연결 종료")},
                    _=>continue,
                },
            }
        };
        self.waited += start.elapsed();
        Ok(result)
    }
    fn correct(&mut self, error: &str) -> Result<()> {
        ensure!(self.corrections < 1, "재시도 실패: {error}");
        self.corrections += 1;
        self.context.correction = format!(
            "\n이전 응답 오류: {}. 도구 목록과 형식을 확인하고 유효한 JSON 객체 하나만 출력한다.",
            prompt::clipped(error, 240)
        );
        self.emit(EventData::Note {
            text: format!("응답을 한 번 교정합니다. {error}"),
        })
    }
    async fn generate(&mut self, final_only: bool) -> Result<Action> {
        let info = self.model.info();
        let focus = crate::source::Focus::from(&self.context);
        let mut compact = false;
        loop {
            self.guard()?;
            let mut request = if let Some(task) = &focus {
                task.request(&self.context)
            } else {
                self.context
                    .build(&info, &self.specs, compact, final_only)?
            };
            let remaining = self.limits.max_tokens.saturating_sub(self.spent);
            ensure!(remaining > 0, "토큰 예산 소진");
            request.max_tokens = request.max_tokens.min(remaining);
            self.emit(EventData::ModelStarted {
                model: info.id.clone(),
            })?;
            let start = Instant::now();
            let estimate = prompt::estimate(&request.system) + prompt::estimate(&request.user);
            let child = self.cancel.child_token();
            let result = tokio::select! {
                biased;
                _=self.cancel.cancelled()=>bail!("중단됨"),
                _=self.out.closed()=>{child.cancel();bail!("연결 종료")},
                _=tokio::time::sleep(self.remaining())=>{child.cancel();bail!("추론 시간 초과")},
                output=self.model.generate(request,child.clone())=>output,
            };
            let reply = match result {
                Ok(reply) => reply,
                Err(err) if !compact && format!("{err:#}").contains("context_length_exceeded") => {
                    compact = true;
                    self.emit(EventData::Note {
                        text: "모델 문맥 한도에 맞춰 다시 요청합니다.".into(),
                    })?;
                    continue;
                }
                Err(err) if format!("{err:#}").contains("invalid_json_output") => {
                    self.correct("invalid_json_output")?;
                    continue;
                }
                Err(err) => return Err(err),
            };
            self.spent = self
                .spent
                .saturating_add(reply.prompt_tokens)
                .saturating_add(reply.completion_tokens);
            self.context.calibrate(estimate, reply.prompt_tokens);
            self.emit(EventData::ModelFinished {
                queue_ms: reply.queue_ms,
                prompt_tokens: reply.prompt_tokens,
                completion_tokens: reply.completion_tokens,
                elapsed_ms: start.elapsed().as_millis() as u64,
                finish_reason: reply.finish_reason.clone(),
            })?;
            let parsed = if let Some(task) = &focus {
                task.parse(&reply)
            } else {
                prompt::parse(&reply, self.context.mode)
            };
            match parsed {
                Ok(action) => {
                    self.context.correction.clear();
                    return Ok(action);
                }
                Err(err) if self.context.mode != Mode::Chat => {
                    self.correct(&err.to_string())?;
                    compact = true
                }
                Err(err) => return Err(err),
            }
        }
    }
    async fn run(&mut self) -> Result<End> {
        let mut repeats = HashSet::new();
        let mut writes = HashSet::new();
        let mut evidence = crate::verification::Evidence::default();
        let mut final_only = false;
        let direct = self
            .context
            .task
            .strip_prefix("/tool ")
            .map(|line| -> Result<ToolCall> {
                let (name, args) = line.trim().split_once(' ').unwrap_or((line.trim(), "{}"));
                let args: Value = serde_json::from_str(args)?;
                ensure!(
                    args.is_object() && !name.is_empty(),
                    "사용법: /tool 이름 {{JSON 인자}}"
                );
                Ok(ToolCall {
                    name: name.into(),
                    args,
                })
            })
            .transpose()?;
        let mut after_tool = None;
        let mut calls = 0usize;
        let mut rounds = 0usize;
        loop {
            self.guard()?;
            rounds += 1;
            if self.remaining().is_zero()
                || self.spent >= self.limits.max_tokens
                || rounds > self.limits.max_tools * 2 + 6
            {
                return Ok((Status::Limit, "실행 시간 또는 작업 예산 소진".into()));
            }
            if self.pending()? {
                after_tool = None;
                final_only = false
            }
            let action = if let Some(call) = &direct {
                ensure!(rounds == 1, "직접 요청이 취소되었거나 변경되었습니다");
                Action::Tool {
                    name: call.name.clone(),
                    args: call.args.clone(),
                }
            } else if let Some(name) = after_tool.take() {
                Action::Tool {
                    name: "run_hook".into(),
                    args: json!({"name":name}),
                }
            } else if rounds == 1
                && let Some(read) = crate::source::first(&self.context)
                && self
                    .specs
                    .iter()
                    .any(|s| s.name == read.name && s.risk == Risk::Read)
            {
                Action::Tool {
                    name: read.name,
                    args: read.args,
                }
            } else if rounds == 2
                && !final_only
                && calls < self.limits.max_tools
                && let Some(read) =
                    crate::source::Focus::from(&self.context).and_then(|focus| focus.source_line())
                && self
                    .specs
                    .iter()
                    .any(|s| s.name == read.name && s.risk == Risk::Read)
            {
                Action::Tool {
                    name: read.name,
                    args: read.args,
                }
            } else {
                self.generate(final_only).await?
            };
            self.guard()?;
            if self.pending()? {
                final_only = false;
                continue;
            }
            if self.spent > self.limits.max_tokens {
                return Ok((Status::Limit, "토큰 예산 소진".into()));
            }
            let call = match action {
                Action::Final { mut text } => {
                    evidence.report(&mut text);
                    self.emit(EventData::AnswerReady { text })?;
                    return Ok(if !evidence.failed() {
                        (Status::Success, "완료".into())
                    } else {
                        (Status::Failed, "도구 실행 실패".into())
                    });
                }
                Action::Ask { text } => {
                    let key = id();
                    self.emit(EventData::QuestionAsked {
                        question_id: key.clone(),
                        text,
                    })?;
                    self.input(&key, false).await?;
                    continue;
                }
                Action::Tool { name, args } => ToolCall { name, args },
            };
            if final_only || calls >= self.limits.max_tools {
                return Ok((Status::Limit, "같은 호출 반복 또는 도구 예산 소진".into()));
            }
            let Some(risk) = self
                .specs
                .iter()
                .find(|s| s.name == call.name)
                .map(|s| s.risk)
            else {
                if self.tools.specs().iter().any(|s| s.name == call.name) {
                    return Ok((Status::Denied, "현재 모드에서 허용되지 않은 도구".into()));
                }
                ensure!(direct.is_none(), "사용할 수 없는 도구: {}", call.name);
                self.correct("등록되지 않은 도구")?;
                continue;
            };
            let fingerprint = serde_json::to_string(&call)?;
            if repeats.contains(&fingerprint) || writes.contains(&fingerprint) {
                self.context.next =
                    "완료한 요청을 반복했다. 지금까지 확인한 근거로만 최종 답변을 작성해라.".into();
                self.emit(EventData::Note {
                    text: "반복 호출을 생략했습니다.".into(),
                })?;
                final_only = true;
                continue;
            }
            let prepared = match self.tools.prepare(&call).await {
                Ok(p) => p,
                Err(e) if direct.is_some() => return Err(e),
                Err(e) => {
                    self.correct(&e.to_string())?;
                    continue;
                }
            };
            ensure!(prepared.call == call, "검증 중 도구 인자가 변경되었습니다");
            self.guard()?;
            if self.pending()? {
                continue;
            }
            let call_id = id();
            if risk != Risk::Read {
                let key = id();
                self.emit(EventData::ApprovalRequested {
                    approval_id: key.clone(),
                    change_id: self.tools.change_id(&prepared),
                    call_id: call_id.clone(),
                    call: call.clone(),
                    preview: prepared.preview.clone(),
                    risk,
                })?;
                let before = self.waited;
                let decision = self.input(&key, true).await?;
                self.emit(EventData::ApprovalResolved {
                    approval_id: key,
                    allow: decision == Some(true),
                    waited_ms: (self.waited - before).as_millis() as u64,
                })?;
                match decision {
                    None => continue,
                    Some(false) => return Ok((Status::Denied, "승인 거부".into())),
                    _ => {}
                }
            }
            self.guard()?;
            if self.pending()? {
                continue;
            }
            if self.remaining().is_zero() {
                return Ok((Status::Limit, "시간 예산 소진".into()));
            }
            calls += 1;
            self.emit(EventData::ToolStarted {
                call_id: call_id.clone(),
                call: call.clone(),
            })?;
            self.guard()?;
            let token = self.cancel.child_token();
            let run = self.tools.execute(prepared, token.clone());
            tokio::pin!(run);
            let mut result = tokio::select! {
                value=&mut run=>value,
                _=self.out.closed()=>{token.cancel();run.await},
                _=tokio::time::sleep(self.remaining())=>{token.cancel();run.await},
            }
            .unwrap_or_else(|e| ToolResult {
                output: format!("{e:#}"),
                ..Default::default()
            });
            if result.output.len() > 65536 {
                result.output = prompt::clipped(&result.output, 65530);
                result.truncated = true
            }
            self.emit(EventData::ToolFinished {
                call_id,
                name: call.name.clone(),
                result: result.clone(),
            })?;
            self.guard()?;
            if direct.is_some() {
                let status = if result.success {
                    Status::Success
                } else {
                    Status::Failed
                };
                self.emit(EventData::AnswerReady {
                    text: result.output,
                })?;
                return Ok((
                    status,
                    if result.success {
                        "완료"
                    } else {
                        "도구 실행 실패"
                    }
                    .into(),
                ));
            }
            // Some users explicitly reserve command execution for themselves.
            if result.success
                && call.name == "apply_patch"
                && !evidence.failed()
                && [
                    "내가 할게",
                    "내가 실행",
                    "직접 테스트할",
                    "실행하지 마",
                    "테스트하지 마",
                    "do not run",
                    "I'll run",
                ]
                .iter()
                .any(|s| self.context.task.contains(s))
            {
                self.emit(EventData::AnswerReady {
                    text: format!(
                        "{} 변경을 적용했습니다. 테스트는 실행하지 않았습니다.",
                        call.args["path"].as_str().unwrap_or_default()
                    ),
                })?;
                return Ok((Status::Success, "패치 적용".into()));
            }
            if call.name == "read_file"
                && result.success
                && let Some(path) = call.args["path"].as_str()
                && let Some(guidance) = self.tools.guidance_for(path).await
            {
                self.context.instructions = guidance;
            }
            evidence.observe(&call, &result);
            if risk == Risk::Write && result.success {
                repeats.clear();
            }
            if risk == Risk::Read || risk == Risk::Process {
                repeats.insert(fingerprint);
            } else {
                writes.insert(fingerprint);
            }
            if self.context.mode == Mode::Edit
                && result.success
                && call.name != "run_hook"
                && self
                    .specs
                    .iter()
                    .any(|s| s.name == "run_hook" && s.risk == Risk::Process)
                && let Some(name) = self.tools.after_success(&call.name)
            {
                self.emit(EventData::Note {
                    text: format!("{} 완료 후 등록된 훅을 검토합니다. {name}", call.name),
                })?;
                after_tool = Some(name);
            }
            self.context.next = if result.success && call.name == "search_text" {
                "이미 검색을 마쳤다. 요청에 맞게 찾은 위치를 답하거나 필요한 파일을 읽어라."
            } else if result.success {
                "완료한 작업을 반복하지 말고 결과를 확인하여 답하거나 다음 필요한 행동을 선택해라."
            } else {
                "실패한 작업을 확인하고 원인을 해결하거나 오류를 사용자에게 알려라."
            }
            .into();
            self.context.observations.push(json!({"name":call.name,"args":call.args,"ok":result.success,"result":result.output,"exit_code":result.exit_code}));
        }
    }
}
