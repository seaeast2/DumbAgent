//! One approved server session per query. No workspace edits, client commands,
//! additional roots or server-initiated requests are accepted.
use crate::{
    Action, LocalTools, MAX_OUTPUT, Position, SymbolHit, SymbolKind, digest,
    process::CommandSpec,
    symbols::language,
    workspace::{MAX_FILE, text},
};
use agent_core::ToolResult;
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    process::{ChildStdin, ChildStdout},
};
use tokio_util::sync::CancellationToken;
use url::Url;

pub(crate) const TIMEOUT_SECONDS: u64 = 30;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LanguageServer {
    pub workspace: PathBuf,
    pub executable: PathBuf,
    #[serde(default)]
    pub args: Vec<String>,
    pub language: String,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum QueryKind {
    Definition,
    References,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Query {
    path: String,
    sha256: String,
    line: usize,
    column: usize,
    kind: QueryKind,
}

fn uri(path: &Path) -> Result<String> {
    Ok(Url::from_file_path(path)
        .map_err(|_| anyhow::anyhow!("invalid source URI"))?
        .to_string())
}

fn position(source: &str, line: usize, column: usize) -> Result<Position> {
    let mut start = 0;
    for _ in 0..line {
        start += source[start..].find('\n').context("line out of bounds")? + 1;
    }
    let row = source[start..]
        .split(['\r', '\n'])
        .next()
        .unwrap_or_default();
    let mut units = 0;
    let mut byte = start;
    for ch in row.chars() {
        if units == column {
            break;
        }
        units += ch.len_utf16();
        byte += ch.len_utf8();
    }
    ensure!(units == column, "invalid UTF-16 column");
    Ok(Position {
        line: line + 1,
        column: column + 1,
        byte,
    })
}

fn read_position(source: &str, v: &Value) -> Result<Position> {
    position(
        source,
        v["line"].as_u64().context("missing line")?.try_into()?,
        v["character"]
            .as_u64()
            .context("missing character")?
            .try_into()?,
    )
}

impl LocalTools {
    fn server(&self, language: &str) -> Result<&LanguageServer> {
        let mut matches = self.servers.iter().filter(|s| {
            s.language == language
                && s.workspace.is_absolute()
                && s.workspace.canonicalize().ok().as_ref() == Some(&self.root)
        });
        let server = matches
            .next()
            .context("no approved language server configured for this workspace")?;
        ensure!(
            matches.next().is_none() && server.executable.is_absolute(),
            "invalid or ambiguous language server"
        );
        Ok(server)
    }

    pub(crate) fn language_command(&self, query: &Query) -> Result<CommandSpec> {
        let language = language(&query.path)
            .filter(|l| *l != "text")
            .context("unsupported language")?;
        let cfg = self.server(language)?;
        let data = text(&self.resolve(&query.path)?)?;
        ensure!(
            digest(data.as_bytes()) == query.sha256,
            "source changed since navigation"
        );
        ensure!(
            query.line > 0 && query.column > 0,
            "use 1-based coordinates"
        );
        position(&data, query.line - 1, query.column - 1)?;
        let action = Action::parse(&agent_core::ToolCall {
            name: "run_process".to_owned(),
            args: json!({"program":cfg.executable.to_str().context("invalid executable path")?,"args":cfg.args}),
        })?;
        CommandSpec::new(&self.root, &action, self.requirements)
    }

    fn location(&self, location: &Value, kind: QueryKind) -> Result<SymbolHit> {
        let url = Url::parse(
            location["uri"]
                .as_str()
                .or_else(|| location["targetUri"].as_str())
                .context("missing URI")?,
        )?;
        ensure!(
            url.scheme() == "file"
                && url.host().is_none()
                && url.query().is_none()
                && url.fragment().is_none(),
            "local URI required"
        );
        // Strip the root lexically *before* metadata probes. In particular do
        // not try to canonicalize or read arbitrary server-provided paths.
        let path = url
            .to_file_path()
            .map_err(|_| anyhow::anyhow!("invalid file URI"))?;
        let root = Url::parse(&uri(&self.root)?)?
            .to_file_path()
            .map_err(|_| anyhow::anyhow!("invalid root"))?;
        let rel = path
            .strip_prefix(root)?
            .to_str()
            .context("invalid source path")?
            .replace('\\', "/");
        let data = text(&self.resolve(&rel)?)?;
        let range = if location["targetSelectionRange"].is_object() {
            &location["targetSelectionRange"]
        } else {
            &location["range"]
        };
        let start = read_position(&data, &range["start"])?;
        let end = read_position(&data, &range["end"])?;
        ensure!(end.byte >= start.byte, "reversed range");
        let excerpt = &data[start.byte..end.byte];
        Ok(SymbolHit {
            language: language(&rel).unwrap_or("text").into(),
            kind: match kind {
                QueryKind::Definition => SymbolKind::Definition,
                QueryKind::References => SymbolKind::Reference,
            },
            path: rel,
            start,
            end,
            sha256: digest(data.as_bytes()),
            method: "lsp".into(),
            evidence: "UTF-16 range on local source, verify target hash before editing".into(),
            excerpt: excerpt[..excerpt.floor_char_boundary(256)].to_owned(),
        })
    }

    pub(crate) async fn run_language(
        &self,
        query: Query,
        expected: Value,
        cancel: CancellationToken,
    ) -> Result<ToolResult> {
        let local = self.clone();
        let verification = tokio::task::spawn_blocking(move || {
            local.language_command(&query).map(|spec| (spec, query))
        });
        let (spec, query) = tokio::select! {
            biased;
            _=cancel.cancelled()=>bail!("cancelled"),
            result=verification=>result??,
        };
        ensure!(
            json!((&spec, &query)) == expected,
            "source or server changed, request new approval"
        );
        let lang = language(&query.path).context("unknown language")?;
        let source = self.resolve(&query.path)?;
        let document = uri(&source)?;
        let execute = async {
            let (mut child, _job) = spec.launch(true, &cancel).await?;
            let mut input = child
                .stdin
                .take()
                .context("language server stdin unavailable")?;
            let mut output = BufReader::new(
                child
                    .stdout
                    .take()
                    .context("language server stdout unavailable")?,
            );
            send(
                &mut input,
                json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{
                    "processId":null,"rootUri":uri(&self.root)?,
                    "capabilities":{"general":{"positionEncodings":["utf-16"]}}
                }}),
            )
            .await?;
            let init = response(&mut input, &mut output, 1).await?;
            ensure!(
                init["capabilities"]["positionEncoding"]
                    .as_str()
                    .unwrap_or("utf-16")
                    == "utf-16",
                "unsupported server position encoding"
            );
            send(
                &mut input,
                json!({"jsonrpc":"2.0","method":"initialized","params":{}}),
            )
            .await?;
            let data = text(&self.resolve(&query.path)?)?;
            ensure!(
                digest(data.as_bytes()) == query.sha256,
                "document version changed"
            );
            send(
                &mut input,
                json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{
                    "uri":document,"version":1,"languageId":lang,"text":data
                }}}),
            )
            .await?;
            let mut params = json!({"textDocument":{"uri":document},"position":{"line":query.line-1,"character":query.column-1}});
            let method = match query.kind {
                QueryKind::Definition => "textDocument/definition",
                QueryKind::References => {
                    params["context"] = json!({"includeDeclaration":true});
                    "textDocument/references"
                }
            };
            send(
                &mut input,
                json!({"jsonrpc":"2.0","id":2,"method":method,"params":params}),
            )
            .await?;
            let response = response(&mut input, &mut output, 2).await?;
            let locations = match response {
                Value::Null => Vec::new(),
                Value::Array(v) => v,
                v => vec![v],
            };
            let mut hits = Vec::new();
            let mut ignored = 0;
            let mut truncated = locations.len() > 32;
            for loc in locations.iter().take(32) {
                ensure!(!cancel.is_cancelled(), "cancelled");
                if let Ok(hit) = self.location(loc, query.kind) {
                    hits.push(hit);
                    if serde_json::to_vec(&hits)?.len() > MAX_OUTPUT - 128 {
                        hits.pop();
                        truncated = true;
                        break;
                    }
                } else {
                    ignored += 1;
                }
            }
            ensure!(
                digest(text(&self.resolve(&query.path)?)?.as_bytes()) == query.sha256,
                "document changed during query"
            );
            Ok(ToolResult {
                truncated,
                ..ToolResult::ok(
                    json!({"hits":hits,"ignored":ignored,"truncated":truncated}).to_string(),
                )
            })
        };
        tokio::select! {
            biased;
            _=cancel.cancelled()=>bail!("cancelled"),
            result=tokio::time::timeout(Duration::from_secs(TIMEOUT_SECONDS),execute)=>result.context("language server timed out")?,
        }
    }
}

async fn send(input: &mut ChildStdin, message: Value) -> Result<()> {
    let data = serde_json::to_vec(&message)?;
    input
        .write_all(format!("Content-Length: {}\r\n\r\n", data.len()).as_bytes())
        .await?;
    input.write_all(&data).await?;
    input.flush().await?;
    Ok(())
}

async fn response(
    input: &mut ChildStdin,
    output: &mut BufReader<ChildStdout>,
    id: u64,
) -> Result<Value> {
    let mut remaining = 4 * MAX_FILE;
    for _ in 0..128 {
        let mut header = String::new();
        let mut len = None;
        let mut reader = (&mut *output).take(4096);
        loop {
            header.clear();
            ensure!(
                reader.read_line(&mut header).await? > 0,
                "language server closed or invalid header"
            );
            if header == "\r\n" {
                break;
            }
            if let Some((key, value)) = header.split_once(':')
                && key.eq_ignore_ascii_case("Content-Length")
            {
                ensure!(len.is_none(), "duplicate length");
                len = Some(value.trim().parse::<usize>()?);
            }
        }
        let n = len.context("missing length")?;
        ensure!(
            n <= MAX_FILE && n <= remaining,
            "oversized language response"
        );
        remaining -= n;
        let mut buf = vec![0; n];
        output.read_exact(&mut buf).await?;
        let value: Value = serde_json::from_slice(&buf)?;
        ensure!(value["jsonrpc"] == "2.0", "invalid language protocol");
        if value["method"].is_string() {
            if value.get("id").is_some() {
                send(input,json!({"jsonrpc":"2.0","id":value["id"],"error":{"code":-32601,"message":"Unsupported request"}})).await?;
            }
            continue;
        }
        ensure!(
            value["id"] == id && value.get("error").is_none(),
            "language query failed"
        );
        return value
            .get("result")
            .cloned()
            .context("missing language result");
    }
    bail!("too many language notifications")
}
