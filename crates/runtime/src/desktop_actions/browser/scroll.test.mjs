// Run the embedded WebDriver code against inert DOM doubles. This test has
// no network, real WebDriver, OS input or browser profile dependency.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { runInNewContext } from "node:vm";

const source = readFileSync(new URL("./scroll.js", import.meta.url), "utf8");
const site = "https://example.org/";
const marker = "demo_item";

function page() {
    const root = {};
    let writes = 0;
    let offset = 0;
    const attrs = { "data-dumbagent": marker, "data-dumbagent-scroll": "true" };
    const rect = { left: 2, top: 2, width: 130, height: 100, right: 132, bottom: 102 };
    const style = {
        overflowY: "auto", scrollSnapType: "none", scrollBehavior: "auto",
        opacity: "1", visibility: "visible", writingMode: "horizontal-tb",
    };
    const panel = {
        isConnected: true, localName: "div", parentElement: root,
        scrollHeight: 145, clientHeight: 100,
        closest: () => null, querySelector: () => null,
        contains: item => item === panel, getBoundingClientRect: () => rect,
        getAttribute: key => attrs[key],
        get scrollTop() { return offset; },
        set scrollTop(value) { offset = value; writes++; },
        get textContent() { throw new Error("text disclosure"); },
        get value() { throw new Error("input disclosure"); },
    };
    const document = {
        documentElement: root, URL: site, visibilityState: "visible", designMode: "off",
        hasFocus: () => true, elementFromPoint: () => panel, querySelectorAll: () => [panel],
    };
    panel.ownerDocument = document;
    const window = {};
    window.top = window;
    const context = {
        document, window, getComputedStyle: () => style,
        innerWidth: 1200, innerHeight: 900, devicePixelRatio: 1.25,
    };
    function run(expected = null, next = null) {
        context.args = [root, panel, site, marker, expected, next];
        return runInNewContext("(function(){\n" + source + "\n})(...args)", context);
    }
    return { run, panel, document, context, attrs, rect, style, writes: () => writes };
}

test("previews are inert and each application needs a matching offset", () => {
    const f = page();
    const preview = f.run();
    assert.equal(preview.top, 0);
    assert.equal(f.writes(), 0);
    assert.equal(f.run(preview, 40), true);
    assert.equal(f.run(preview, 40), false);
    assert.equal(f.run().top, 40);
    assert.equal(f.run(f.run(), 45), true);
    assert.equal(f.run(f.run(), 5), true);
    assert.equal(f.panel.scrollTop, 5);
    assert.equal(f.writes(), 3);
});

test("a moved, stale, ambiguous, concealed or sensitive panel cannot scroll", () => {
    for (const change of [
        f => f.document.hasFocus = () => false,
        f => f.document.URL = site + "another",
        f => f.document.documentElement = {},
        f => f.document.visibilityState = "hidden",
        f => f.document.querySelectorAll = () => [f.panel, f.panel],
        f => f.panel.isConnected = false,
        f => f.attrs["data-dumbagent"] = "demo_other",
        f => f.attrs["data-dumbagent-scroll"] = "false",
        f => f.panel.localName = "input",
        f => f.panel.isContentEditable = true,
        f => f.panel.querySelector = selector => selector.includes("input") ? {} : null,
        f => f.panel.closest = selector => selector.includes("form") ? {} : null,
        f => f.document.elementFromPoint = () => ({}),
        f => f.context.window.top = {},
        f => f.context.devicePixelRatio = 2,
        f => f.context.innerHeight = 800,
        f => f.rect.left++,
        f => f.panel.scrollHeight++,
        f => f.style.opacity = "0",
        f => f.style.scrollBehavior = "smooth",
        f => f.style.overflowY = "hidden",
        f => f.style.scrollSnapType = "y mandatory",
    ]) {
        const f = page();
        const preview = f.run();
        change(f);
        assert.ok(!f.run(preview, 40), change.toString());
        assert.equal(f.writes(), 0, change.toString());
    }
});

test("no empty, fractional, out-of-range or larger step", () => {
    const f = page();
    const before = f.run();
    for (const offset of [0, 0.5, -1, 41, 46, "40", null]) {
        assert.equal(f.run(before, offset), false);
    }
    assert.equal(f.writes(), 0);
});
