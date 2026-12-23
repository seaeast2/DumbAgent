use crate::{Runtime, mcp, web};
use agent_core::{Prepared, Risk, ToolCall, ToolExecutor, ToolResult, ToolSpec};
use anyhow::{Context, Result, ensure};
use async_trait::async_trait;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{fs, io::Write, path::PathBuf};
use tokio_util::sync::CancellationToken;

pub(crate) struct Tools(pub Runtime);

#[derive(Deserialize)]
#[serde(
    tag = "name",
    content = "args",
    rename_all = "snake_case",
    deny_unknown_fields
)]
enum Extra {
    Sources {},
    ResearchReport {
        claims: Vec<Value>,
    },
    MeetingMinutes(crate::research::MeetingRequest),
    Transcribe {
        path: String,
    },
    Analyze {
        path: String,
        prompt: Option<String>,
    },
    ImageSearch {
        query: String,
        #[serde(default, rename = "remaining_task")]
        _remaining_task: Option<String>,
    },
    WebSearch {
        query: String,
    },
    FetchUrl {
        url: String,
    },
    McpList {
        server: String,
    },
    McpCall {
        server: String,
        tool: String,
        arguments: Value,
    },
    LoadSkill {
        name: String,
    },
    RunHook {
        name: String,
    },
    SaveNote {
        title: String,
        text: String,
    },
    ReadNote {
        title: String,
    },
    ListNotes {},
    Delegate {
        tasks: Vec<String>,
        #[serde(default)]
        roles: Vec<String>,
        #[serde(default)]
        trees: Vec<String>,
    },
    DeleteNote {
        title: String,
    },
    DraftEmail {
        recipient: String,
        subject: String,
        body: String,
    },
    DraftEvent {
        title: String,
        start: String,
        end: String,
        description: String,
    },
}

fn parse(call: &ToolCall) -> Result<Extra> {
    ensure!(call.args.is_object(), "도구 인자가 객체가 아닙니다");
    let action: Extra = serde_json::from_value(serde_json::to_value(call)?)?;
    if let Extra::MeetingMinutes(request) = &action {
        request.validate()?;
    }
    if let Extra::SaveNote { text, .. } = &action {
        ensure!(
            !text.trim().is_empty() && text.len() <= 65536,
            "메모는 1~65536바이트로 입력하세요"
        );
    }
    Ok(action)
}
fn hash(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
fn spec(name: &str, description: &str, risk: Risk) -> ToolSpec {
    ToolSpec {
        name: name.into(),
        description: description.into(),
        risk,
    }
}

impl Tools {
    fn mcp_identity(&self, server: &str) -> Result<(Value, PathBuf)> {
        if let Some(remote) = self.0.config.remote_mcp.get(server) {
            ensure!(
                self.0.config.web && !self.0.config.mcp.contains_key(server),
                "원격 MCP 비활성 또는 중복 서버 이름"
            );
            remote.validate(None, None)?;
            return self.mcp_pin(hash(&serde_json::to_vec(&("https", server, remote))?));
        }
        let program = self
            .0
            .config
            .mcp
            .get(server)
            .context("등록되지 않은 MCP 서버")?;
        mcp::check_host_policy(&self.0.config.process_requirements)?;
        ensure!(
            program.executable.is_absolute(),
            "MCP 서버는 절대 경로를 지정하세요"
        );
        let executable = hash(&fs::read(&program.executable)?);
        let mut files = Vec::new();
        for arg in &program.args {
            let file = std::path::Path::new(arg);
            if file.is_absolute() && file.is_file() {
                ensure!(
                    file.metadata()?.len() <= 64 * 1024 * 1024,
                    "MCP 인자 파일 크기 확인"
                );
                files.push(hash(&fs::read(file)?));
            }
        }
        let key = hash(&serde_json::to_vec(&(server, program, executable, files))?);
        self.mcp_pin(key)
    }
    fn mcp_pin(&self, key: String) -> Result<(Value, PathBuf)> {
        let path = self.0.config.data_dir.join("mcp-pins").join(&key);
        let pin = if path.try_exists()? {
            let pin = fs::read_to_string(&path)?;
            ensure!(
                pin.len() == 64 && pin.bytes().all(|b| b.is_ascii_hexdigit()),
                "MCP 명세 기록 오류"
            );
            Some(pin)
        } else {
            None
        };
        Ok((json!({"program":key,"schema":pin}), path))
    }
    fn personal(&self) -> PathBuf {
        self.0
            .config
            .data_dir
            .join("notes")
            .join(hash(self.0.config.workspace.to_string_lossy().as_bytes()))
    }
    fn note_path(&self, title: &str) -> Result<PathBuf> {
        ensure!(
            !title.trim().is_empty() && title.len() <= 160 && !title.chars().any(char::is_control),
            "메모 제목 확인"
        );
        Ok(self
            .personal()
            .join(format!("{}.json", hash(title.as_bytes()))))
    }
    fn note(&self, title: &str) -> Result<Option<Value>> {
        let path = self.note_path(title)?;
        match fs::read(path) {
            Ok(bytes) => Ok(Some(serde_json::from_slice(&bytes)?)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    }
    fn hook(&self, name: &str) -> Result<ToolCall> {
        let program = self.0.config.hooks.get(name).context("등록되지 않은 훅")?;
        ensure!(
            program.executable.is_absolute(),
            "훅 실행 파일은 절대 경로여야 합니다"
        );
        Ok(ToolCall {
            name: "run_process".into(),
            args: json!({"program":program.executable,"args":program.args}),
        })
    }
}

#[async_trait]
impl ToolExecutor for Tools {
    fn take_gallery(&self) -> Option<agent_core::Presentation> {
        self.0.sources.gallery.lock().ok()?.take()
    }

    fn source_image(&self, page: &str) -> Option<String> {
        self.0.sources.images.lock().ok()?.get(page).cloned()
    }

    fn file_digest(&self, path: &str) -> Option<String> {
        self.0.local.file_digest(path)
    }

    async fn execute_stream(
        &self,
        prepared: Prepared,
        cancel: CancellationToken,
        output: tokio::sync::mpsc::Sender<String>,
    ) -> Result<ToolResult> {
        if prepared.call.name == "run_process" {
            return self.0.local.execute_stream(prepared, cancel, output).await;
        }
        self.recorded(prepared, cancel, false).await
    }
    async fn execute_knowledge(
        &self,
        prepared: Prepared,
        cancel: CancellationToken,
        _output: tokio::sync::mpsc::Sender<String>,
    ) -> Result<ToolResult> {
        self.recorded(prepared, cancel, true).await
    }
    fn after_success(&self, tool: &str) -> Option<String> {
        self.0.config.after_tools.get(tool).cloned()
    }
    fn change_id(&self, prepared: &Prepared) -> Option<String> {
        if !matches!(
            prepared.call.name.as_str(),
            "apply_patch" | "create_file" | "apply_changes"
        ) {
            return None;
        }
        // LocalTools validates its snapshot digest again immediately before committing the change.
        let snapshot = prepared.state.as_str()?;
        let bytes =
            serde_json::to_vec(&(&self.0.config.workspace, &prepared.call, snapshot)).ok()?;
        Some(hash(&bytes))
    }
    async fn guidance_for(&self, file: &str) -> Option<String> {
        let rt = self.0.clone();
        let file = file.to_owned();
        tokio::task::spawn_blocking(move || rt.guidance(&file))
            .await
            .ok()
    }

    fn specs(&self) -> Vec<ToolSpec> {
        let mut list = self.0.local.specs();
        list.extend(crate::memory::specs());
        list.extend(crate::drafts::specs());
        list.extend(crate::web_cache::specs().into_iter().filter(|s| {
            s.name != "web_search_diagnose"
                || (self.0.config.web && self.0.config.search_endpoint.is_some())
        }));
        list.extend([
            spec("sources","이 턴에 열어 본 자료와 출처 ID {}",Risk::Read),
            spec("research_report",r#"자료 원문 대조, Markdown 반환 {"claims":[{"source":"S1","quote":"실제 문구","conflict":false}]}"#,Risk::Read),
            spec("meeting_minutes",r#"결정과 할 일, 원문 줄·시각. 사용자가 지정한 path, note 또는 전사·영상 source ID 하나만 선택. {"path":"minutes.md","origin":"2026-12-12","timezone":"+09:00"} 기준일·시간대는 확인한 경우에만 지정. expected_sha256으로 변경 확인"#,Risk::Read),
        ]);
        if self.0.config.workspace.join(".git").exists() {
            list.extend(crate::worktree::specs())
        }
        let policy = &self.0.config.desktop_actions;
        if self.0.desktop.is_some()
            && (!policy.allowed_apps.is_empty() || !policy.allowed_hosts.is_empty())
        {
            list.extend(crate::desktop_actions::specs().into_iter().filter(|s| {
                if s.name == "desktop_open_url" {
                    self.0.config.web && !policy.allowed_hosts.is_empty()
                } else if s.name.starts_with("desktop_browser_") {
                    self.0.config.web
                        && policy.driver_port.is_some()
                        && !policy.allowed_hosts.is_empty()
                        && (s.name != "desktop_browser_scroll"
                            || (policy.browser_scroll && !policy.allowed_elements.is_empty()))
                } else {
                    !policy.allowed_apps.is_empty() && !policy.allowed_windows.is_empty()
                }
            }));
        }
        let cfg = &self.0.config;
        if cfg
            .trusted_git
            .iter()
            .filter(|p| p.is_absolute())
            .any(|p| p.canonicalize().as_ref().ok() == Some(&cfg.workspace))
        {
            for spec in &mut list {
                if matches!(spec.name.as_str(), "git_diff" | "git_status" | "git_log") {
                    spec.risk = Risk::Read
                }
            }
        }
        if cfg.web {
            if cfg.search_endpoint.is_some() {
                if cfg.rich_content {
                    list.push(spec("image_search", "사진·앨범 커버를 검색하고 실제 사진 최대 3장을 출처와 함께 대화에 표시", Risk::Network));
                }
                list.push(spec(
                    "web_search",
                    r#"검색 요약 {"query":"검색어"}"#,
                    Risk::Network,
                ))
            }
            list.push(spec(
                "fetch_url",
                r#"원문 {"url":"https://…"}"#,
                Risk::Network,
            ));
        }
        let runner = self.0.runner.get();
        if runner.is_some_and(|r| r.speech()) {
            list.push(spec(
                "transcribe",
                r#"음성 전사 {"path":"meeting.wav"}"#,
                Risk::Read,
            ));
        }
        if runner.is_some_and(|r| r.vision()) {
            list.push(spec(
                "analyze",
                r#"미디어 분석 {"path":"video.mp4","prompt":"질문"}"#,
                Risk::Read,
            ));
        }
        if !cfg.mcp.is_empty() || (cfg.web && !cfg.remote_mcp.is_empty()) {
            list.push(spec(
                "mcp_list",
                &format!(
                    "MCP 명세 {{\"server\":\"이름\"}} 등록 {:?}",
                    cfg.mcp
                        .keys()
                        .chain(cfg.remote_mcp.keys().filter(|_| cfg.web))
                        .collect::<Vec<_>>()
                ),
                Risk::Process,
            ));
            list.push(spec(
                "mcp_call",
                r#"외부 실행 {"server":"이름","tool":"도구","arguments":{}}"#,
                Risk::External,
            ));
        }
        if !cfg.skills.is_empty() {
            list.push(spec(
                "load_skill",
                &format!("스킬 {{\"name\":\"이름\"}} 등록 {:?}", cfg.skills.keys()),
                Risk::Read,
            ))
        }
        if !cfg.hooks.is_empty() {
            list.push(spec(
                "run_hook",
                &format!("훅 {{\"name\":\"이름\"}} 등록 {:?}", cfg.hooks.keys()),
                Risk::Process,
            ))
        }
        list.extend([
            spec("delegate",r#"독립 조사·제안 1~3건 {"tasks":["대안 조사"],"roles":["research"],"trees":["선택적 트리 ID"]}"#,Risk::Read),
            spec("list_notes","프로젝트 메모 목록 {}",Risk::Read),
            spec("read_note",r#"메모 {"title":"제목"}"#,Risk::Read),
            spec("save_note",r#"메모 저장 {"title":"제목","text":"내용"}"#,Risk::Write),
            spec("delete_note",r#"메모 삭제 {"title":"제목"}"#,Risk::Write),
            spec("draft_email",r#"메일 초안 {"recipient":"수신인","subject":"제목","body":"본문"}"#,Risk::Read),
            spec("draft_event",r#"일정 초안 {"title":"제목","start":"RFC3339","end":"RFC3339","description":"내용"}"#,Risk::Read)
        ]);
        list
    }
    async fn prepare(&self, call: &ToolCall) -> Result<Prepared> {
        if matches!(
            call.name.as_str(),
            "web_cache_read" | "web_cache_delete" | "web_search_diagnose"
        ) {
            return crate::web_cache::prepare(&self.0, call);
        }
        if call.name == "export_draft" {
            return crate::drafts::prepare_export(&self.0, call).await;
        }
        if matches!(
            call.name.as_str(),
            "save_draft" | "list_drafts" | "simulate_delivery"
        ) {
            return crate::drafts::prepare(&self.0, call);
        }
        if matches!(call.name.as_str(), "remember" | "forget" | "recall") {
            return crate::memory::prepare(&self.0, call);
        }
        if call.name.starts_with("worktree_") {
            return crate::worktree::prepare(&self.0, call).await;
        }
        if call.name.starts_with("desktop_") {
            return crate::desktop_actions::prepare(&self.0, call).await;
        }
        if self.0.local.specs().iter().any(|s| s.name == call.name) {
            return self.0.local.prepare(call).await;
        }
        let cfg = &self.0.config;
        let mut state = Value::Null;
        let preview = match parse(call)? {
            Extra::ImageSearch { query, .. } => {
                let (url,proof)=web::gallery::review(cfg,&query)?;
                state=proof;
                format!("이미지 검색 및 표시 · {query}\n검색 서버 {url}\n검색어가 외부 검색 엔진에 전달될 수 있습니다. 결과의 공개 HTTPS 이미지 서버에 최대 6회 요청해 사진을 최대 3장 표시합니다. 사진은 대화 기록에 저장하지 않습니다.")
            }
            Extra::WebSearch { query } => {
                let (url, proof) = web::reviewed_destination(cfg, true, &query)?;
                state = proof;
                format!(
                    "검색어 전송 · 검색 요약만 요청합니다.\n검색어 {query}\n목적지 {url}\n검색 서버가 이 질의를 외부 검색 엔진에 전달할 수 있습니다."
                )
            }
            Extra::FetchUrl { url } => {
                self.0.sources.check_fetch_limit(false)?;
                let (target, proof) = web::reviewed_destination(cfg, false, &url)?;
                state = proof;
                format!(
                    "원문 요청 · 평문 로컬 캐시 {}일 (0이면 저장 안 함)\n{target}\n실패한 요청을 포함해 한 턴에 최대 3회 조회합니다.",
                    cfg.web_cache_days
                )
            }
            Extra::McpList { server } | Extra::McpCall { server, .. } => {
                state = self.mcp_identity(&server)?.0;
                if let Some(remote) = cfg.remote_mcp.get(&server) {
                    let target = if let Extra::McpCall {
                        ref tool,
                        ref arguments,
                        ..
                    } = parse(call)?
                    {
                        remote.validate(Some((tool, arguments)), state["schema"].as_str())?
                    } else {
                        remote.validate(None, None)?
                    };
                    let preview = format!(
                        "원격 MCP · 익명 HTTPS · 자동 재시도 없음\n{target}\n허용 도구 {:?}\n요청 {}\n명세 {}\n응답 유실 시 서버에서 직접 확인하세요.",
                        remote.tools, call.args, state["schema"]
                    );
                    return Ok(Prepared {
                        call: call.clone(),
                        state,
                        preview,
                    });
                }
                let program = cfg.mcp.get(&server).context("등록되지 않은 MCP 서버")?;
                ensure!(
                    program.executable.is_absolute(),
                    "MCP 서버는 절대 경로를 지정하세요"
                );
                format!(
                    "MCP 서버 실행 · OS 격리 없음\n파일·네트워크 접근은 사용자 권한을 따릅니다. CPU·메모리 제한 없음 · 응답 제한 90초\n{} {:?}\n실행 폴더 {}\n{}\n프로그램·인자 {}\n명세 {}",
                    program.executable.display(),
                    program.args,
                    program
                        .executable
                        .parent()
                        .context("서버 실행 폴더 누락")?
                        .display(),
                    call.args,
                    state["program"],
                    state["schema"]
                        .as_str()
                        .unwrap_or("미확인 · mcp_list로 먼저 확인 가능")
                )
            }
            Extra::RunHook { name } => {
                let prep = self.0.local.prepare(&self.hook(&name)?).await?;
                state = prep.state;
                prep.preview
            }
            Extra::SaveNote { title, .. } | Extra::DeleteNote { title } => {
                state = json!(self.note(&title)?);
                format!("프로젝트 메모 변경\n이전 내용 {state}\n요청 {}", call.args)
            }
            Extra::DraftEvent {
                ref start, ref end, ..
            } => {
                ensure!(
                    chrono::DateTime::parse_from_rfc3339(start)?
                        < chrono::DateTime::parse_from_rfc3339(end)?,
                    "일정 종료 시각 확인"
                );
                "일정 초안".into()
            }
            _ => call.name.clone(),
        };
        Ok(Prepared {
            call: call.clone(),
            preview,
            state,
        })
    }
    async fn execute(&self, prepared: Prepared, cancel: CancellationToken) -> Result<ToolResult> {
        self.execute_mode(prepared, cancel, false).await
    }
}

impl Tools {
    async fn recorded(&self, prepared: Prepared, cancel: CancellationToken, flat: bool) -> Result<ToolResult> {
        let call = prepared.call.clone();
        let mut result = self.execute_mode(prepared, cancel, flat).await?;
        self.0.sources.record(&call, &mut result)?;
        if call.name == "fetch_url" && result.success && self.0.config.web_cache_days > 0 {
            crate::web_cache::save(&self.0, &result.output)?;
        }
        Ok(result)
    }
    async fn execute_mode(&self, prepared: Prepared, cancel: CancellationToken, flat: bool) -> Result<ToolResult> {
        if matches!(
            prepared.call.name.as_str(),
            "web_cache_read" | "web_cache_delete" | "web_search_diagnose"
        ) {
            return crate::web_cache::execute(&self.0, prepared, cancel).await;
        }
        if prepared.call.name == "export_draft" {
            return crate::drafts::execute_export(&self.0, prepared, cancel).await;
        }
        if matches!(
            prepared.call.name.as_str(),
            "save_draft" | "list_drafts" | "simulate_delivery"
        ) {
            return crate::drafts::execute(&self.0, prepared, cancel);
        }
        if matches!(
            prepared.call.name.as_str(),
            "remember" | "forget" | "recall"
        ) {
            return crate::memory::execute(&self.0, prepared, cancel);
        }
        if prepared.call.name.starts_with("worktree_") {
            return crate::worktree::execute(&self.0, prepared, cancel).await;
        }
        if prepared.call.name.starts_with("desktop_") {
            return crate::desktop_actions::execute(&self.0, prepared, cancel).await;
        }
        if self
            .0
            .local
            .specs()
            .iter()
            .any(|s| s.name == prepared.call.name)
        {
            return self.0.local.execute(prepared, cancel).await;
        }
        ensure!(!cancel.is_cancelled(), "취소됨");
        let cfg = &self.0.config;
        let action = parse(&prepared.call)?;
        let output = match &action {
            Extra::Sources {} => self.0.sources.index()?,
            Extra::ResearchReport { claims } => {
                let tools = Tools(self.0.clone());
                let input = json!({"claims":claims});
                tokio::task::spawn_blocking(move || {
                    crate::research::verify_claims(&tools.0, &input, |title| tools.note(title))?;
                    tools.0.sources.report(input)
                })
                .await??
            }
            Extra::MeetingMinutes(request) => {
                let rt = self.0.clone();
                let request = request.clone();
                let note = request
                    .note
                    .as_deref()
                    .map(|title| self.note(title))
                    .transpose()?
                    .flatten();
                tokio::task::spawn_blocking(move || {
                    crate::research::meeting(
                        &rt,
                        &request,
                        note.as_ref().and_then(|v| v["text"].as_str()),
                    )
                })
                .await??
            }
            Extra::ImageSearch { query, .. } => {
                let (url,proof)=web::gallery::review(cfg,query)?;
                ensure!(prepared.state==proof,"승인 이후 이미지 검색 조건이 변경되었습니다.");
                tokio::select! {
                    biased;
                    _=cancel.cancelled()=>anyhow::bail!("취소됨"),
                    data=web::gallery::search(&self.0.sources,url)=>data?,
                }
            }
            Extra::WebSearch { query: text } | Extra::FetchUrl { url: text } => {
                let search = matches!(action, Extra::WebSearch { .. });
                let (url, proof) = web::reviewed_destination(cfg, search, text)?;
                ensure!(
                    prepared.state == proof,
                    "승인 이후 검색어·목적지·저장 설정이 변경되었습니다. 다시 검토하세요."
                );
                let operation = match (search, flat) {
                    (true, true) => web::Operation::KnowledgeSearch,
                    (false, true) => web::Operation::KnowledgeOriginal,
                    (true, false) => web::Operation::Search,
                    (false, false) => web::Operation::Original,
                };
                tokio::select! {
                    biased;
                    _=cancel.cancelled()=>anyhow::bail!("취소됨"),
                    data=web::fetch_with_images(&self.0.sources, url, operation, cfg.rich_content && cfg.web_images)=>data?,
                }
            }
            Extra::Analyze { path, .. } | Extra::Transcribe { path } => {
                let prompt = if let Extra::Analyze { prompt, .. } = &action {
                    prompt.as_deref().unwrap_or("")
                } else {
                    ""
                };
                let tools = self.0.local.clone();
                let path = path.clone();
                let (bytes, input_hash) = tokio::task::spawn_blocking(move || -> Result<_> {
                    let bytes = tools.read_attachment(&path, 100 * 1024 * 1024)?;
                    let input_hash = hash(&bytes);
                    Ok((bytes, input_hash))
                })
                .await??;
                let runner = self.0.connect().await?;
                let mut object: Value = if matches!(action, Extra::Transcribe { .. }) {
                    crate::audio::transcribe(bytes, &cancel, |part| {
                        runner.media_bytes("transcribe", part, "", cancel.clone())
                    })
                    .await?
                } else {
                    serde_json::from_str(
                        &runner
                            .media_bytes(&prepared.call.name, bytes, prompt, cancel)
                            .await?,
                    )?
                };
                ensure!(object.is_object(), "미디어 인식 결과 형식 오류");
                object["input_sha256"] = json!(input_hash);
                object.to_string()
            }
            Extra::McpList { server } | Extra::McpCall { server, .. } => {
                let (identity, path) = self.mcp_identity(server)?;
                ensure!(
                    prepared.state == identity,
                    "MCP 서버 또는 명세가 변경되었습니다"
                );
                let target = if let Extra::McpCall {
                    tool, arguments, ..
                } = &action
                {
                    Some((tool.as_str(), arguments))
                } else {
                    None
                };
                let expected = target.and_then(|_| identity["schema"].as_str());
                let reply = if let Some(remote) = cfg.remote_mcp.get(server) {
                    mcp::invoke_remote(remote, target, cancel, expected).await?
                } else {
                    let program = cfg.mcp.get(server).context("서버 없음")?;
                    mcp::invoke(program, &cfg.process_requirements, target, cancel, expected)
                        .await?
                };
                if target.is_none() {
                    let doc: Value = serde_json::from_str(&reply)?;
                    let pin = doc["schema_sha256"]
                        .as_str()
                        .context("MCP 명세 해시 누락")?;
                    let dir = path.parent().context("명세 경로 없음")?;
                    fs::create_dir_all(dir)?;
                    let mut staged = tempfile::NamedTempFile::new_in(dir)?;
                    staged.write_all(pin.as_bytes())?;
                    staged.as_file().sync_all()?;
                    staged.persist(path)?;
                }
                reply
            }
            Extra::RunHook { name } => {
                return self
                    .0
                    .local
                    .execute(
                        Prepared {
                            call: self.hook(name)?,
                            ..prepared
                        },
                        cancel,
                    )
                    .await;
            }
            Extra::LoadSkill { name } => {
                let path = cfg.skills.get(name).context("등록되지 않은 스킬")?;
                ensure!(
                    path.is_absolute() && path.metadata()?.len() <= 65536,
                    "스킬 경로나 크기 확인"
                );
                fs::read_to_string(path)?
            }
            Extra::Delegate {
                tasks,
                roles,
                trees,
            } => {
                let mut reservation = prepared.state.clone();
                reservation["roles"] = json!(roles);
                reservation["trees"] = json!(trees);
                crate::review::review(&self.0, tasks, cancel, &reservation).await?
            }
            Extra::ListNotes {} => {
                let mut titles = Vec::new();
                if self.personal().exists() {
                    for item in fs::read_dir(self.personal())?.take(500) {
                        let file = item?;
                        if file.file_type()?.is_file()
                            && file.path().extension().is_some_and(|ext| ext == "json")
                        {
                            titles.push(
                                serde_json::from_slice::<Value>(&fs::read(file.path())?)?["title"]
                                    .clone(),
                            );
                        }
                    }
                }
                json!(titles).to_string()
            }
            Extra::ReadNote { title } => self.note(title)?.context("메모 없음")?.to_string(),
            Extra::SaveNote { title, .. } | Extra::DeleteNote { title } => {
                let path = self.note_path(title)?;
                ensure!(
                    json!(self.note(title)?) == prepared.state,
                    "메모가 바뀌었습니다"
                );
                ensure!(!cancel.is_cancelled(), "취소됨");
                if matches!(action, Extra::DeleteNote { .. }) {
                    fs::remove_file(path)?;
                    format!("삭제됨 · {title}")
                } else {
                    fs::create_dir_all(self.personal())?;
                    let mut t = tempfile::NamedTempFile::new_in(self.personal())?;
                    t.write_all(prepared.call.args.to_string().as_bytes())?;
                    t.persist(path)?;
                    format!("저장됨 · {title}")
                }
            }
            Extra::DraftEmail {
                recipient,
                subject,
                body,
            } => format!("메일 초안 · 미발송\n받는 사람 {recipient}\n제목 {subject}\n\n{body}"),
            Extra::DraftEvent {
                title,
                start,
                end,
                description,
            } => format!("일정 초안 · 미등록\n{title}\n{start} – {end}\n{description}"),
        };
        Ok(ToolResult::ok(output))
    }
}
