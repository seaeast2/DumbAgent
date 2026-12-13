//! A session can commit before the worker records its outcome. Bind each
//! occurrence to a fresh session before dispatch, and reconcile its first
//! turn only. No approval or scheduled request is ever replayed here.
use super::*;
use agent_core::{Agent, AgentHandle};

impl Scheduler {
    pub(super) fn start_claimed_turn(
        &self,
        run: &mut Job,
        agent: Agent,
        stop: &CancellationToken,
    ) -> Result<Option<AgentHandle>> {
        let _guard = self.lock("state.lock")?;
        if stop.is_cancelled() || self.controls()?.0 {
            return Ok(None);
        }
        let current = self
            .read()?
            .into_iter()
            .find(|j| j.id == run.id && j.runs == run.runs && j.occurrence == run.occurrence)
            .context("예약 회차 불일치")?;
        if current.state == State::Cancelled {
            return Ok(None);
        }
        ensure!(
            current.state == State::Running
                && current.session_id.is_none()
                && current.occurrence.as_ref() == Some(&current.occurrence_key())
                && current.workspace == agent.workspace
                && current.prompt == run.prompt,
            "이미 시작했거나 변경된 예약 회차입니다"
        );
        // Do not expose a caller-selected session to a background task.
        // The original claim and its log entry must remain unique.
        let session = agent_core::id();
        let rows = self.db()?.execute(
            "INSERT INTO pending_turns(occurrence,session)
             SELECT id,?2 FROM claims WHERE id=?1",
            params![current.occurrence, session],
        )?;
        ensure!(rows == 1, "실행 회차를 확인할 수 없습니다");
        if stop.is_cancelled() {
            return Ok(None);
        }
        let handle = agent.start(Some(session), run.prompt.clone(), Mode::ReadOnly)?;
        run.session_id = Some(handle.session_id.clone());
        Ok(Some(handle))
    }

    pub(super) fn committed_turn(&self, job: &mut Job) -> Result<(State, &'static str)> {
        let occurrence = job.occurrence_key();
        ensure!(job.occurrence.as_ref() == Some(&occurrence));
        let session: String = self.db()?.query_row(
            "SELECT p.session FROM pending_turns p JOIN claims c ON c.id=p.occurrence WHERE c.id=?1",
            [&occurrence],
            |row| row.get(0)
        )?;
        let store = dumbagent_store::Store::open(&self.config.data_dir)?;
        let EventData::TurnStarted {
            prompt: expected, ..
        } = agent_core::durable(EventData::TurnStarted {
            prompt: job.prompt.clone(),
            mode: Mode::ReadOnly,
            contract: None,
        })
        else {
            unreachable!()
        };
        let mut turn = None;
        let mut seq = 0;
        let mut waiting = false;
        loop {
            let page = store.summary_page(&session, &job.workspace, seq, 32)?;
            ensure!(!page.is_empty(), "종료 기록이 없습니다");
            for event in page {
                ensure!(event.seq == seq + 1 && event.session_id == session);
                seq = event.seq;
                if seq == 1 {
                    ensure!(
                        matches!(event.data,EventData::TurnStarted {mode:Mode::ReadOnly,prompt,..} if prompt == expected)
                    );
                    turn = Some(event.turn_id);
                    job.session_id = Some(session.clone());
                    continue;
                }
                ensure!(turn.as_ref() == Some(&event.turn_id));
                match event.data {
                    EventData::Note { text } if text.starts_with("[missing]") => {
                        anyhow::bail!("회차의 원본 기록이 없습니다")
                    }
                    EventData::TurnStarted { .. }
                    | EventData::UserInput { .. }
                    | EventData::ApprovalResolved { .. } => {
                        anyhow::bail!("예상하지 않은 사용자 개입")
                    }
                    EventData::ApprovalRequested { .. } | EventData::QuestionAsked { .. } => {
                        waiting = true
                    }
                    EventData::TurnEnded {
                        status, outcome, ..
                    } => {
                        ensure!(!outcome.is_some_and(|o| o.state == "unknown"));
                        return match status {
                            Status::Success if !waiting => {
                                // Saved answers can be redacted. Never compare
                                // a placeholder with the next live answer.
                                job.answer_hash = None;
                                Ok((State::Completed, "저장된 회차 대조 · 조회 완료"))
                            }
                            Status::Denied | Status::Cancelled
                                if waiting || status == Status::Denied =>
                            {
                                Ok((
                                    State::Waiting,
                                    "저장된 회차 대조 · 사용자 입력 또는 승인 필요",
                                ))
                            }
                            Status::Failed | Status::Limit => {
                                Ok((State::Failed, "저장된 회차 대조 · 실행 실패"))
                            }
                            _ => anyhow::bail!("회차 결과 불명"),
                        };
                    }
                    _ => {}
                }
            }
        }
    }
}
