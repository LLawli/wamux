// Draws the Get started tab (#289): a platform switch, the language tabs and
// the numbered steps from guide.js, each code block with its copy button.
"use strict";

const WamuxGuideView = (() => {
  const G = WamuxGuide;
  const { el, codeBlock } = WamuxDom;
  const PLATFORM_KEY = "wamux-guide-platform";

  /** Termux on a phone, macOS on a Mac, Linux otherwise: the likeliest install for this browser. */
  function guessPlatform(userAgent) {
    if (/Android/i.test(userAgent)) return "termux";
    return /Macintosh|Mac OS X/i.test(userAgent) ? "macos" : "linux";
  }

  function choice(label, id, selected, onPick) {
    const button = el("button", { type: "button", textContent: label, role: "tab" });
    button.setAttribute("aria-selected", String(selected));
    button.classList.toggle("active", selected);
    button.addEventListener("click", () => onPick(id));
    return button;
  }

  function stepItem(step, number) {
    const head = el("h2", {}, [el("span", { className: "n", textContent: String(number) }), step.title]);
    const blocks = step.blocks.map((b) => el("figure", {}, [
      ...(b.caption ? [el("figcaption", { textContent: b.caption })] : []), codeBlock(b.code)]));
    return el("li", { className: "step", id: `step-${step.id}` }, [head, el("p", { textContent: step.text }), ...blocks]);
  }

  /**
   * Fills the controls and the steps. `pick` is {platform, lang, langs, onPlatform, onLang}:
   * the page owns the state (the language is shared with the builder).
   */
  function render(index, pick) {
    const platforms = G.PLATFORMS.map((p) => choice(p.label, p.id, p.id === pick.platform, pick.onPlatform));
    const steps = G.guideOf(index, pick.platform, pick.lang).map((s, i) => stepItem(s, i + 1));
    return { platforms, steps };
  }

  return { render, guessPlatform, PLATFORM_KEY, choice };
})();
