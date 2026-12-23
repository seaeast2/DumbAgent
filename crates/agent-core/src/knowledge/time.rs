use chrono::{Datelike, Duration, NaiveDate};
use regex::Regex;
use std::sync::LazyLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Period(pub NaiveDate, pub NaiveDate);

impl Period {
    pub fn resolve(task: &str, today: NaiveDate) -> Option<Self> {
        static MONTH_WEEK: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"(\d{4})\s*년\s*(\d{1,2})\s*월\s*([1-5])\s*주차").unwrap()
        });
        let mut weeks = MONTH_WEEK.captures_iter(task);
        if let Some(m) = weeks.next() {
            if weeks.next().is_some() {
                return None;
            }
            let start = NaiveDate::from_ymd_opt(
                m[1].parse().ok()?,
                m[2].parse().ok()?,
                (m[3].parse::<u32>().ok()? - 1) * 7 + 1,
            )?;
            let end = (0..7)
                .rev()
                .map(|d| start + Duration::days(d))
                .find(|d| d.month() == start.month())?;
            return Some(Self(start, end));
        }
        let flat = task.replace(' ', "");
        let jan = today.with_ordinal(1)?;
        let month = today.with_day(1)?;
        let monday = today - Duration::days(today.weekday().num_days_from_monday().into());
        let yesterday = today.pred_opt()?;
        let mut periods = [
            ("올해", Self(jan, today)),
            ("금년", Self(jan, today)),
            (
                "작년",
                Self(jan.pred_opt()?.with_ordinal(1)?, jan.pred_opt()?),
            ),
            (
                "지난해",
                Self(jan.pred_opt()?.with_ordinal(1)?, jan.pred_opt()?),
            ),
            (
                "지난달",
                Self(month.pred_opt()?.with_day(1)?, month.pred_opt()?),
            ),
            ("이번달", Self(month, today)),
            (
                "지난주",
                Self(monday - Duration::days(7), monday.pred_opt()?),
            ),
            ("이번주", Self(monday, today)),
            ("어제", Self(yesterday, yesterday)),
            ("오늘", Self(today, today)),
        ]
        .into_iter()
        .filter(|(k, _)| flat.contains(k));
        if let Some((_, p)) = periods.next() {
            return periods.next().is_none().then_some(p);
        }
        static DATE: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"([0-9]{4})\s*년(?:\s*([0-9]{1,2})\s*월(?:\s*([0-9]{1,2})\s*일)?)?")
                .unwrap()
        });
        let mut dates = DATE.captures_iter(task);
        let date = dates.next()?;
        if dates.next().is_some() {
            return None;
        }
        let year = date[1].parse().ok()?;
        let month = date.get(2).map_or(Some(1), |m| m.as_str().parse().ok())?;
        let day = date.get(3).map_or(Some(1), |d| d.as_str().parse().ok())?;
        let start = NaiveDate::from_ymd_opt(year, month, day)?;
        let end = if date.get(3).is_some() {
            start
        } else {
            start
                .checked_add_months(chrono::Months::new(if date.get(2).is_some() {
                    1
                } else {
                    12
                }))?
                .pred_opt()?
        };
        Some(Self(start, end))
    }

    pub fn label(self) -> String {
        format!(
            "{} ~ {}",
            self.0.format("%Y년 %-m월 %-d일"),
            self.1.format("%Y년 %-m월 %-d일")
        )
    }

    // Keep explicitly supplied comparison years and titles intact. A model
    // inventing a different year must regenerate its topic before transmission.
    pub fn constrain(self, task: &str, query: &str) -> Option<String> {
        static YEAR: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"(?:^|[^\d])((?:19|20)\d{2})(?:\s*년|\b)").unwrap());
        let start = self.0.year().to_string();
        let end = self.1.year().to_string();
        if YEAR
            .captures_iter(query)
            .any(|c| c[1] != start && c[1] != end && !task.contains(&c[1]))
        {
            return None;
        }
        let date = if self.0 == self.1 {
            self.0.format("%Y년 %-m월 %-d일").to_string()
        } else if self.0.month() == self.1.month() && self.0.year() == self.1.year() {
            self.0.format("%Y년 %-m월").to_string()
        } else if start == end {
            format!("{start}년")
        } else {
            format!("{start}년 {end}년")
        };
        let flat = query.replace(' ', "");
        Some(if flat.contains(&date.replace(' ', "")) {
            query.to_owned()
        } else {
            format!("{date} {query}")
        })
    }
}

#[test]
fn calendar_boundaries() {
    let day = |y, m, d| NaiveDate::from_ymd_opt(y, m, d).unwrap();
    assert_eq!(
        Period::resolve("지난 달", day(2024, 3, 2)),
        Some(Period(day(2024, 2, 1), day(2024, 2, 29)))
    );
    assert_eq!(
        Period::resolve("어제", day(2026, 1, 1)).unwrap().0,
        day(2025, 12, 31)
    );
    assert_eq!(
        Period::resolve("2024년 2월", day(2026, 1, 1)).unwrap().1,
        day(2024, 2, 29)
    );
    assert!(Period::resolve("2023년 2월 29일", day(2026, 1, 1)).is_none());
    assert!(Period::resolve("최근", day(2026, 1, 1)).is_none());
    assert!(Period::resolve("작년과 올해", day(2026, 1, 1)).is_none());
    let p = Period::resolve("올해", day(2026, 12, 23)).unwrap();
    assert!(p.constrain("올해", "2024 년 공연 수익").is_none());
    assert_eq!(
        p.constrain("올해", "공연 수익").unwrap(),
        "2026년 공연 수익"
    );
    assert!(
        p.constrain("작품 2024 올해 수익", "작품 2024 수익")
            .is_some()
    );
    let instant = chrono::DateTime::parse_from_rfc3339("2025-12-31T17:00:00Z").unwrap();
    let local = instant.with_timezone(&chrono::FixedOffset::east_opt(9 * 3600).unwrap());
    assert_eq!(
        Period::resolve("올해", local.date_naive()).unwrap().0,
        day(2026, 1, 1)
    );
}

impl Period {
    // Interpret explicit calendar dates only. A missing year can be supplied
    // by the same passage's heading, never by a different source.
    pub fn matches(self, text: &str) -> Option<bool> {
        static DAY: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"(?:(\d{4})\s*년\s*)?(\d{1,2})\s*월\s*(\d{1,2})\s*일").unwrap()
        });
        let mut seen = false;
        for c in DAY.captures_iter(text) {
            let year = c.get(1).and_then(|v| v.as_str().parse().ok()).or_else(|| {
                (self.0.year() == self.1.year()
                    && text
                        .replace(' ', "")
                        .contains(&format!("{}년", self.0.year())))
                .then_some(self.0.year())
            });
            if let Some(year) = year
                && let Some(date) =
                    NaiveDate::from_ymd_opt(year, c[2].parse().ok()?, c[3].parse().ok()?)
            {
                if (self.0..=self.1).contains(&date) {
                    return Some(true);
                }
                seen = true;
            }
        }
        seen.then_some(false)
    }
}
