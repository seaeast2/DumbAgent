//! One reviewed, relative scroll inside an opt-in, controlled test container.
//! Never send OS input, a pointer location, arbitrary JS or a model selector.
use super::*;

pub(super) const SCRIPT: &str = include_str!("scroll.js");

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Geometry {
    rect: [f64; 4],
    viewport: [f64; 3],
    top: u32,
    limit: u32,
}

pub(super) struct Step {
    seen: Value,
    geometry: Geometry,
    next: u32,
}

impl Session {
    async fn container(&self, id: &str, seen: &Value, step: Option<&Step>) -> Result<Value> {
        let marker = segment(&seen[4])?;
        ensure!(seen[6] == "div", "허용된 시험 영역이 아닙니다.");
        let args = json!([
            {(ELEMENT): self.document}, {(ELEMENT): marker}, self.url, id,
            step.map(|s| &s.geometry), step.map(|s| s.next)
        ]);
        request(
            &self.client,
            &format!("{}/execute/sync", self.endpoint),
            Some(json!({"script":SCRIPT, "args":args})),
            Method::POST,
        )
        .await
    }

    async fn scroll_state(&self, id: &str) -> Result<(Value, Geometry)> {
        let seen = self.observe(id).await?;
        let state = self.container(id, &seen, None).await?;
        let geometry: Geometry = serde_json::from_value(state)
            .map_err(|_| anyhow::anyhow!("표시된 비민감 시험 영역만 허용합니다."))?;
        ensure!(
            geometry.limit > 0
                && geometry.top <= geometry.limit
                && geometry.rect[2..]
                    .iter()
                    .chain(&geometry.viewport)
                    .all(|&n| n > 0.),
            "시험 영역 상태 오류"
        );
        self.verify().await?;
        Ok((seen, geometry))
    }
}

impl Step {
    pub(super) async fn review(session: &Session, id: &str, direction: Direction) -> Result<Self> {
        let (seen, geometry) = session.scroll_state(id).await?;
        let next = match direction {
            Direction::Up => geometry.top.saturating_sub(40),
            Direction::Down => geometry.top.saturating_add(40).min(geometry.limit),
        };
        ensure!(next != geometry.top, "이미 해당 방향의 끝입니다.");
        Ok(Self {
            seen,
            geometry,
            next,
        })
    }

    pub(super) fn snapshot(&self) -> Value {
        json!([self.seen, self.geometry, self.next])
    }

    pub(super) fn preview(&self, url: &str, id: &str) -> String {
        let direction = if self.next < self.geometry.top {
            "위"
        } else {
            "아래"
        };
        format!(
            "전용 Firefox · {url}\n시험 영역 {id} 한 번 스크롤 · {direction}로 {}px ({} → {})\n승인 후 4초 안에 해당 창으로 돌아가세요. 사이트의 스크롤 동작이 발생할 수 있습니다.",
            self.next.abs_diff(self.geometry.top),
            self.geometry.top,
            self.next
        )
    }

    pub(super) async fn dispatch(
        mut self,
        session: &Session,
        id: &str,
        cancel: &CancellationToken,
        halted: &CancellationToken,
    ) -> Result<ToolResult> {
        ensure!(
            !cancel.is_cancelled() && !halted.is_cancelled(),
            "PC 조작 중지됨"
        );
        // Once handed to the transport, a lost reply or a dropped future can
        // mean the scroll already happened. Never send it twice or continue.
        let pending = halted.clone().drop_guard();
        let applied = session.container(id, &self.seen, Some(&self)).await?;
        ensure!(applied == true, "전경 또는 시험 영역 변경 · 조작 중지");
        self.geometry.top = self.next;
        let (seen, actual) = session.scroll_state(id).await?;
        ensure!(
            self.seen == seen
                && self.geometry == actual
                && !halted.is_cancelled()
                && !cancel.is_cancelled(),
            "시험 영역 결과 미확인 · 조작 중지"
        );
        let _ = pending.disarm();
        Ok(ToolResult::ok(format!(
            "시험 영역 {id} 한 번 스크롤 · 위치 {}px 확인",
            self.next
        )))
    }
}
