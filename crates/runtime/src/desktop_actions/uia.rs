//! UI Automation for one exact allowlisted test element. Never call Name,
//! Value, Text, Invoke, SendInput, screenshot or clipboard APIs.
use super::*;
use windows::Win32::{
    Foundation::HWND,
    System::{
        Com::{
            CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
            CoUninitialize, SAFEARRAY,
        },
        Ole::{
            SafeArrayDestroy, SafeArrayGetDim, SafeArrayGetElement, SafeArrayGetLBound,
            SafeArrayGetUBound, SafeArrayGetVartype,
        },
        Variant::{VARIANT, VT_I4},
    },
    UI::Accessibility::*,
};

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: this object is constructed only after CoInitializeEx succeeds
        // and cannot leave the synchronous callback thread.
        unsafe {
            CoUninitialize();
        }
    }
}

struct Id(*mut SAFEARRAY);
impl Drop for Id {
    fn drop(&mut self) {
        // SAFETY: GetRuntimeId transfers a SAFEARRAY to this caller.
        unsafe {
            let _ = SafeArrayDestroy(self.0);
        }
    }
}

fn runtime_id(control: &IUIAutomationElement) -> Result<Vec<i32>> {
    // SAFETY: validate both the element type and array shape before reading.
    unsafe {
        let raw = control.GetRuntimeId()?;
        ensure!(!raw.is_null(), "요소 ID 없음");
        let array = Id(raw);
        ensure!(
            SafeArrayGetDim(array.0) == 1 && SafeArrayGetVartype(array.0)? == VT_I4,
            "요소 ID 형식 오류"
        );
        let start = SafeArrayGetLBound(array.0, 1)?;
        let end = SafeArrayGetUBound(array.0, 1)?;
        ensure!(
            (0..64).contains(&(i64::from(end) - i64::from(start))),
            "요소 ID 범위 오류"
        );
        let mut data = Vec::new();
        for index in start..=end {
            let mut number = 0i32;
            SafeArrayGetElement(array.0, &index, (&mut number as *mut i32).cast())?;
            data.push(number);
        }
        Ok(data)
    }
}

fn visit<T>(
    owner: &Window,
    id: &str,
    f: impl FnOnce(&IUIAutomationElement, &IUIAutomationSelectionItemPattern, Element) -> Result<T>,
) -> Result<T> {
    // SAFETY: all COM interfaces and arrays live on this worker thread only.
    // Scope is one verified HWND and an exact AutomationId under it.
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        let _com = Apartment;
        let api: IUIAutomation2 = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)?;
        api.SetConnectionTimeout(3000)?;
        api.SetTransactionTimeout(3000)?;
        let root = api
            .ElementFromHandle(HWND(owner.handle as *mut _))
            .context("UIA root")?;
        ensure!(
            root.CurrentProcessId()? as u32 == owner.pid,
            "창 소유자가 변경되었습니다."
        );
        let filter = api.CreatePropertyCondition(UIA_AutomationIdPropertyId, &VARIANT::from(id))?;
        let matches = root
            .FindAll(TreeScope_Descendants, &filter)
            .context("UIA element lookup")?;
        ensure!(matches.Length()? == 1, "시험 항목이 없거나 중복됩니다.");
        let item = matches.GetElement(0)?;
        let role = item.CurrentControlType()?;
        ensure!(
            item.CurrentProcessId()? as u32 == owner.pid
                && item.CurrentAutomationId()? == id
                && !item.CurrentIsPassword()?.as_bool()
                && !item.CurrentIsOffscreen()?.as_bool()
                && item.CurrentIsEnabled()?.as_bool()
                && item.CurrentIsKeyboardFocusable()?.as_bool()
                && [
                    UIA_ListItemControlTypeId,
                    UIA_TreeItemControlTypeId,
                    UIA_TabItemControlTypeId
                ]
                .contains(&role),
            "선택 가능한 비민감 시험 목록 항목만 허용합니다."
        );
        let rect = item.CurrentBoundingRectangle()?;
        let [left, top, right, bottom] = owner.bounds;
        ensure!(
            rect.right > rect.left
                && rect.bottom > rect.top
                && rect.left >= left
                && rect.top >= top
                && rect.right <= right
                && rect.bottom <= bottom,
            "항목이 창 범위를 벗어났습니다."
        );
        let pattern: IUIAutomationSelectionItemPattern = item
            .GetCurrentPatternAs(UIA_SelectionItemPatternId)
            .context("UIA selection pattern")?;
        let snapshot = Element {
            id: id.to_owned(),
            role: role.0,
            runtime_id: runtime_id(&item).context("UIA element identity")?,
            bounds: [rect.left, rect.top, rect.right, rect.bottom],
            focused: item.CurrentHasKeyboardFocus()?.as_bool(),
            selected: pattern.CurrentIsSelected()?.as_bool(),
        };
        ensure!(
            platform::window(owner.handle, false)? == *owner,
            "대상 창이 변경되었습니다."
        );
        f(&item, &pattern, snapshot)
    }
}

pub(super) fn inspect(owner: &Window, id: &str) -> Result<Element> {
    let observed = visit(owner, id, |_, _, node| Ok(node));
    // Production logs must not expose untrusted COM error descriptions.
    #[cfg(not(test))]
    let observed =
        observed.map_err(|_| anyhow::anyhow!("시험 요소를 안전하게 확인할 수 없습니다."));
    observed
}

pub(super) fn issue(
    reviewed: &Element,
    current: &Element,
    action: ElementAction,
    cancel: &CancellationToken,
    stop: &CancellationToken,
    send: impl FnOnce() -> Result<()>,
) -> Result<()> {
    ensure!(reviewed == current, "승인한 요소가 변경되었습니다.");
    ensure!(
        !cancel.is_cancelled() && !stop.is_cancelled(),
        "PC 조작 중지됨"
    );
    if action == ElementAction::Observe {
        return Ok(());
    }
    // A provider can time out after accepting the operation. Never let the
    // next request retry an input whose result is unknown.
    send().inspect_err(|_| stop.cancel())
}

pub(super) fn perform(
    owner: &Window,
    node: &Element,
    action: ElementAction,
    cancel: &CancellationToken,
    stop: &CancellationToken,
) -> Result<ToolResult> {
    visit(owner, &node.id, |item, selection, current| {
        ensure!(
            platform::window(owner.handle, action == ElementAction::Select)? == *owner,
            "승인한 요소가 변경되었습니다."
        );
        issue(node, &current, action, cancel, stop, || {
            // SAFETY: use the verified local pattern, no coordinates or fallback.
            unsafe {
                match action {
                    ElementAction::Focus => item.SetFocus()?,
                    ElementAction::Select => selection.Select()?,
                    ElementAction::Observe => unreachable!(),
                }
            }
            Ok(())
        })
    })
    .map_err(|_| anyhow::anyhow!("요소 요청을 확인할 수 없습니다. 추가 입력을 중단하세요."))?;
    if action == ElementAction::Observe {
        return Ok(ToolResult::ok(format!(
            "시험 항목 {} · 표시됨 · 포커스 {} · 선택 {}",
            node.id, node.focused, node.selected
        )));
    }
    let after = platform::window(owner.handle, true)
        .ok()
        .filter(|after| after == owner)
        .and_then(|_| inspect(owner, &node.id).ok());
    Ok(confirm(node, action, stop, after))
}

pub(super) fn confirm(
    node: &Element,
    action: ElementAction,
    stop: &CancellationToken,
    after: Option<Element>,
) -> ToolResult {
    let confirmed = after.is_some_and(|after| {
        after.id == node.id
            && after.runtime_id == node.runtime_id
            && after.bounds == node.bounds
            && after.role == node.role
            && if action == ElementAction::Focus {
                after.focused
            } else {
                after.selected
            }
    });
    if !confirmed {
        stop.cancel();
    }
    ToolResult {
        success: confirmed,
        output: if confirmed {
            "요소 상태 변경 확인"
        } else {
            "요청 전달 후 상태 불명 · 추가 PC 입력 차단"
        }
        .into(),
        ..ToolResult::default()
    }
}
