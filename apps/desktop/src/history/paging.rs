//! The transcript renders one bounded slice of the chronological cache.
//! Keep the end of that slice fixed while reading. The cache can keep growing
//! with live events and gap recovery without scrolling the reader away.
use super::{PAGE, contiguous};
use agent_core::Event;
use std::ops::Range;

#[derive(Default)]
pub struct TranscriptPage {
    shown: Range<usize>,
    // Moving back through already loaded history must not make it unread.
    seen: usize,
    detail: Detail,
}

// The worker accepts one job at a time. Keep the abandoned state until Idle
// so a delayed failure cannot close a subsequently selected pane either.
#[derive(Default, PartialEq)]
enum Detail {
    #[default]
    Idle,
    Loading(u64),
    Abandoned,
}

impl TranscriptPage {
    pub fn request_detail(&mut self, seq: u64) {
        self.detail = Detail::Loading(seq);
    }

    pub fn wants_detail(&self, seq: u64) -> bool {
        self.detail == Detail::Loading(seq)
    }

    pub fn dismiss_detail(&mut self) {
        if matches!(self.detail, Detail::Loading(_)) {
            self.detail = Detail::Abandoned;
        }
    }

    pub fn abandoned_detail(&self) -> bool {
        self.detail == Detail::Abandoned
    }

    pub fn finish_detail(&mut self) {
        self.detail = Detail::Idle;
    }

    pub fn range(&self) -> Range<usize> {
        self.shown.clone()
    }

    pub fn at_latest(&self, len: usize) -> bool {
        self.shown.end == len
    }

    pub fn following(&self, len: usize) -> bool {
        // A fresh scroll handle reports zero offset before its first layout.
        // Do not let a concurrent append jump past the page just opened.
        self.at_latest(len) && self.seen == len
    }

    pub fn unseen(&self, len: usize) -> usize {
        len.saturating_sub(self.seen)
    }

    pub fn jump_label(&self, len: usize, question: bool) -> Option<String> {
        if question {
            Some("질문 보기".into())
        } else if self.unseen(len) > 0 {
            Some(format!("새 기록 {}", self.unseen(len)))
        } else if !self.at_latest(len) {
            Some("최신으로".into())
        } else {
            None
        }
    }

    pub fn read_to_end(&mut self) -> bool {
        if self.seen >= self.shown.end {
            return false;
        }
        self.seen = self.shown.end;
        true
    }

    pub fn latest(&mut self, len: usize) {
        self.dismiss_detail();
        self.shown = len.saturating_sub(PAGE)..len;
        self.seen = len;
    }

    pub fn appended(&mut self, len: usize, at_bottom: bool) {
        if at_bottom && self.shown.end.checked_add(1) == Some(len) {
            // Do not prepend previously read events to a short last page.
            self.shown = self.shown.start.max(len.saturating_sub(PAGE))..len;
            self.seen = len;
        }
    }

    pub fn older(&mut self) -> bool {
        let end = self.shown.start;
        if end == 0 {
            return false;
        }
        self.dismiss_detail();
        self.shown = end.saturating_sub(PAGE)..end;
        true
    }

    pub fn newer(&mut self, len: usize) -> bool {
        let start = self.shown.end;
        if start >= len {
            return false;
        }
        self.dismiss_detail();
        // Next opens the top of the new page. Only the page we just left
        // is known to have been traversed, even if this is the final page.
        self.read_to_end();
        self.shown = start..start.saturating_add(PAGE).min(len);
        true
    }

    /// Accept an older page only while its right neighbour is still displayed.
    /// A delayed response must not move someone who has gone back to the tail.
    pub fn prepend(
        &mut self,
        log: &mut Vec<Event>,
        session: &str,
        before: u64,
        mut events: Vec<Event>,
    ) -> bool {
        let expected = before.saturating_sub(1).min(PAGE as u64);
        if expected == 0
            || self.shown.start != 0
            || log
                .first()
                .is_none_or(|first| first.seq != before || first.session_id != session)
            || events.len() as u64 != expected
            || !contiguous(session, before - expected - 1, &events)
        {
            return false;
        }
        self.dismiss_detail();
        self.seen += events.len();
        self.shown = 0..events.len();
        events.append(log);
        *log = events;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use agent_core::EventData;

    fn records(first: u64, last: u64) -> Vec<Event> {
        (first..=last)
            .map(|seq| Event {
                schema_version: 1,
                session_id: "here".into(),
                turn_id: "turn".into(),
                seq,
                timestamp_ms: seq as i64,
                data: EventData::Note {
                    text: String::new(),
                },
            })
            .collect()
    }

    #[test]
    fn scrolling_up_freezes_the_page_across_live_and_replayed_events() {
        let mut page = TranscriptPage::default();
        page.latest(PAGE);
        page.appended(PAGE + 1, false);
        // A layout change may momentarily report bottom again. Stay put.
        for len in PAGE + 2..=10_000 {
            page.appended(len, true);
        }
        assert_eq!(page.range(), 0..100);
        assert_eq!(page.unseen(10_000), 9_900);
        for i in 1..100 {
            assert!(page.newer(10_000));
            assert_eq!(page.range(), i * PAGE..(i + 1) * PAGE);
            assert_eq!(page.unseen(10_000), 10_000 - i * PAGE);
            assert!(page.read_to_end());
            assert_eq!(page.unseen(10_000), 10_000 - (i + 1) * PAGE);
        }
        assert!(!page.newer(10_000));
        assert!(page.at_latest(10_000));
        assert!(page.older());
        assert_eq!(page.unseen(10_000), 0);
        page.appended(10_001, false);
        assert_eq!(page.unseen(10_001), 1);
        page.latest(10_001);
        assert_eq!(page.range(), 9_901..10_001);
        assert_eq!(page.unseen(10_001), 0);
    }

    #[test]
    fn repeated_earlier_pages_keep_exact_sequence_and_read_position() {
        let mut page = TranscriptPage::default();
        let mut log = records(9_904, 10_003);
        page.latest(log.len());
        for i in (1_u64..=99).rev() {
            let before = i * 100 + 4;
            assert!(page.prepend(&mut log, "here", before, records(before - 100, before - 1)));
            assert_eq!(log[page.range()][0].seq, before - 100);
            assert_eq!(page.range().len(), PAGE);
        }
        assert!(page.prepend(&mut log, "here", 4, records(1, 3)));
        assert_eq!(page.range(), 0..3);
        assert!(contiguous("here", 0, &log));
        assert_eq!(page.unseen(log.len()), 0);
        let mut next = 4;
        while page.newer(log.len()) {
            let rows = &log[page.range()];
            assert_eq!(rows[0].seq, next);
            assert!(rows.len() <= PAGE);
            next += rows.len() as u64;
        }
        assert_eq!(next, 10_004);
    }

    #[test]
    fn stale_partial_or_foreign_prepend_does_not_mutate_the_cache() {
        let mut page = TranscriptPage::default();
        let mut log = records(201, 300);
        page.latest(log.len());
        assert!(!page.prepend(&mut log, "here", 201, records(102, 200)));
        let mut foreign = records(101, 200);
        foreign[38].session_id = "elsewhere".into();
        assert!(!page.prepend(&mut log, "here", 201, foreign));
        log.extend(records(301, 318));
        page.latest(log.len());
        assert!(!page.prepend(&mut log, "here", 201, records(101, 200)));
        assert_eq!(log.len(), 118);
        assert_eq!(page.range(), 18..118);
        assert!(page.older());
        assert!(page.prepend(&mut log, "here", 201, records(101, 200)));
        assert!(!page.prepend(&mut log, "here", 201, records(101, 200)));
        assert_eq!(log[page.range()][0].seq, 101);
    }

    #[test]
    fn short_page_does_not_shift_on_append_or_lose_unread_count_on_prepend() {
        let mut page = TranscriptPage::default();
        let mut log = records(101, 200);
        page.latest(log.len());
        log.extend(records(201, 218));
        assert!(page.prepend(&mut log, "here", 101, records(1, 100)));
        assert_eq!(page.unseen(log.len()), 18);
        assert!(page.newer(log.len()));
        assert_eq!(page.unseen(log.len()), 18);
        assert!(page.newer(log.len()));
        assert_eq!(page.range(), 200..218);
        page.appended(219, true);
        assert_eq!(page.range(), 200..219);
        for len in 220..=10_000 {
            page.appended(len, true);
            assert!(page.range().len() <= PAGE);
        }
        assert_eq!(page.range(), 9_900..10_000);
        assert_eq!(page.unseen(10_000), 0);
    }

    #[test]
    fn entering_the_last_page_does_not_hide_new_records_or_a_live_question() {
        let mut page = TranscriptPage::default();
        page.latest(100);
        assert!(page.newer(230));
        assert_eq!(page.unseen(230), 130);
        assert!(page.newer(230));
        assert!(page.at_latest(230));
        assert!(!page.following(230));
        assert_eq!(page.jump_label(230, false).as_deref(), Some("새 기록 30"));
        assert_eq!(page.jump_label(230, true).as_deref(), Some("질문 보기"));
        assert!(page.read_to_end());
        assert!(!page.read_to_end());
        assert!(page.following(230));
        assert_eq!(page.jump_label(230, false), None);
        assert_eq!(page.jump_label(230, true).as_deref(), Some("질문 보기"));
        assert!(page.older());
        assert!(!page.following(230));
        assert_eq!(page.jump_label(230, false).as_deref(), Some("최신으로"));
        assert!(!page.read_to_end());
    }

    #[test]
    fn another_selection_or_page_change_invalidates_delayed_details() {
        let mut page = TranscriptPage::default();
        page.latest(200);
        page.request_detail(186);
        assert!(page.wants_detail(186));
        assert!(!page.wants_detail(185));
        page.dismiss_detail();
        assert!(!page.wants_detail(186));
        assert!(page.abandoned_detail());
        page.finish_detail();
        assert!(!page.abandoned_detail());
        page.request_detail(186);
        assert!(page.older());
        assert!(page.newer(200));
        assert!(!page.wants_detail(186));
        page.finish_detail();
        page.request_detail(186);
        page.latest(200);
        assert!(!page.wants_detail(186));
    }
}
