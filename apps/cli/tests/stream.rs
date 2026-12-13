//! Exercise the bounded delta channel via an isolated loopback server.
use serde_json::json;
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    process::Command,
    thread,
};

fn run(interrupt: bool) -> std::process::Output {
    let host = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", host.local_addr().unwrap());
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let project = dir.path().join("project");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(home.join("config.toml"), "timeout_secs = 15\n").unwrap();
    let server = thread::spawn(move || {
        let mut frames = String::new();
        for n in 0..300 {
            let text = if n == 1 { "\x1b\u{202e}한" } else { "한" };
            frames.push_str(&format!(
                "{}\n",
                json!({"model":"small","id":"stream","seq":n,"delta":text})
            ));
        }
        if !interrupt {
            frames.push_str(&format!(
                "{}\n",
                json!({"model":"small","id":"stream","seq":300,"finish_reason":"stop",
                "usage":{"prompt_tokens":12,"completion_tokens":300},"dr_metrics":{"ttft_ms":12.1}})
            ));
        }
        for (route,body) in [
            ("GET /health",json!({"status":"ok","ready":true}).to_string()),
            ("GET /v1/models",json!({"data":[{"role":"text","id":"small","resident":true,"ready":true,"context":8192,"backend":"cpu"}]}).to_string()),
            ("GET /dr/v1/capabilities",json!({"version":1,"models":[{"id":"small","max_context":8192,"stream_text":true,"stream_format":"dr_ndjson_v1"}]}).to_string()),
            ("POST /dr/v1/chat/stream",frames),
        ]{
            let (mut io,_)=host.accept().unwrap();
            let mut reader=BufReader::new(&mut io);
            let mut header=String::new();
            reader.read_line(&mut header).unwrap();
            assert!(header.starts_with(route),"{header}");
            let mut length=0usize;
            loop{
                header.clear();
                assert!(reader.read_line(&mut header).unwrap()>0);
                if header=="\r\n"{break;}
                if let Some(n)=header.to_lowercase().strip_prefix("content-length:"){
                    length=n.trim().parse().unwrap();
                }
            }
            reader.read_exact(&mut vec![0;length]).unwrap();
            let content_type=if route.starts_with("POST"){"application/x-ndjson"}else{"application/json"};
            write!(io,"HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).unwrap();
        }
    });
    let out = Command::new(env!("CARGO_BIN_EXE_dumbagent"))
        .current_dir(project)
        .env("DUMBAGENT_HOME", home)
        .args([
            "exec",
            "--endpoint",
            &url,
            "--chat-only",
            "--stream",
            "hello",
        ])
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8_lossy(&out.stdout).trim(),
        "한".repeat(300),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    server.join().unwrap();
    out
}

#[test]
fn cli_stream_drains_beyond_channel_capacity_and_prints_reply_once() {
    let normal = run(false);
    assert!(
        normal.status.success(),
        "{}",
        String::from_utf8_lossy(&normal.stderr)
    );
    assert!(String::from_utf8_lossy(&normal.stderr).contains("12.1ms"));
    let partial = run(true);
    assert!(!partial.status.success());
    assert!(String::from_utf8_lossy(&partial.stderr).contains("응답 중단"));
}

#[test]
fn jsonl_and_stream_are_mutually_exclusive() {
    let out = Command::new(env!("CARGO_BIN_EXE_dumbagent"))
        .args(["exec", "--stream", "--json", "hello"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty());
}
