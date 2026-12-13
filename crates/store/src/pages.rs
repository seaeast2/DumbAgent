use super::*;
use serde_json::Value;

enum Page<'a> {
    After,
    Summary(&'a Path),
    Heads,
    Tail,
}

impl Store {
    pub fn history_page(&self, id: &str, after: u64, limit: usize) -> Result<Vec<Event>> {
        self.range(id, after, limit, Page::After)
    }
    /// Summary input is scoped before loading any event or artifact. The
    /// caller supplies the same canonical workspace used by acquire().
    pub fn summary_page(
        &self,
        id: &str,
        workspace: &Path,
        after: u64,
        limit: usize,
    ) -> Result<Vec<Event>> {
        self.range(id, after, limit, Page::Summary(workspace))
    }
    pub fn history_heads(&self, id: &str, before: Option<u64>, limit: usize) -> Result<Vec<Event>> {
        self.range(id, before.unwrap_or(i64::MAX as u64), limit, Page::Heads)
    }
    pub fn history_tail(&self, id: &str, limit: usize) -> Result<Vec<Event>> {
        self.range(id, i64::MAX as u64, limit, Page::Tail)
    }
    pub fn history_event(&self, id: &str, seq: u64) -> Result<Event> {
        validate(id)?;
        let db = self.db()?;
        let _guard = self.artifacts.lock(false)?;
        let body: String = db.query_row(
            "SELECT body FROM events WHERE session=?1 AND seq=?2",
            params![id, seq],
            |r| r.get(0),
        )?;
        self.artifacts.decode(&body)
    }

    // Paging tolerates a missing artifact. Exact reads and export remain strict.
    fn range(&self, id: &str, pivot: u64, limit: usize, view: Page<'_>) -> Result<Vec<Event>> {
        validate(id)?;
        ensure!(limit <= 1024, "이력 페이지 한도는 1024개입니다");
        let db = self.db()?;
        let _guard = self.artifacts.lock(false)?;
        let older = matches!(view, Page::Heads | Page::Tail);
        let heads = matches!(view, Page::Heads);
        if let Page::Summary(workspace) = view {
            let path = workspace.to_str().context("지원하지 않는 작업 경로")?;
            let allowed: bool = db.query_row(
                "SELECT EXISTS(SELECT 1 FROM sessions WHERE id=?1 AND workspace=?2)",
                params![id, path],
                |row| row.get(0),
            )?;
            ensure!(allowed, "다른 프로젝트의 세션입니다");
        }
        let mut q = db.prepare(if older {
            "SELECT body FROM events WHERE session=?1 AND seq<?2 ORDER BY seq DESC LIMIT ?3"
        } else {
            "SELECT body FROM events WHERE session=?1 AND seq>?2 ORDER BY seq LIMIT ?3"
        })?;
        let mut events = vec![];
        for row in q.query_map(params![id, pivot, limit], |r| r.get::<_, String>(0))? {
            let body = row?;
            #[cfg(test)]
            tests::ROWS.set(tests::ROWS.get() + 1);
            let mut v: Value = serde_json::from_str(&body)?;
            if v.get("artifact").is_some() {
                if !heads && let Ok(event) = self.artifacts.decode(&body) {
                    events.push(event);
                    continue;
                }
                let tag = if heads { "[deferred]" } else { "[missing]" };
                let label = v["artifact"]["summary"].as_str().unwrap_or("본문");
                let message = format!("{tag} {label}");
                v.as_object_mut().context("이벤트 형식")?.remove("artifact");
                v["type"] = "note".into();
                v["text"] = message.into();
            }
            let mut event: Event = serde_json::from_value(v)?;
            event.data = agent_core::durable(event.data);
            events.push(event);
        }
        #[cfg(test)]
        tests::record_statement(&q);
        if older {
            events.reverse();
        }
        Ok(events)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::StatementStatus;
    use std::cell::Cell;

    // All store calls here are synchronous. Use thread-local probes so concurrent
    // tests cannot contribute to the counts. Count rows before any filtering.
    thread_local! {
        pub(super) static ROWS: Cell<usize> = const { Cell::new(0) };
        static FULL_SCAN: Cell<i32> = const { Cell::new(0) };
        static VM_STEPS: Cell<i32> = const { Cell::new(0) };
    }

    pub(super) fn record_statement(q: &rusqlite::Statement<'_>) {
        FULL_SCAN.set(FULL_SCAN.get() + q.get_status(StatementStatus::FullscanStep));
        VM_STEPS.set(VM_STEPS.get() + q.get_status(StatementStatus::VmStep));
    }

    fn assert_page_cost(label: Option<&str>, expected_rows: usize, expected_reads: usize) {
        let rows = ROWS.take();
        let reads = artifacts::READ_ATTEMPTS.take();
        let full_scan = FULL_SCAN.take();
        let steps = VM_STEPS.take();
        if let Some(label) = label {
            eprintln!(
                "{label} · SQL rows={rows} · artifact reads={reads} · full scan steps={full_scan} · VM steps={steps}"
            );
        }
        assert_eq!((rows, reads), (expected_rows, expected_reads));
        assert_eq!(full_scan, 0);
        // Even scanning an index without a full table scan should not walk
        // 10,000 entries to obtain a small page. Allow room for planner changes.
        assert!((1..10_000).contains(&steps));
    }

    #[test]
    fn desktop_tail_defers_one_hundred_large_bodies_in_ten_thousand_events() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let db = Store::open(temp.path())?;
        let key = id();
        let _lease = db.acquire(&key, temp.path())?;
        db.append(
            &key,
            "a",
            EventData::TurnStarted {
                prompt: "장기 세션".into(),
                mode: agent_core::Mode::Chat,
                contract: None,
            },
        )?;
        // Construct the short prefix in one transaction. The 100 artifact
        // envelopes below use the production hashing and persistence path.
        let note = Event {
            session_id: key.clone(),
            turn_id: "a".into(),
            schema_version: 1,
            timestamp_ms: 1,
            seq: 2,
            data: EventData::Note {
                text: "short".into(),
            },
        };
        db.db()?.execute(
            "WITH RECURSIVE n(i) AS (VALUES(2) UNION ALL SELECT i+1 FROM n WHERE i < 9900)
             INSERT INTO events(session,seq,turn,body) SELECT ?1,i,'a',json_set(?2,'$.seq',i) FROM n",
             params![key,serde_json::to_string(&note)?])?;
        for i in 0..100 {
            db.append(
                &key,
                "a",
                EventData::Note {
                    text: format!("문서 {i} {}", "원문".repeat(3500)),
                },
            )?;
        }
        let count: usize = db.db()?.query_row(
            "SELECT count(*) FROM events WHERE session=?1",
            [&key],
            |r| r.get(0),
        )?;
        assert_eq!(count, 10_000);
        // Exclude fixture setup: acquire reads the tail and append verifies
        // the previous event, which can itself be an artifact.
        ROWS.take();
        FULL_SCAN.take();
        VM_STEPS.take();
        artifacts::READ_ATTEMPTS.take();
        let mut samples = Vec::new();
        for i in 0..40 {
            let started = std::time::Instant::now();
            let tail = db.history_heads(&key, None, 100)?;
            samples.push(started.elapsed());
            assert_page_cost(
                (i == 0).then_some("first desktop page / 10,000 events"),
                100,
                0,
            );
            assert_eq!(tail.len(), 100);
            assert!(tail.iter().enumerate().all(|(i,event)|event.seq==9901+i as u64 &&
                matches!(&event.data,EventData::Note{text} if text.starts_with("[deferred]") && text.len()<1024)));
        }
        samples.sort_unstable();
        eprintln!("SQLite heads only · n=40 · p95 {:?}", samples[37]);
        let previous = db.history_heads(&key, Some(9901), 100)?;
        assert_eq!((previous[0].seq, previous[99].seq), (9801, 9900));
        assert_page_cost(Some("older desktop page"), 100, 0);
        // Positive controls exercise actual reads through the same store.
        assert!(
            matches!(db.history_event(&key,10_000)?.data,EventData::Note{text} if text.starts_with("문서 99 ") && text.len()>16*1024)
        );
        let reads = artifacts::READ_ATTEMPTS.take();
        eprintln!("open single large event · artifact reads={reads}");
        assert_eq!(reads, 1);
        let recent = db.recent(&key, 32)?;
        assert_eq!((recent[0].seq, recent[31].seq), (9969, 10_000));
        assert_page_cost(Some("recent context (all large)"), 32, 32);
        Ok(())
    }

    #[test]
    fn summary_checks_the_project_before_reading_an_event_body() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let workspace = tempfile::tempdir()?;
        let correct = workspace.path().canonicalize()?;
        let other = temp.path().canonicalize()?;
        let db = Store::open(temp.path())?;
        let key = id();
        let _lease = db.acquire(&key, &correct)?;
        db.append(
            &key,
            "a",
            EventData::TurnStarted {
                prompt: "long private goal".repeat(2048),
                mode: agent_core::Mode::Chat,
                contract: None,
            },
        )?;
        ROWS.take();
        artifacts::READ_ATTEMPTS.take();
        assert!(db.summary_page(&key, &other, 0, 1).is_err());
        assert_eq!((ROWS.take(), artifacts::READ_ATTEMPTS.take()), (0, 0));
        assert_eq!(db.summary_page(&key, &correct, 0, 1)?.len(), 1);
        assert_eq!((ROWS.take(), artifacts::READ_ATTEMPTS.take()), (1, 1));
        Ok(())
    }

    #[test]
    fn bounded_history_skips_missing_artifacts() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let db = Store::open(tmp.path())?;
        let key = id();
        let lease = db.acquire(&key, tmp.path())?;
        db.append(
            &key,
            "a",
            EventData::TurnStarted {
                prompt: "hello".into(),
                mode: agent_core::Mode::Chat,
                contract: None,
            },
        )?;
        db.append(
            &key,
            "a",
            EventData::Note {
                text: "한글".repeat(4096),
            },
        )?;
        db.append(
            &key,
            "a",
            EventData::TurnEnded {
                status: Status::Success,
                message: "ok".into(),
                outcome: None,
            },
        )?;
        drop(lease);
        let head = db.history_heads(&key, Some(3), 1)?;
        assert!(matches!(&head[0].data,EventData::Note{text} if text.starts_with("[deferred]")));
        assert!(matches!(db.history_event(&key,2)?.data,EventData::Note{text} if text.len()>16384));
        let path = fs::read_dir(tmp.path().join("artifacts"))?
            .next()
            .unwrap()?
            .path();
        fs::remove_file(path)?;
        assert!(db.history_event(&key, 2).is_err());
        assert!(
            matches!(&db.history_page(&key,1,1)?[0].data,EventData::Note{text} if text.starts_with("[missing]"))
        );
        assert_eq!(db.history_tail(&key, 1)?[0].seq, 3);
        let _lease = db.acquire(&key, tmp.path())?;
        Ok(())
    }
}
