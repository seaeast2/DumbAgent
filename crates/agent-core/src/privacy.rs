//! A conservative boundary for the durable transcript and model observations.
//! The live approval uses the original in-memory proposal.
use crate::{EventData, ToolCall, Value};
const HIDDEN: &str = "[비공개]";
fn secret_key(s: &str) -> bool {
    let key = s.to_ascii_lowercase().replace(['-', '_'], "");
    [
        "secret",
        "password",
        "passwd",
        "apikey",
        "authorization",
        "accesskey",
        "clientsecret",
        "cookie",
        "token",
        "privatekey",
        "credential",
        "passphrase",
        "imagebase64",
        "audiobase64",
        "screenshot",
    ]
    .iter()
    .any(|end| key.ends_with(end))
}
pub fn sensitive(s: &str) -> bool {
    let lower = s.to_ascii_lowercase();
    [
        "bearer ",
        "-----begin private key",
        "-----begin rsa private key",
        "-----begin openssh private key",
        "-----begin ec private key",
        "-----begin encrypted private key",
        "github_pat_",
        "ghp_",
        "sk-proj-",
        "data:image/",
        "data:audio/",
        "set-cookie:",
    ]
    .iter()
    .any(|p| lower.contains(p))
        || lower.split_whitespace().any(|word| {
            word.split_once("://").is_some_and(|(_, rest)| {
                rest.split(['/', '?', '#'])
                    .next()
                    .is_some_and(|authority| authority.contains('@'))
            }) || (word.starts_with("--") && secret_key(word.trim_end_matches(['"', '\'', ','])))
        })
        || lower.match_indices(['=', ':']).any(|(i, _)| {
            let prefix = lower[..i].trim_end_matches([' ', '"', '\'', '\t', '\\']);
            secret_key(
                prefix
                    .rsplit(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '_' | '-'))
                    .next()
                    .unwrap_or_default(),
            )
        })
}
pub fn redact(s: &str) -> String {
    if sensitive(s) {
        HIDDEN.to_owned()
    } else {
        s.to_owned()
    }
}
pub(crate) fn scrub_value(v: &mut Value) {
    match v {
        Value::String(s) => *s = redact(s),
        Value::Array(a) => {
            for item in a {
                scrub_value(item);
            }
        }
        Value::Object(o) => {
            for (name, value) in o {
                if secret_key(name)
                    || matches!(
                        name.as_str(),
                        "screenshot" | "image_base64" | "audio_base64"
                    )
                {
                    *value = HIDDEN.into();
                } else {
                    scrub_value(value);
                }
            }
        }
        _ => {}
    }
}
pub(crate) fn private(name: &str) -> bool {
    if name.starts_with("desktop_")
        || matches!(
            name,
            "save_draft" | "export_draft" | "list_drafts" | "list_notes" | "simulate_delivery"
        )
    {
        return true;
    }
    matches!(
        name,
        "draft_email"
            | "draft_event"
            | "save_note"
            | "read_note"
            | "delete_note"
            | "remember"
            | "forget"
            | "recall"
            | "meeting_minutes"
            | "transcribe"
            | "analyze"
            | "desktop_observe"
            | "desktop_type"
    )
}
fn clean(call: &mut ToolCall) {
    if private(&call.name) {
        call.args = serde_json::json!({"private":true});
    } else {
        scrub_value(&mut call.args);
    }
}
fn clean_contract(contract: &mut Option<crate::TaskContract>) {
    if let Some(c) = contract {
        for label in c
            .steps
            .iter_mut()
            .chain(&mut c.forbidden)
            .chain(&mut c.only_path)
        {
            *label = redact(label);
        }
    }
}

/// Use this on both sides of the store so earlier log formats cannot
/// accidentally reintroduce raw tool payloads into new requests or exports.
pub fn durable(mut data: EventData) -> EventData {
    match &mut data {
        EventData::TurnStarted {
            prompt, contract, ..
        } => {
            clean_contract(contract);
            if let Some(rest) = prompt.strip_prefix("/tool ")
                && let Some(name) = rest.split_whitespace().next()
                && private(name)
            {
                *prompt = format!("/tool {name} {HIDDEN}");
            } else {
                *prompt = redact(prompt);
            }
        }
        EventData::UserInput { text, contract } => {
            clean_contract(contract);
            *text = redact(text);
        }
        EventData::AnswerReady { text, presentation } => {
            *text = redact(text);
            if let Some(p) = presentation {
                p.photos.retain(|photo| photo.persist);
                p.sources.retain(|card| card.verified);
                if p.photos.is_empty() && p.sources.is_empty() {
                    *presentation = None;
                }
            }
        }
        EventData::Note { text } | EventData::QuestionAsked { text, .. } => *text = redact(text),
        EventData::ToolStarted { call, .. } => clean(call),
        EventData::ApprovalRequested { call, preview, .. } => {
            *preview = if private(&call.name) {
                HIDDEN.into()
            } else {
                redact(preview)
            };
            clean(call);
        }
        EventData::ToolFinished { name, result, .. } => {
            result.output = if private(name) {
                HIDDEN.into()
            } else {
                redact(&result.output)
            };
        }
        EventData::ModelStarted { model } => *model = redact(model),
        EventData::ModelFinished {
            stats,
            finish_reason,
            ..
        } => {
            if let Some(stats) = stats {
                scrub_value(stats);
            }
            *finish_reason = redact(finish_reason);
        }
        EventData::TurnEnded {
            message, outcome, ..
        } => {
            *message = redact(message);
            if let Some(o) = outcome {
                clean_contract(&mut o.contract);
                o.changed_sha256.retain(|path, _| !sensitive(path));
                for field in o
                    .satisfied
                    .iter_mut()
                    .chain(&mut o.outstanding)
                    .chain(&mut o.changed)
                    .chain(&mut o.changed_tests)
                    .chain(&mut o.omitted_files)
                {
                    *field = redact(field);
                }
                for check in &mut o.checks {
                    check.command = redact(&check.command);
                }
            }
        }
        _ => {}
    }
    data
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn credentials_in_json_logs_and_media_are_excluded() {
        for text in [
            "Authorization: Bearer abc",
            "url?api_key=value",
            r#"{"private_key":"abc"}"#,
            "data:image/png;base64,a",
            "https://person:pass@host/path",
            "tool --password very-secret",
            r#"{"image_base64": "sensitive-pixels"}"#,
        ] {
            assert_eq!(redact(text), HIDDEN);
        }
        assert_eq!(redact("fn parse_config() { }"), "fn parse_config() { }");
        let mut value = serde_json::json!({"items":[{"access_token":"abc"}]});
        scrub_value(&mut value);
        assert!(!value.to_string().contains("abc"));
    }
}
