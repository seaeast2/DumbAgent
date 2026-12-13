//! Only project documents may be opened as files. Notes and media timestamps
//! refer to the recorded quote. Never invoke an OS player or a shell here.
use super::{Entry, Evidence, timestamp};
use crate::{Desktop, Pane, Request, theme::*};
use gpui::{ClipboardItem, Context, Div, prelude::*, px};
use serde_json::Value;

pub(super) struct Point {
    location: String,
    description: String,
    quote: String,
    document: Option<(String, usize)>,
}

impl Point {
    fn parse(kind: &str, path: &str, quote: &str, point: &Value) -> Option<Self> {
        let line = usize::try_from(point["line"].as_u64()?).ok()?;
        let location = point["copy_location"].as_str()?;
        if line == 0 || location.len() > 4352 || location.chars().any(char::is_control) {
            return None;
        }
        let description = match kind {
            "media" => {
                let segment = &point["segment"];
                let start = segment["start_ms"].as_u64()?;
                let end = segment["end_ms"].as_u64()?;
                if start > end {
                    return None;
                }
                let label = if segment["channel"] == "frames" {
                    "화면"
                } else {
                    "발화"
                };
                format!("{label} · {} – {}", timestamp(start), timestamp(end))
            }
            "document" | "note" if point["segment"].is_null() => format!("{line}행"),
            _ => return None,
        };
        Some(Self {
            location: location.to_owned(),
            description,
            quote: quote.to_owned(),
            document: (kind == "document").then(|| (path.to_owned(), line)),
        })
    }

    pub(super) fn controls(self, index: usize, cx: &mut Context<Desktop>) -> Div {
        let copy = self.location.clone();
        let open = if self.document.is_some() {
            "원문 열기"
        } else {
            "기록 열기"
        };
        column().gap(px(4.)).child(label(self.description)).child(
            row()
                .gap(px(6.))
                .child(
                    button(("open-point", index), open)
                        .bg(rgb(CONTROL))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if this.busy() {
                                return;
                            }
                            if let Some((path, line)) = &self.document {
                                this.request(
                                    Request::Source {
                                        path: path.clone(),
                                        line: *line,
                                        recorded: Some(format!("{path}:{line}: {}", self.quote)),
                                    },
                                    "회의 원문 여는 중",
                                    cx,
                                );
                            } else {
                                this.source = (self.location.clone(), self.quote.clone(), None);
                                this.pane = Pane::Source;
                                cx.notify();
                            }
                        })),
                )
                .child(
                    button(("copy-point", index), "위치 복사").on_click(cx.listener(
                        move |this, _, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()));
                            this.message = Some(("원문 위치를 복사했습니다.".into(), false));
                            cx.notify();
                        },
                    )),
                ),
        )
    }
}

pub(super) fn parse(data: &Value) -> Option<Evidence> {
    let path = data["path"].as_str()?;
    let source = data["source_kind"].as_str()?;
    let items = data["items"].as_array()?;
    if items.len() > 100 || path.len() > 4096 || path.chars().any(char::is_control) {
        return None;
    }
    let mut entries = Vec::new();
    let mut count = 0;
    for item in items {
        if item["source"] != path || item["source_id"].as_str()? != data["source_id"].as_str()? {
            return None;
        }
        let quote = item["quote"].as_str()?;
        let positions = item["positions"].as_array()?;
        count += positions.len();
        if count > 500 || positions.is_empty() || quote.len() > 8192 {
            return None;
        }
        let mut due = item["due"].as_str().unwrap_or("미정").to_owned();
        if let Some(day) = item["due_absolute"].as_str()
            && day != due
        {
            due.push_str(&format!(" ({day})"));
        }
        let kind = match item["kind"].as_str()? {
            "task" => "할 일",
            "decision" => "결정",
            _ => return None,
        };
        let status = if item["confirmed"].as_bool()? {
            "확정"
        } else {
            "미확정"
        };
        entries.push(Entry {
            title: format!("{kind} · {status}  {}", item["summary"].as_str()?),
            url: None,
            text: format!(
                "담당 {} · 기한 {due}",
                item["owner"].as_str().unwrap_or("미정")
            ),
            points: positions
                .iter()
                .map(|p| Point::parse(source, path, quote, p))
                .collect::<Option<Vec<_>>>()?,
        });
    }
    Some(Evidence {
        kind: "회의 기록",
        origin: path.to_owned(),
        at: None,
        entries,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn minutes_preserve_document_lines_and_never_open_media_or_notes_as_files() {
        let mut data = json!({
            "path":"회의.md","source_kind":"document","source_id":"a",
            "items":[{"source":"회의.md","source_id":"a","kind":"task","summary":"회신","quote":"할 일: 회신 | 기한: 내일",
                "due":"내일","due_absolute":"2026-12-13","confirmed":false,
                "positions":[{"line":3,"copy_location":"회의.md:3"}]}]
        });
        let report = parse(&data).unwrap();
        assert_eq!(report.entries[0].title, "할 일 · 미확정  회신");
        assert_eq!(
            report.entries[0].points[0].document,
            Some(("회의.md".into(), 3))
        );
        assert_eq!(report.entries[0].text, "담당 미정 · 기한 내일 (2026-12-13)");
        data["source_kind"] = json!("note");
        assert!(
            parse(&data).unwrap().entries[0].points[0]
                .document
                .is_none()
        );
        data["source_kind"] = json!("media");
        data["items"][0]["positions"] = json!([
            {"line":1,"segment":{"start_ms":1500,"end_ms":2600},"copy_location":"회의 · 1500ms"},
            {"line":2,"segment":{"start_ms":2400,"end_ms":3100},"copy_location":"회의 · 2400ms"}
        ]);
        let report = parse(&data).unwrap();
        let points = &report.entries[0].points;
        assert!(points[0].document.is_none());
        assert!(points[0].description.contains("00:00:01.500"));
        assert_eq!(points[1].location, "회의 · 2400ms");
        data["items"][0]["source_id"] = json!("other");
        assert!(parse(&data).is_none());
    }
}
