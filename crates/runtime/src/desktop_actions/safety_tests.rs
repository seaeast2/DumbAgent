//! No HWND lookups, COM initialization, hotkey registration or real input.
use super::*;
use serde_json::json;

const HANDLE: u64 = 90;
const ITEM: &str = "demo_list_item";

fn policy() -> Config {
    Config {
        desktop_actions: ActionPolicy {
            allowed_apps: vec![std::env::temp_dir().join("test-window.exe")],
            allowed_windows: vec![HANDLE],
            allowed_elements: vec![ITEM.into()],
            ..Default::default()
        },
        ..Default::default()
    }
}

fn item() -> Element {
    Element {
        id: ITEM.into(),
        runtime_id: vec![3, 10],
        bounds: [20, 20, 35, 36],
        role: 50007,
        focused: false,
        selected: false,
    }
}

fn action(name: &str) -> ToolCall {
    let (name, args) = match name {
        "window" => ("desktop_focus", json!({"window":HANDLE})),
        "scroll" => (
            "desktop_scroll",
            json!({"window":HANDLE,"direction":"down"}),
        ),
        _ => (
            "desktop_element",
            json!({"window":HANDLE,"element":ITEM,"action":name}),
        ),
    };
    ToolCall {
        name: name.into(),
        args,
    }
}

#[derive(Clone, Copy, Default)]
struct Display {
    replaced: bool,
    background: bool,
    scaled: bool,
    moved: bool,
}

impl Display {
    fn observe(self, cfg: &Config, call: &ToolCall) -> Result<Target> {
        resolve_with(
            cfg,
            call,
            |handle, foreground| {
                ensure!(
                    handle == HANDLE && !(foreground && self.background),
                    "window changed"
                );
                Ok(Window {
                    bounds: [0, 0, 600, 480],
                    dpi: if self.scaled { 144 } else { 96 },
                    handle,
                    pid: 80,
                    thread_id: 22,
                    // Even handle, title, PID and thread may all be reused.
                    created: if self.replaced { 999 } else { 1 },
                    executable: cfg.desktop_actions.allowed_apps[0].clone(),
                })
            },
            |_, id| {
                ensure!(id == ITEM, "wrong item");
                let mut node = item();
                if self.moved {
                    node.bounds[1] += 1;
                }
                Ok(node)
            },
        )
    }
}

fn proposal(cfg: &Config, name: &str) -> Result<Prepared> {
    let call = action(name);
    let target = Display::default().observe(cfg, &call)?;
    Ok(Prepared {
        preview: target.preview(),
        state: serde_json::to_value(target)?,
        call,
    })
}

#[test]
fn five_controlled_routes_recheck_identity_and_only_send_the_requested_actions() -> Result<()> {
    let cfg = policy();
    let cancel = CancellationToken::new();
    let stop = CancellationToken::new();
    let mut allowed = vec![];
    for name in ["window", "scroll", "observe", "focus", "select"] {
        let review = proposal(&cfg, name)?;
        let target = recheck(&cfg, &cfg, &review, &cancel, &stop, |c, t| {
            Display::default().observe(c, t)
        })?;
        match target {
            Target::Window { scroll: None, .. } => allowed.push("window"),
            Target::Window {
                scroll: Some(Direction::Down),
                ..
            } => allowed.push("scroll"),
            Target::Element { node, action, .. } => {
                assert_eq!(node.id, ITEM);
                assert_eq!(review.call.args["action"], json!(action));
                #[cfg(windows)]
                {
                    let mut after = item();
                    uia::issue(&node, &after, action, &cancel, &stop, || {
                        allowed.push(name);
                        Ok(())
                    })?;
                    if action != ElementAction::Observe {
                        after.focused = action == ElementAction::Focus;
                        after.selected = action == ElementAction::Select;
                        assert!(uia::confirm(&node, action, &stop, Some(after)).success);
                    }
                }
                #[cfg(not(windows))]
                if action != ElementAction::Observe {
                    allowed.push(name);
                }
            }
            _ => panic!("unexpected operation"),
        }
    }
    // A read-only inspection cannot dispatch any input.
    assert_eq!(allowed, ["window", "scroll", "focus", "select"]);
    assert!(!stop.is_cancelled());
    Ok(())
}

#[test]
fn changed_owner_foreground_dpi_policy_or_control_invalidates_review() -> Result<()> {
    let cfg = policy();
    let cancel = CancellationToken::new();
    let stop = CancellationToken::new();
    let mut revoked = cfg.clone();
    revoked.desktop_actions.allowed_elements.clear();
    let mut other = action("select");
    other.args["window"] = json!(HANDLE + 1);
    // A different window with an identical title is not on the allowlist.
    assert!(resolve_with(&cfg, &other, |_, _| unreachable!(), |_, _| unreachable!()).is_err());
    for name in ["select", "scroll"] {
        let review = proposal(&cfg, name)?;
        for display in [
            Display {
                replaced: true,
                ..Default::default()
            },
            Display {
                background: true,
                ..Default::default()
            },
            Display {
                scaled: true,
                ..Default::default()
            },
        ] {
            assert!(
                recheck(&cfg, &cfg, &review, &cancel, &stop, |c, t| display
                    .observe(c, t))
                .is_err()
            );
        }
        assert!(
            recheck(
                &cfg,
                &revoked,
                &review,
                &cancel,
                &stop,
                |_, _| unreachable!()
            )
            .is_err()
        );
    }
    let mut review = proposal(&cfg, "select")?;
    let moved = Display {
        moved: true,
        ..Default::default()
    };
    assert!(
        recheck(&cfg, &cfg, &review, &cancel, &stop, |c, t| moved
            .observe(c, t))
        .is_err()
    );
    review.call = action("focus");
    assert!(
        recheck(&cfg, &cfg, &review, &cancel, &stop, |c, t| {
            Display::default().observe(c, t)
        })
        .is_err()
    );
    Ok(())
}

#[test]
fn cancellation_before_or_during_reobservation_discards_pending_actions() -> Result<()> {
    let cfg = policy();
    let review = proposal(&cfg, "select")?;
    for emergency in [false, true] {
        let cancel = CancellationToken::new();
        let stop = CancellationToken::new();
        let token = if emergency { &stop } else { &cancel };
        let result = recheck(&cfg, &cfg, &review, &cancel, &stop, |c, t| {
            let seen = Display::default().observe(c, t)?;
            token.cancel();
            Ok(seen)
        });
        assert!(result.is_err());
        for _ in 0..5 {
            assert!(recheck(&cfg, &cfg, &review, &cancel, &stop, |_, _| unreachable!()).is_err());
        }
    }
    Ok(())
}

#[cfg(windows)]
#[test]
fn uia_uncertain_delivery_or_changed_receipt_blocks_every_followup() -> Result<()> {
    let cancel = CancellationToken::new();
    for failure in ["timeout", "closed", "changed", "unconfirmed"] {
        let stop = CancellationToken::new();
        let mut delivered = 0;
        let action = ElementAction::Select;
        let result = uia::issue(&item(), &item(), action, &cancel, &stop, || {
            delivered += 1;
            ensure!(failure != "timeout", "synthetic late result");
            Ok(())
        });
        if failure == "timeout" {
            assert!(result.is_err());
        } else {
            result?;
            let mut after = item();
            after.selected = failure != "unconfirmed";
            if failure == "changed" {
                after.runtime_id.push(42);
            }
            let receipt = (failure != "closed").then_some(after);
            assert!(!uia::confirm(&item(), action, &stop, receipt).success);
        }
        assert!(stop.is_cancelled());
        for _ in 0..5 {
            assert!(
                uia::issue(&item(), &item(), action, &cancel, &stop, || {
                    delivered += 1;
                    Ok(())
                })
                .is_err()
            );
        }
        assert_eq!(delivered, 1);
    }
    Ok(())
}
