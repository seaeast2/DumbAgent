//! Switch only between completed turns. Stop the current handle first, so
//! an approval, in-flight action or token allowance never crosses the switch.
use super::{Client, EventData, Result, ensure, untrusted};
use dumbagent_runtime::{RunnerConfig, Runtime};

fn selection(startup: &RunnerConfig, name: &str) -> Result<RunnerConfig> {
    if name == "default" {
        return Ok(startup.clone());
    }
    ensure!(
        matches!(name, "chat" | "search" | "edit" | "media") && startup.profiles.contains_key(name),
        "등록되지 않은 프로필입니다. /profile 명령으로 목록을 확인하세요."
    );
    let mut config = startup.clone();
    config.llama_cpp = false;
    config.model = None;
    config.endpoint = None;
    let mut picked = config.for_task(name);
    // Do not silently select a second profile based on the next turn's mode.
    picked.profiles.clear();
    Ok(picked)
}

impl Client {
    pub(super) fn list_profiles(&self) {
        eprintln!("default · 시작 설정으로 복귀");
        for name in ["chat", "search", "edit", "media"] {
            if let Ok(cfg) = selection(&self.startup, name) {
                eprintln!(
                    "{name} · {}",
                    untrusted(cfg.model.as_deref().unwrap_or("서버 기본 모델"))
                );
            }
        }
    }

    pub(super) fn defer_switch(&mut self, line: &str) -> bool {
        let Some(name) = line.trim().strip_prefix("/profile ") else {
            return false;
        };
        eprintln!("현재 턴과 미결 승인을 취소합니다. 완료된 변경은 유지됩니다.");
        self.pending_profile = Some(name.trim().into());
        true
    }

    pub(super) async fn choose_profile(&mut self, name: &str) -> Result<()> {
        let runner = selection(&self.startup, name)?;
        let model = runner.model.as_deref().unwrap_or("설정 기본값");
        let target = match &runner.endpoint {
            Some(url) => format!(
                "기존 서버 연결 {} · 서버를 재시작하지 않습니다.",
                agent_core::redact(url)
            ),
            None if runner.llama_cpp => format!(
                "llama.cpp · {} · {}",
                runner.llama_server.display(),
                runner.llama_gguf.display()
            ),
            None => format!(
                "로컬 재시작 · {} · {} · 가중치를 다시 읽어 수십 초 이상 걸릴 수 있습니다.",
                runner.exe.display(),
                runner.config.display()
            ),
        };
        let mut cfg = self.rt.config.clone();
        eprintln!(
            "{} → {} · {}\n다음 턴 한도 {} 토큰 · 도구 {}회 · {}초",
            untrusted(
                &self
                    .rt
                    .model_info()
                    .map(|m| m.id)
                    .unwrap_or_else(|| "미연결".into())
            ),
            untrusted(model),
            untrusted(&target),
            cfg.max_tokens,
            cfg.max_tools,
            cfg.timeout_secs
        );
        if let Some(session) = &self.session {
            let last = self.rt.history_tail(session, 1)?;
            let Some(EventData::TurnEnded {
                outcome, status, ..
            }) = last.first().map(|e| &e.data)
            else {
                anyhow::bail!("이전 턴의 종료 여부가 불분명합니다. 재개 후 다시 확인하세요.");
            };
            eprintln!("직전 턴 {status:?} · 과거 결과는 참고용입니다.");
            if let Some(o) = outcome {
                eprintln!(
                    "변경 {}개 · 검사 {}회 · 미확인 {}",
                    o.changed.len(),
                    o.checks.len(),
                    untrusted(&o.outstanding.join(", "))
                );
            }
        }
        eprintln!(
            "앱이 시작한 러너와 시험 브라우저를 닫습니다. PC 조작은 다시 시작하기 전까지 해제됩니다."
        );
        if !self
            .line("기존 근거와 새 한도를 확인하고 전환하시겠습니까? [y/N] ")
            .await?
            .is_some_and(|s| s.trim().eq_ignore_ascii_case("y"))
        {
            return Ok(());
        }
        cfg.runner = runner;
        let new = Runtime::open(cfg)?;
        self.rt.shutdown().await;
        self.rt = new;
        self.allow_change = None;
        eprintln!("전환 완료 · 다음 요청 시 연결합니다. 자동 재실행은 없습니다.");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn explicit_profile_never_inherits_another_endpoint() {
        let mut base = RunnerConfig {
            model: Some("attached".into()),
            endpoint: Some("http://127.0.0.1:1234".into()),
            ..Default::default()
        };
        base.profiles.entry("edit".into()).or_default().model = Some("local-large".into());
        let cfg = selection(&base, "edit").unwrap();
        assert!(cfg.endpoint.is_none() && cfg.profiles.is_empty());
        assert_eq!(cfg.model.as_deref(), Some("local-large"));
        assert_eq!(selection(&base, "default").unwrap().endpoint, base.endpoint);
        assert!(selection(&base, "external").is_err());
    }
}
