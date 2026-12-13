use super::*;

const SSE: &str = "text/event-stream; charset=utf-8";

fn streaming_caps() -> Value {
    let mut advertised = caps();
    advertised["models"][0]["tool_stream_format"] = json!("openai_sse_v1");
    advertised
}
fn chunk(delta: Value) -> Value {
    json!({"id":"request-1","model":"local","object":"chat.completion.chunk","created":1,
        "choices":[{"index":0,"delta":delta,"finish_reason":null,"logprobs":null}],"usage":null})
}
fn fragments() -> Vec<Value> {
    let mut end = chunk(json!({}));
    end["choices"][0]["finish_reason"] = json!("tool_calls");
    vec![
        chunk(json!({"role":"assistant","content":null})),
        chunk(
            json!({"tool_calls":[{"index":0,"id":"server-id","type":"function","function":{"name":"read_","arguments":""}}]}),
        ),
        chunk(
            json!({"tool_calls":[{"index":0,"function":{"name":"file","arguments":"{\"path\":\"한"}}]}),
        ),
        chunk(
            json!({"tool_calls":[{"index":0,"id":"server-id","function":{"arguments":"글.txt\"}"}}]}),
        ),
        end,
        json!({"id":"request-1","model":"local","choices":[],"usage":{"prompt_tokens":13,"completion_tokens":10,"total_tokens":23},
            "dr_metrics":{"ttft_ms":7,"prompt":"private"}}),
    ]
}
fn events(chunks: &[Value]) -> String {
    let mut result = ": ping\r\n\r\n".to_owned();
    for event in chunks {
        result.push_str(&format!("data: {event}\r\n\r\n"));
    }
    result.push_str("data: [DONE]\n\n");
    result
}

async fn exchange(
    runner: &Runner,
    mock: &Mock,
    data: &[u8],
    mime: &str,
    split: bool,
) -> Result<ModelReply> {
    let (tx, mut rx) = tokio::sync::mpsc::channel(2);
    let req = ModelRequest {
        delta: Some(tx),
        ..action()
    };
    let (reply, _) = tokio::join!(
        timeout(
            Duration::from_secs(6),
            runner.generate(req, CancellationToken::new())
        ),
        async {
            let (mut io, body) = mock.accept(CHAT).await;
            let wire: Value = serde_json::from_slice(&body).unwrap();
            assert_eq!(wire["stream"], true);
            assert_eq!(wire["parallel_tool_calls"], false);
            assert_eq!(wire["stream_options"]["include_usage"], true);
            assert_eq!(
                wire["tools"][0]["function"]["parameters"]["required"],
                json!(["path"])
            );
            let header = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                data.len()
            );
            io.write_all(header.as_bytes()).await.unwrap();
            for part in data.chunks(if split { 1 } else { 65536 }) {
                if io.write_all(part).await.is_err() {
                    break;
                }
                if split {
                    tokio::task::yield_now().await;
                }
            }
        }
    );
    assert!(
        rx.try_recv().is_err(),
        "tool arguments leaked to text stream"
    );
    reply.expect("unexpected retry after receiving native stream")
}

#[tokio::test]
async fn split_utf8_and_multiline_events_produce_exactly_one_checked_action() {
    let mock = Mock::new().await;
    let runner = negotiate(&mock, 200, streaming_caps()).await.unwrap();
    let bytes = events(&fragments()).replacen("data: {", "data: {\r\ndata:", 1);
    let result = exchange(&runner, &mock, bytes.as_bytes(), SSE, true)
        .await
        .unwrap();
    assert_eq!(result.finish_reason, "stop");
    assert_eq!((result.prompt_tokens, result.completion_tokens), (13, 10));
    assert_eq!(result.stats, Some(json!({"ttft_ms":7})));
    assert_eq!(
        serde_json::from_str::<Value>(&result.text).unwrap(),
        json!({"kind":"tool","name":"read_file","args":{"path":"한글.txt"}})
    );
    assert!(!result.text.contains("server-id"));
    let mut summary = chunk(json!({"content":"{\"kind\":\"final\",\"text\":\"결과\"}"}));
    summary["choices"][0]["finish_reason"] = json!("stop");
    summary["usage"] = fragments()[5]["usage"].clone();
    let reply = exchange(&runner, &mock, events(&[summary]).as_bytes(), SSE, false)
        .await
        .unwrap();
    assert_eq!(reply.text, r#"{"kind":"final","text":"결과"}"#);
}

#[tokio::test]
async fn mixed_request_call_model_choice_role_and_schema_are_rejected() {
    let mock = Mock::new().await;
    let runner = negotiate(&mock, 200, streaming_caps()).await.unwrap();
    for (i, path, value) in [
        (0, "/choices/0/delta/role", json!("system")),
        (1, "/choices/0/delta/tool_calls/0/id", json!(" ")),
        (1, "/choices/0/delta/tool_calls/0/type", json!("other")),
        (2, "/id", json!("request-2")),
        (2, "/model", json!("other")),
        (2, "/choices/0/index", json!(1)),
        (2, "/choices/0/delta/tool_calls/0/index", json!(1)),
        (
            2,
            "/choices/0/delta/tool_calls/0/function/name",
            json!("other"),
        ),
        (3, "/choices/0/delta/tool_calls/0/id", json!("call-2")),
        (
            3,
            "/choices/0/delta/tool_calls/0/function/arguments",
            json!("wrong"),
        ),
        (
            3,
            "/choices/0/delta/tool_calls/0/function/arguments",
            json!("\",\"extra\":1}"),
        ),
        (
            3,
            "/choices/0/delta/tool_calls/0/function/arguments",
            json!("\",\"start\":0}"),
        ),
        (
            3,
            "/choices/0/delta/tool_calls/0/function/arguments",
            json!("\",\"start\":\"invalid_json_output\"}"),
        ),
        (4, "/choices/0/finish_reason", json!("stop")),
        (4, "/choices/0/finish_reason", json!("length")),
        (4, "/choices/0/finish_reason", json!("unknown")),
        (5, "/id", json!("other")),
        (5, "/usage/completion_tokens", json!(300)),
    ] {
        let mut parts = fragments();
        *parts[i].pointer_mut(path).unwrap() = value;
        let err = exchange(&runner, &mock, events(&parts).as_bytes(), SSE, false)
            .await
            .unwrap_err();
        assert!(
            !format!("{err:#}").contains("invalid_json_output"),
            "{path}"
        );
    }
    let mut mixed = fragments();
    mixed[0]["choices"][0]["delta"]["content"] = json!("text");
    let mut parallel = fragments();
    let part = parallel[1]["choices"][0]["delta"]["tool_calls"][0].clone();
    parallel[1]["choices"][0]["delta"]["tool_calls"] = json!([part, part]);
    let mut embedded = chunk(
        json!({"content":"{\"kind\":\"tool\",\"name\":\"read_file\",\"args\":{\"path\":\"a\"}}"}),
    );
    embedded["choices"][0]["finish_reason"] = json!("stop");
    embedded["usage"] = fragments()[5]["usage"].clone();
    for bad in [mixed, parallel, vec![embedded]] {
        assert!(
            exchange(&runner, &mock, events(&bad).as_bytes(), SSE, false)
                .await
                .is_err()
        );
    }
}

#[tokio::test]
async fn incomplete_oversized_or_trailing_streams_do_not_dispatch_or_retry() {
    let mock = Mock::new().await;
    let runner = negotiate(&mock, 200, streaming_caps()).await.unwrap();
    let parts = fragments();
    let body = events(&parts);
    let mut huge = parts.clone();
    let part =
        chunk(json!({"tool_calls":[{"index":0,"function":{"arguments":"a".repeat(40000)}}]}));
    huge.splice(3..3, [part.clone(), part]);
    for bad in [
        events(&parts[..4]),
        events(&parts[..5]),
        events(&huge),
        body.replace("data: [DONE]\n\n", ""),
        format!("{body}data: [DONE]\n\n"),
        format!("{body}data: {{"),
        format!("data: {}\n\n", "a".repeat(65536)),
        "event: message\ndata: {}\n\n".into(),
        "data: {\"error\":{\"code\":\"context_length_exceeded\"}}\n\n".into(),
    ] {
        let err = exchange(&runner, &mock, bad.as_bytes(), SSE, false)
            .await
            .unwrap_err();
        assert!(!format!("{err:#}").contains("context_length_exceeded"));
    }
    assert!(
        exchange(&runner, &mock, b"data: \xff\n\n", SSE, false)
            .await
            .is_err()
    );
    assert!(
        exchange(&runner, &mock, body.as_bytes(), "application/json", false)
            .await
            .is_err()
    );
    let (err, _) = tokio::join!(
        timeout(
            Duration::from_secs(2),
            runner.generate(action(), CancellationToken::new())
        ),
        mock.reply(CHAT, 429, json!({"error":{"code":"queue_full"}}))
    );
    assert!(err.unwrap().is_err());
}

#[tokio::test]
async fn interrupted_action_drops_the_whole_assembly_and_oom_halts_queue() {
    let mock = Mock::new().await;
    let runner = negotiate(&mock, 200, streaming_caps()).await.unwrap();
    let token = CancellationToken::new();
    let (cancelled, _) = tokio::join!(runner.generate(action(), token.clone()), async {
        let (mut io, _) = mock.accept(CHAT).await;
        let partial = events(&fragments()[..3]).replace("data: [DONE]\n\n", "");
        io.write_all(
            format!("HTTP/1.1 200 OK\r\nContent-Type: {SSE}\r\nConnection: close\r\n\r\n{partial}")
                .as_bytes(),
        )
        .await
        .unwrap();
        tokio::task::yield_now().await;
        token.cancel();
    });
    assert!(cancelled.unwrap_err().to_string().contains("취소"));
    let valid = events(&fragments()).replace("request-1", "request-2");
    assert!(
        exchange(&runner, &mock, valid.as_bytes(), SSE, false)
            .await
            .is_ok()
    );
    let err = exchange(
        &runner,
        &mock,
        b"data: {\"error\":{\"code\":\"out_of_memory\"}}\n\n",
        SSE,
        false,
    )
    .await
    .unwrap_err();
    assert!(err.downcast_ref::<protocol::MemoryLimit>().is_some());
    assert!(
        timeout(
            Duration::from_secs(1),
            runner.generate(action(), CancellationToken::new())
        )
        .await
        .unwrap()
        .unwrap_err()
        .to_string()
        .contains("큐 중지")
    );
}
