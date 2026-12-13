//! Exercise the actual transport adapter against a synthetic isolated page.
//! No driver, browser, credentials, keyboard or real desktop required.
use super::*;
use std::sync::{Arc, Mutex};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    sync::Notify,
};

struct Hold {
    route: &'static str,
    pending: Arc<Notify>,
    release: Arc<Notify>,
}

struct Page {
    tab: &'static str,
    document: &'static str,
    element: &'static str,
    tag: &'static str,
    x: i64,
    top: u32,
    focused: bool,
    applied_but_drifted: bool,
    visible: bool,
    published: &'static str,
    leases: usize,
    requests: Vec<String>,
    mutations: Vec<&'static str>,
    hold: Option<Hold>,
}

async fn fixture() -> Result<(Session, Arc<Mutex<Page>>, tokio::task::JoinHandle<()>)> {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
    let session = Session {
        client: Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(2))
            .build()?,
        endpoint: format!("http://{}/session/private", listener.local_addr()?),
        url: "https://example.org/".into(),
        project: PathBuf::default(),
        tab: "primary".into(),
        document: "html1".into(),
    };
    let state = Arc::new(Mutex::new(Page {
        tab: "primary",
        document: "html1",
        element: "elem1",
        tag: "p",
        x: 4,
        top: 0,
        focused: true,
        applied_but_drifted: false,
        visible: true,
        published: "공개 문구",
        leases: 1,
        requests: vec![],
        mutations: vec![],
        hold: None,
    }));
    let service = state.clone();
    let server = tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let mut request = Vec::new();
            loop {
                let mut chunk = [0u8; 2048];
                let Ok(n) = socket.read(&mut chunk).await else {
                    return;
                };
                if n == 0 {
                    return;
                }
                request.extend_from_slice(&chunk[..n]);
                let req = String::from_utf8_lossy(&request);
                if let Some((head, body)) = req.split_once("\r\n\r\n") {
                    let length = head
                        .lines()
                        .find_map(|line| {
                            line.to_ascii_lowercase()
                                .strip_prefix("content-length: ")
                                .and_then(|s| s.parse::<usize>().ok())
                        })
                        .unwrap_or(0);
                    if body.len() >= length {
                        break;
                    }
                }
            }
            let request = String::from_utf8_lossy(&request);
            let mut parts = request.lines().next().unwrap().split_whitespace();
            let method = parts.next().unwrap();
            let route = match parts.next().unwrap() {
                "/session" => "create",
                "/session/private" => "close",
                path => path.strip_prefix("/session/private/").unwrap(),
            };
            let payload = || {
                serde_json::from_str::<Value>(request.split_once("\r\n\r\n").unwrap().1).unwrap()
            };
            let (reply, hold) = {
                let mut page = service.lock().unwrap();
                page.requests.push(route.to_owned());
                let reply = match (method, route) {
                    ("POST", "create") => {
                        let capabilities = payload();
                        let options =
                            &capabilities["capabilities"]["alwaysMatch"]["moz:firefoxOptions"];
                        assert_eq!(options["args"], json!(["-private"]));
                        assert_eq!(options["prefs"]["signon.rememberSignons"], false);
                        assert_eq!(options["prefs"]["browser.privatebrowsing.autostart"], true);
                        assert!(
                            !capabilities
                                .to_string()
                                .to_ascii_lowercase()
                                .contains("profile")
                        );
                        page.mutations.push("create");
                        json!({"sessionId":"private"})
                    }
                    ("POST", "url") => {
                        assert_eq!(payload(), json!({"url":"https://example.org/"}));
                        page.mutations.push("navigate");
                        Value::Null
                    }
                    ("DELETE", "close") => {
                        page.mutations.push("close");
                        Value::Null
                    }
                    ("GET", "window") => json!(page.tab),
                    ("GET", "window/handles") => json!(vec![page.tab; page.leases]),
                    ("GET", "url") => json!("https://example.org/"),
                    ("POST", "elements") => {
                        json!([{(ELEMENT):if request.contains("html"){page.document}else{page.element}}])
                    }
                    ("GET", "element/elem1/name") => json!(page.tag),
                    ("GET", "element/elem1/displayed") => json!(page.visible),
                    ("GET", "element/elem1/rect") => {
                        json!({"x":page.x,"y":2,"width":10,"height":10})
                    }
                    ("GET", "element/elem1/attribute/data-dumbagent-source") => {
                        json!(page.published)
                    }
                    ("POST", "execute/sync") => {
                        let body = payload();
                        assert_eq!(body["script"], scroll::SCRIPT);
                        let args = &body["args"];
                        assert_eq!(args[0], json!({(ELEMENT):page.document}));
                        assert_eq!(args[1], json!({(ELEMENT):page.element}));
                        assert_eq!(args[2], "https://example.org/");
                        assert_eq!(args[3], "demo_item");
                        let seen = json!({"rect":[page.x as f64,2.,10.,10.],
                            "viewport":[1280.,720.,1.],"top":page.top,"limit":45});
                        if args[4].is_null() {
                            assert!(args[5].is_null());
                            seen
                        } else if !page.focused || args[4] != seen {
                            json!(false)
                        } else {
                            let next = u32::try_from(args[5].as_u64().unwrap()).unwrap();
                            assert!((1..=40).contains(&page.top.abs_diff(next)) && next <= 45);
                            page.mutations.push("scroll");
                            page.top = next;
                            if page.applied_but_drifted {
                                page.x += 4;
                            }
                            json!(true)
                        }
                    }
                    unexpected => panic!("unexpected browser route {unexpected:?}"),
                };
                let hold = if page.hold.as_ref().is_some_and(|h| h.route == route) {
                    page.hold.take()
                } else {
                    None
                };
                (reply, hold)
            };
            if let Some(hold) = hold {
                hold.pending.notify_one();
                hold.release.notified().await;
            }
            let message = json!({"value":reply}).to_string();
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{message}",
                message.len()
            );
            let _ = socket.write_all(response.as_bytes()).await;
        }
    });
    Ok((session, state, server))
}

fn isolated_runtime(endpoint: &str) -> Result<(tempfile::TempDir, Runtime)> {
    let test = tempfile::tempdir()?;
    let workspace = test.path().join("sandbox");
    std::fs::create_dir(&workspace)?;
    let mut rt = Runtime::open(Config {
        workspace,
        data_dir: test.path().join("state"),
        web: true,
        desktop_actions: ActionPolicy {
            allowed_hosts: vec!["example.org".into()],
            allowed_elements: vec!["demo_item".into()],
            driver_port: reqwest::Url::parse(endpoint)?.port(),
            ..Default::default()
        },
        ..Default::default()
    })?;
    rt.desktop = Some(StopGuard::isolated());
    Ok((test, rt))
}

fn call(operation: &str) -> ToolCall {
    ToolCall {
        name: format!("desktop_browser_{operation}"),
        args: match operation {
            "open" => json!({"url":"https://example.org/"}),
            "scroll" => json!({"element":"demo_item","direction":"down"}),
            "close" => json!({}),
            _ => json!({"element":"demo_item"}),
        },
    }
}

async fn reviewed(rt: &Runtime, operation: &str) -> Result<ToolResult> {
    let guard = enabled(rt)?;
    let proposal = prepare(rt, guard, &call(operation)).await?;
    execute_with_config(rt, guard, proposal, CancellationToken::new(), &rt.config).await
}

#[tokio::test]
async fn private_session_navigation_observation_source_and_close_use_only_reviewed_routes()
-> Result<()> {
    let (session, page, server) = fixture().await?;
    let (_dir, rt) = isolated_runtime(&session.endpoint)?;
    let guard = enabled(&rt)?;
    let discarded = prepare(&rt, guard, &call("open")).await?;
    assert!(discarded.preview.contains("example.org"));
    assert!(page.lock().unwrap().requests.is_empty());
    let mut revoked = rt.config.clone();
    revoked.desktop_actions.allowed_hosts.clear();
    assert!(
        execute_with_config(&rt, guard, discarded, CancellationToken::new(), &revoked)
            .await
            .is_err()
    );
    assert!(page.lock().unwrap().requests.is_empty());
    assert!(reviewed(&rt, "open").await?.success);
    assert!(prepare(&rt, guard, &call("open")).await.is_err());
    let observed = reviewed(&rt, "observe").await?;
    assert!(observed.success && !observed.output.contains("공개 문구"));
    let source: Value = serde_json::from_str(&reviewed(&rt, "source").await?.output)?;
    assert_eq!(source["content"], "공개 문구");
    assert_eq!(source["source"], "https://example.org/");
    assert!(reviewed(&rt, "close").await?.success);
    assert!(guard.browser.lock().await.is_none());
    assert!(prepare(&rt, guard, &call("observe")).await.is_err());
    assert_eq!(
        page.lock().unwrap().mutations,
        ["create", "navigate", "close"]
    );
    server.abort();
    Ok(())
}

#[tokio::test]
async fn single_container_scroll_requires_opt_in_fresh_approval_and_a_verified_result() -> Result<()>
{
    let (session, page, server) = fixture().await?;
    let (_dir, mut rt) = isolated_runtime(&session.endpoint)?;
    let name = "desktop_browser_scroll";
    assert!(rt.specs().iter().all(|s| s.name != name));
    let legacy = toml::to_string(&rt.config.desktop_actions)?;
    assert!(!legacy.contains("browser_scroll"));
    assert!(!toml::from_str::<ActionPolicy>(&legacy)?.browser_scroll);
    assert!(reviewed(&rt, "open").await?.success);
    page.lock().unwrap().tag = "div";
    assert!(prepare(&rt, enabled(&rt)?, &call("scroll")).await.is_err());
    rt.config.desktop_actions.browser_scroll = true;
    let guard = enabled(&rt)?;
    let spec = rt.specs().into_iter().find(|s| s.name == name).unwrap();
    assert_eq!(spec.risk, Risk::External);
    spec.validate_args(&call("scroll").args)?;
    assert!(
        spec.validate_args(&json!({"element":"demo_item","direction":"left"}))
            .is_err()
    );
    let first = prepare(&rt, guard, &call("scroll")).await?;
    assert!(first.preview.contains("0 → 40") && !first.preview.contains("공개 문구"));
    assert!(reviewed(&rt, "scroll").await?.output.contains("40px"));
    // A duplicate approval sees the changed scroll offset.
    assert!(
        execute_with_config(&rt, guard, first, CancellationToken::new(), &rt.config)
            .await
            .is_err()
    );
    assert!(reviewed(&rt, "scroll").await?.output.contains("45px"));
    assert!(prepare(&rt, guard, &call("scroll")).await.is_err());
    let mut up = call("scroll");
    up.args["direction"] = json!("up");
    let action = prepare(&rt, guard, &up).await?;
    assert!(
        execute_with_config(&rt, guard, action, CancellationToken::new(), &rt.config)
            .await?
            .output
            .contains("5px")
    );
    assert_eq!(
        page.lock().unwrap().mutations,
        ["create", "navigate", "scroll", "scroll", "scroll"]
    );
    close(guard).await;
    server.abort();
    Ok(())
}

#[cfg(windows)]
#[tokio::test]
async fn declining_scroll_at_live_approval_never_sends_mutation() -> Result<()> {
    use agent_core::{EventData, Mode, Status};
    let (session, page, server) = fixture().await?;
    let (_dir, mut rt) = isolated_runtime(&session.endpoint)?;
    rt.config.desktop_actions.browser_scroll = true;
    reviewed(&rt, "open").await?;
    page.lock().unwrap().tag = "div";
    let command = call("scroll");
    let mut handle = rt
        .start(
            None,
            format!("/tool {} {}", command.name, command.args),
            Mode::Edit,
        )
        .await?;
    let mut denied = false;
    while let Some(event) = handle.events.recv().await {
        match event.data {
            EventData::ApprovalRequested {
                approval_id,
                risk,
                preview,
                ..
            } => {
                assert_eq!(risk, Risk::External);
                assert!(preview.contains("demo_item") && preview.contains("40px"));
                handle.control.approve(approval_id, false);
            }
            EventData::ToolStarted { .. } => panic!("denied browser input"),
            EventData::TurnEnded { status, .. } => denied = status == Status::Denied,
            _ => {}
        }
    }
    assert!(denied);
    assert_eq!(page.lock().unwrap().mutations, ["create", "navigate"]);
    let stored = rt.export(&handle.session_id)?;
    assert!(!stored.contains("demo_item") && !stored.contains("example.org"));
    close(enabled(&rt)?).await;
    server.abort();
    Ok(())
}

#[tokio::test]
async fn scroll_refuses_policy_change_or_stop_during_last_observation() -> Result<()> {
    for change in 0..3 {
        let (session, page, server) = fixture().await?;
        let (_dir, mut rt) = isolated_runtime(&session.endpoint)?;
        rt.config.desktop_actions.browser_scroll = true;
        let guard = enabled(&rt)?;
        reviewed(&rt, "open").await?;
        page.lock().unwrap().tag = "div";
        let proposal = prepare(&rt, guard, &call("scroll")).await?;
        let pending = Arc::new(Notify::new());
        let release = Arc::new(Notify::new());
        page.lock().unwrap().hold = Some(Hold {
            route: "execute/sync",
            pending: pending.clone(),
            release: release.clone(),
        });
        let cancel = CancellationToken::new();
        let revoked = std::cell::Cell::new(false);
        let attempt = execute_checked(
            &rt,
            guard,
            proposal,
            cancel.clone(),
            || {
                let mut cfg = rt.config.clone();
                cfg.desktop_actions.browser_scroll = !revoked.get();
                Ok(cfg)
            },
            Duration::ZERO,
        );
        let stop = async {
            pending.notified().await;
            match change {
                0 => cancel.cancel(),
                1 => guard.halted.cancel(),
                _ => revoked.set(true),
            }
            release.notify_one();
        };
        let (result, ()) = tokio::time::timeout(Duration::from_secs(5), async {
            tokio::join!(attempt, stop)
        })
        .await?;
        assert!(result.is_err());
        assert_eq!(page.lock().unwrap().mutations, ["create", "navigate"]);
        close(guard).await;
        server.abort();
    }
    Ok(())
}

#[tokio::test]
async fn failed_focus_or_unverified_scroll_latches_stop_without_retry() -> Result<()> {
    for focused in [false, true] {
        let (session, page, server) = fixture().await?;
        let (_dir, mut rt) = isolated_runtime(&session.endpoint)?;
        rt.config.desktop_actions.browser_scroll = true;
        let guard = enabled(&rt)?;
        reviewed(&rt, "open").await?;
        {
            let mut fixture = page.lock().unwrap();
            fixture.tag = "div";
            fixture.focused = focused;
            fixture.applied_but_drifted = true;
        }
        assert!(reviewed(&rt, "scroll").await.is_err());
        assert!(guard.halted.is_cancelled());
        assert!(reviewed(&rt, "scroll").await.is_err());
        let attempts = page
            .lock()
            .unwrap()
            .mutations
            .iter()
            .filter(|&&s| s == "scroll")
            .count();
        assert_eq!(attempts, usize::from(focused));
        close(guard).await;
        server.abort();
    }
    Ok(())
}

#[tokio::test]
async fn approval_expires_on_tab_document_marker_or_published_content_change() -> Result<()> {
    let (session, page, server) = fixture().await?;
    let (_dir, rt) = isolated_runtime(&session.endpoint)?;
    let guard = enabled(&rt)?;
    assert!(reviewed(&rt, "open").await?.success);
    for change in 0..4 {
        let prepared = prepare(&rt, guard, &call("source")).await?;
        assert!(!prepared.state.to_string().contains("공개 문구"));
        {
            let mut changed = page.lock().unwrap();
            match change {
                0 => changed.tab = "replacement",
                1 => changed.document = "new-document",
                2 => changed.x += 1,
                _ => changed.published = "바뀐 문구",
            }
        }
        assert!(
            execute_with_config(&rt, guard, prepared, CancellationToken::new(), &rt.config)
                .await
                .is_err()
        );
        let mut reset = page.lock().unwrap();
        reset.tab = "primary";
        reset.document = "html1";
    }
    assert_eq!(page.lock().unwrap().mutations, ["create", "navigate"]);
    assert_eq!(rt.sources.count("original")?, 0);
    close(guard).await;
    server.abort();
    Ok(())
}

#[tokio::test]
async fn pending_session_replacement_cannot_split_final_check_from_use() -> Result<()> {
    let (session, page, server) = fixture().await?;
    let (_dir, rt) = isolated_runtime(&session.endpoint)?;
    let guard = enabled(&rt)?;
    assert!(reviewed(&rt, "open").await?.success);
    let approved = prepare(&rt, guard, &call("observe")).await?;
    let pending = Arc::new(Notify::new());
    let release = Arc::new(Notify::new());
    page.lock().unwrap().hold = Some(Hold {
        route: "element/elem1/rect",
        pending: pending.clone(),
        release: release.clone(),
    });
    let done = std::cell::Cell::new(false);
    let observe = async {
        let result =
            execute_with_config(&rt, guard, approved, CancellationToken::new(), &rt.config).await;
        done.set(true);
        result
    };
    let queued_close = async {
        pending.notified().await;
        // Queue another owner of the same session while the first request
        // is waiting on the fake driver. No scheduling sleeps are needed.
        release.notify_one();
        let mut active = guard.browser.lock().await;
        assert!(
            done.get(),
            "session lock released before approved operation finished"
        );
        active.take().unwrap().terminate().await
    };
    let (observation, closed) = tokio::time::timeout(Duration::from_secs(4), async {
        tokio::join!(observe, queued_close)
    })
    .await?;
    assert!(observation?.success);
    closed?;
    assert!(guard.browser.lock().await.is_none());
    assert_eq!(
        page.lock().unwrap().mutations,
        ["create", "navigate", "close"]
    );
    server.abort();
    Ok(())
}

#[tokio::test]
async fn stop_while_driver_reply_is_pending_allows_only_session_cleanup() -> Result<()> {
    for global in [false, true] {
        let (session, page, server) = fixture().await?;
        let (_dir, rt) = isolated_runtime(&session.endpoint)?;
        let guard = enabled(&rt)?;
        let pending = Arc::new(Notify::new());
        let release = Arc::new(Notify::new());
        page.lock().unwrap().hold = Some(Hold {
            route: "window/handles",
            pending: pending.clone(),
            release: release.clone(),
        });
        let cancel = CancellationToken::new();
        let token = if global {
            guard.halted.clone()
        } else {
            cancel.clone()
        };
        let proposal = prepare(&rt, guard, &call("open")).await?;
        let attempt = execute_with_config(&rt, guard, proposal, cancel, &rt.config);
        let stop = async {
            pending.notified().await;
            token.cancel();
            release.notify_one();
        };
        let (result, ()) = tokio::time::timeout(Duration::from_secs(4), async {
            tokio::join!(attempt, stop)
        })
        .await?;
        assert!(result.is_err());
        assert!(guard.browser.lock().await.is_none());
        assert_eq!(page.lock().unwrap().mutations, ["create", "close"]);
        if global {
            let sent = page.lock().unwrap().requests.len();
            assert!(reviewed(&rt, "open").await.is_err());
            assert_eq!(page.lock().unwrap().requests.len(), sent);
        }
        server.abort();
    }
    Ok(())
}

#[tokio::test]
async fn dynamic_source_changes_invalidate_the_approved_snapshot() -> Result<()> {
    let (session, fixture, server) = fixture().await?;
    let (first, snapshot) = session.published("demo_item").await?;
    assert_eq!(first, "공개 문구");
    fixture.lock().unwrap().published = "새 문구";
    assert_ne!(snapshot, session.published("demo_item").await?.1);
    fixture.lock().unwrap().published = "Authorization: Bearer hidden";
    assert!(session.published("demo_item").await.is_err());
    server.abort();
    Ok(())
}
#[tokio::test]
async fn private_page_rejects_replaced_tab_document_and_sensitive_controls() -> Result<()> {
    let (session, fixture, server) = fixture().await?;
    let current = session.observe("demo_item").await?;
    fixture.lock().unwrap().x = 20;
    assert_ne!(session.observe("demo_item").await?, current);
    fixture.lock().unwrap().visible = false;
    assert!(session.observe("demo_item").await.is_err());
    {
        let mut page = fixture.lock().unwrap();
        page.visible = true;
        page.tag = "input";
    }
    assert!(session.observe("demo_item").await.is_err());
    {
        let mut page = fixture.lock().unwrap();
        page.tag = "div";
        page.document = "html2";
    }
    assert!(session.observe("demo_item").await.is_err());
    {
        let mut page = fixture.lock().unwrap();
        page.document = "html1";
        page.tab = "other";
    }
    assert!(session.observe("demo_item").await.is_err());
    {
        let mut page = fixture.lock().unwrap();
        page.tab = "primary";
        page.leases = 2;
    }
    assert!(session.observe("demo_item").await.is_err());
    let page = fixture.lock().unwrap();
    assert!(page.requests.iter().all(|s| !s.contains("value")
        && !s.contains("text")
        && !s.contains("screenshot")
        && !s.contains("cookies")));
    server.abort();
    Ok(())
}

#[test]
fn controlled_windows_recheck_every_identity_and_stop_before_dispatch() -> Result<()> {
    let policy = ActionPolicy {
        allowed_elements: vec![
            "demo_item".into(),
            "demo_password".into(),
            "demo_submit".into(),
        ],
        ..Default::default()
    };
    safe_id(&policy, "demo_item")?;
    for name in ["demo_submit", "demo_password", "unapproved", "demo_item']"] {
        assert!(safe_id(&policy, name).is_err());
    }
    let snapshot = |change: usize| Target::Element {
        owner: Window {
            handle: 123,
            pid: if change == 1 { 11 } else { 10 },
            thread_id: 12,
            created: if change == 2 { 24 } else { 23 },
            executable: "test.exe".into(),
            bounds: [0, 0, 400, 400],
            dpi: if change == 3 { 144 } else { 96 },
        },
        node: Element {
            id: "demo_item".into(),
            runtime_id: vec![if change == 4 { 8 } else { 9 }],
            bounds: [if change == 5 { 100 } else { 0 }, 0, 33, 20],
            role: 50007,
            focused: change == 6,
            selected: change == 7,
        },
        action: ElementAction::Focus,
    };
    let expected = snapshot(0);
    let prepared = Prepared {
        call: ToolCall {
            name: "desktop_element".into(),
            args: json!({}),
        },
        preview: expected.preview(),
        state: serde_json::to_value(expected)?,
    };
    let cancel = CancellationToken::new();
    let mut dispatches = 0;
    for change in 0..=7 {
        if verify(&snapshot(change), &prepared, &cancel).is_ok() {
            dispatches += 1;
        }
    }
    cancel.cancel();
    for _ in 0..10 {
        if verify(&snapshot(0), &prepared, &cancel).is_ok() {
            dispatches += 1;
        }
    }
    assert_eq!(dispatches, 1);
    Ok(())
}
