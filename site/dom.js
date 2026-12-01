// Small DOM and storage helpers shared by the page's scripts (#289).
"use strict";

const WamuxDom = (() => {
  function el(tag, props = {}, children = []) {
    const node = Object.assign(document.createElement(tag), props);
    for (const child of children) node.append(child);
    return node;
  }

  function remembered(key, fallback) {
    try {
      return localStorage.getItem(key) || fallback;
    } catch (_) {
      return fallback;
    }
  }

  function remember(key, value) {
    try {
      localStorage.setItem(key, value);
    } catch (_) {
      // Private windows refuse storage; the page works without it.
    }
  }

  const COPY_ICON = '<svg class="i-copy" viewBox="0 0 16 16" aria-hidden="true"><rect x="5" y="5" width="9" height="9" rx="1.5" fill="none" stroke="currentColor" stroke-width="1.4"/><path d="M11 3.5V3a1 1 0 0 0-1-1H3a1 1 0 0 0-1 1v7a1 1 0 0 0 1 1h.5" fill="none" stroke="currentColor" stroke-width="1.4"/></svg>'
    + '<svg class="i-done" viewBox="0 0 16 16" aria-hidden="true"><path d="M3 8.5l3 3 7-7" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/></svg>';

  /** A copy button that puts `textOf()` on the clipboard, or selects `fallback` when the clipboard is refused. */
  function copyButton(textOf, fallback) {
    const button = el("button", { type: "button", className: "icon-button copy", title: "Copy", innerHTML: COPY_ICON });
    button.setAttribute("aria-label", "Copy");
    button.addEventListener("click", () => {
      const done = () => {
        button.classList.add("done");
        setTimeout(() => button.classList.remove("done"), 1200);
      };
      navigator.clipboard.writeText(textOf()).then(done, () => getSelection().selectAllChildren(fallback()));
    });
    return button;
  }

  /** A code block with its copy button. */
  function codeBlock(code) {
    const text = el("code", { textContent: code });
    return el("div", { className: "code" }, [copyButton(() => code, () => text), el("pre", {}, [text])]);
  }

  return { el, remembered, remember, copyButton, codeBlock };
})();
