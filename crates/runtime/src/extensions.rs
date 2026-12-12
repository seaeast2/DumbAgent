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
    Transcribe {
        path: String,
    },
    Analyze {
        path: String,
        prompt: Option<String>,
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
    fn after_success(&self, tool: &str) -> Option<String> {
        self.0.config.after_tools.get(tool).cloned()
    }
    fn change_id(&self, prepared: &Prepared) -> Option<String> {
        if !matches!(prepared.call.name.as_str(), "apply_patch" | "create_file") {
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
        if self.0.config.workspace.join(".git").exists() {
            list.extend(crate::worktree::specs())
        }
        let policy = &self.0.config.desktop_actions;
        if !policy.allowed_apps.is_empty() || !policy.allowed_hosts.is_empty() {
            list.extend(crate::desktop_actions::specs().into_iter().filter(|s| {
                if s.name == "desktop_open_url" {
                    self.0.config.web && !policy.allowed_hosts.is_empty()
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
        if self
            .0
            .runner
            .get()
            .is_some_and(|r| agent_core::ModelProvider::info(r.as_ref()).media)
        {
            list.push(spec(
                "transcribe",
                r#"음성 전사 {"path":"meeting.wav"}"#,
                Risk::Read,
            ));
            list.push(spec(
                "analyze",
                r#"미디어 분석 {"path":"video.mp4","prompt":"질문"}"#,
                Risk::Read,
            ));
        }
        if !cfg.mcp.is_empty() {
            list.push(spec(
                "mcp_list",
                &format!("MCP 명세 {{\"server\":\"이름\"}} 등록 {:?}", cfg.mcp.keys()),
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
            spec("delegate",r#"독립 조회 1~3건 {"tasks":["대안 조사","관련 테스트 찾기"]}"#,Risk::Read),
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
            Extra::WebSearch { query } => {
                format!("검색어 전송\n{}", web::destination(cfg, true, &query)?)
            }
            Extra::FetchUrl { url } => {
                format!("원문 요청\n{}", web::destination(cfg, false, &url)?)
            }
            Extra::McpList { server } | Extra::McpCall { server, .. } => {
                let program = cfg.mcp.get(&server).context("등록되지 않은 MCP 서버")?;
                ensure!(
                    program.executable.is_absolute(),
                    "MCP 서버는 절대 경로를 지정하세요"
                );
                state = json!(hash(&fs::read(&program.executable)?));
                format!(
                    "MCP 서버 실행 · OS 격리 없음\n{} {:?}\n{}",
                    program.executable.display(),
                    program.args,
                    call.args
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
            Extra::WebSearch { query: text } | Extra::FetchUrl { url: text } => {
                let search = matches!(action, Extra::WebSearch { .. });
                let url = web::destination(cfg, search, text)?;
                tokio::select! {_=cancel.cancelled()=>anyhow::bail!("취소됨"),data=web::fetch(url,search)=>data?}
            }
            Extra::Analyze { path, .. } | Extra::Transcribe { path } => {
                let prompt = if let Extra::Analyze { prompt, .. } = &action {
                    prompt.as_deref().unwrap_or("")
                } else {
                    ""
                };
                let tools = self.0.local.clone();
                let path = path.clone();
                let bytes = tokio::task::spawn_blocking(move || {
                    tools.read_attachment(&path, 100 * 1024 * 1024)
                })
                .await??;
                let runner = self.0.connect().await?;
                let text = runner
                    .media_bytes(&prepared.call.name, bytes, prompt, cancel)
                    .await?;
                if matches!(action, Extra::Transcribe { .. }) {
                    let mut object: Value = serde_json::from_str(&text)?;
                    if let Some(segments) = object["segments"].as_array_mut() {
                        for seg in segments {
                            for k in ["start", "end"] {
                                if let Some(v) = seg[k].as_f64() {
                                    seg[format!("{k}_ms")] = json!((v * 1000.0).round() as i64)
                                }
                            }
                        }
                    }
                    object.to_string()
                } else {
                    text
                }
            }
            Extra::McpList { server } | Extra::McpCall { server, .. } => {
                let program = cfg.mcp.get(server).context("서버 없음")?;
                ensure!(
                    prepared.state == hash(&fs::read(&program.executable)?),
                    "MCP 서버 파일이 변경되었습니다"
                );
                let target = if let Extra::McpCall {
                    tool, arguments, ..
                } = &action
                {
                    Some((tool.as_str(), arguments))
                } else {
                    None
                };
                mcp::invoke(program, target, cancel).await?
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
            Extra::Delegate { tasks } => crate::review::review(&self.0, tasks, cancel).await?,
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
