// Fixed WebDriver function body. No source, selectors, text or event handlers
// are supplied by the model. Only a controlled, explicitly marked test div
// is eligible. This is not an adapter for arbitrary or logged-in websites.
"use strict";
const [root, panel, url, marker, expected, next] = arguments;
if (window.top !== window || document.documentElement !== root ||
    document.URL !== url || document.visibilityState !== "visible" ||
    document.designMode !== "off" || !panel.isConnected ||
    panel.ownerDocument !== document || panel.localName !== "div" ||
    panel.getAttribute("data-dumbagent") !== marker ||
    panel.getAttribute("data-dumbagent-scroll") !== "true" ||
    panel.shadowRoot || panel.isContentEditable) return null;

const entries = document.querySelectorAll("[data-dumbagent]");
let count = 0;
for (const entry of entries) {
    if (entry.getAttribute("data-dumbagent") === marker) count++;
}
if (count !== 1) return null;

const controls = "input,textarea,select,button,a,form,label,iframe,object,embed,dialog,details,summary,[contenteditable],[role],[tabindex],[inert],[hidden],[aria-hidden]";
if (panel.closest(controls) || panel.querySelector(controls)) return null;
const style = getComputedStyle(panel);
if (!["scroll", "auto"].includes(style.overflowY) || style.scrollSnapType !== "none" ||
    style.scrollBehavior !== "auto" || style.visibility !== "visible" ||
    style.writingMode !== "horizontal-tb" || style.flexDirection === "column-reverse") return null;
for (let parent = panel; parent; parent = parent.parentElement) {
    if (getComputedStyle(parent).opacity !== "1") return null;
}
const rect = panel.getBoundingClientRect();
if (rect.left < 0 || rect.top < 0 || rect.right > innerWidth || rect.bottom > innerHeight ||
    rect.width <= 0 || rect.height <= 0 ||
    !panel.contains(document.elementFromPoint(rect.left + rect.width / 2, rect.top + rect.height / 2))) return null;
const state = {
    rect: [rect.left, rect.top, rect.width, rect.height],
    viewport: [innerWidth, innerHeight, devicePixelRatio],
    top: panel.scrollTop,
    limit: panel.scrollHeight - panel.clientHeight
};
if (expected === null) return state;
// Recheck the reviewed state and focus in the same task as the one write.
// A stale reference or mismatched geometry never falls back to coordinates.
if (!document.hasFocus() || state.top !== expected.top || state.limit !== expected.limit ||
    !state.rect.every((n, i) => n === expected.rect[i]) ||
    !state.viewport.every((n, i) => n === expected.viewport[i]) ||
    !Number.isInteger(next) || next < 0 || next > state.limit || next === state.top ||
    Math.abs(next - state.top) > 40) return false;
panel.scrollTop = next;
return document.hasFocus() && panel.scrollTop === next;
