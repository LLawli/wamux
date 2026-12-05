// The page (#280, #289): two tabs over schema.json. "Get started" is the guide
// (guide.js); "Builder" picks an RPC, builds its request as a form (form.js)
// and renders the snippet of the chosen language. Everything that turns a
// request into code lives in snippets.js, languages.js and rust.js.
"use strict";

(() => {
  const S = WamuxSnippets;
  const F = WamuxForm;
  const { el, remembered, remember, copyButton } = WamuxDom;
  const LANGS = [["grpcurl", "grpcurl"], ["python", "Python"], ["go", "Go"], ["rust", "Rust"], ["js", "JS"]];
  const STORE_KEY = "wamux-snippets-lang";
  const DEFAULT_SOCKET = "/run/wamux.sock";
  const $ = (id) => document.getElementById(id);
  const state = { index: null, service: null, method: null, lang: "grpcurl", form: null, call: null, view: "guide",
    platform: "linux" };

  // ---- tabs: the views and the languages -----------------------------------------

  function setView(view) {
    state.view = view;
    for (const tab of $("views").children) {
      const on = tab.dataset.view === view;
      tab.classList.toggle("active", on);
      tab.setAttribute("aria-selected", String(on));
    }
    $("guide-view").hidden = view !== "guide";
    $("builder-view").hidden = view !== "builder";
    if (view === "guide") renderGuide();
    else renderBuilder();
    writeHash();
  }

  function langTabs(onPick) {
    return LANGS.map(([lang, label]) => {
      const tab = el("button", { type: "button", textContent: label, role: "tab" });
      tab.dataset.lang = lang;
      tab.addEventListener("click", () => onPick(lang));
      return tab;
    });
  }

  function markLang(container) {
    for (const tab of container.children) {
      const on = tab.dataset.lang === state.lang;
      tab.classList.toggle("active", on);
      tab.setAttribute("aria-selected", String(on));
    }
  }

  function chooseLang(lang) {
    state.lang = lang;
    remember(STORE_KEY, lang);
    markLang($("tabs"));
    markLang($("guide-langs"));
    if (state.view === "guide") renderGuide();
    else renderSnippet();
    writeHash();
  }

  // ---- the guide --------------------------------------------------------------------

  function choosePlatform(platform) {
    state.platform = platform;
    remember(WamuxGuideView.PLATFORM_KEY, platform);
    renderGuide();
    writeHash();
  }

  function renderGuide() {
    const { platforms, steps } = WamuxGuideView.render(state.index, {
      platform: state.platform, lang: state.lang, onPlatform: choosePlatform,
    });
    $("platforms").replaceChildren(...platforms);
    $("guide-steps").replaceChildren(...steps);
  }

  // ---- builder: selection ------------------------------------------------------------

  function streamMark(method) {
    const marks = { client: " ⇉", server: " ⇇", bidi: " ⇄", unary: "" };
    return marks[S.shapeOf(method)];
  }

  function fillServices() {
    const options = state.index.services.map((s) => el("option", { value: s.name, textContent: s.name }));
    $("service").replaceChildren(...options);
  }

  function fillMethods() {
    const options = state.service.methods.map((m) => el("option", { value: m.name, textContent: m.name + streamMark(m) }));
    $("method").replaceChildren(...options);
    $("method").value = state.method.name;
  }

  function select(serviceName, methodName) {
    const service = state.index.services.find((s) => s.name === serviceName) || state.index.services[0];
    state.service = service;
    state.method = service.methods.find((m) => m.name === methodName) || service.methods[0];
    $("service").value = service.name;
    fillMethods();
    renderSignature();
    state.form = F.formOf(state.index, state.method.inputType);
    renderForm();
    refresh();
  }

  function renderSignature() {
    const m = state.method;
    const short = (name) => name.split(".").pop();
    const input = `${m.clientStreaming ? "stream " : ""}${short(m.inputType)}`;
    const output = `${m.serverStreaming ? "stream " : ""}${short(m.outputType)}`;
    $("signature").textContent = `rpc ${m.name}(${input}) returns (${output})`;
    $("signature").title = m.comment || "";
  }

  // ---- builder: the form, the request, the snippet ----------------------------------

  /** The message the form edits: a streamed chunk's header, else the request. */
  function formScope() {
    const parts = state.method.clientStreaming ? S.streamPartsOf(state.index, state.method.inputType) : null;
    if (!parts) return { path: [], message: S.messageOf(state.index, state.method.inputType) };
    return { path: [parts.header.jsonName], message: S.messageOf(state.index, parts.header.typeName) };
  }

  function renderForm() {
    const scope = formScope();
    const prefix = scope.path.length ? `${scope.path.join(".")} · ` : "";
    $("form-title").textContent = `${prefix}${scope.message.name}`;
    WamuxFormView.render($("form"), state.form, scope.message, scope.path, onFormChange);
  }

  function onFormChange(structural) {
    if (structural) renderForm();
    refresh();
  }

  function socketPath() {
    return $("socket").value.trim() || DEFAULT_SOCKET;
  }

  function refresh() {
    const request = F.requestOf(state.form);
    let problem = "";
    try {
      state.call = S.callOf(state.index, state.service, state.method, request, socketPath());
    } catch (error) {
      problem = error.message;
    }
    $("request").textContent = JSON.stringify(request, null, 2);
    $("status").textContent = problem;
    $("snippet-pane").classList.toggle("stale", Boolean(problem));
    renderSnippet();
    writeHash();
  }

  function renderSnippet() {
    if (!state.call) return;
    $("snippet").textContent = S.generate(state.lang, state.call);
    $("stubs").textContent = S.STUBS[state.lang](state.call);
    markLang($("tabs"));
  }

  function renderBuilder() {
    if (!state.form) select(state.service ? state.service.name : null, state.method ? state.method.name : null);
    else renderSnippet();
  }

  // ---- location, wiring --------------------------------------------------------------

  function writeHash() {
    const hash = state.view === "guide"
      ? `#guide/${state.platform}/${state.lang}`
      : `#${state.service.name}/${state.method.name}/${state.lang}`;
    if (location.hash !== hash) history.replaceState(null, "", hash);
  }

  function readHash() {
    const [first, second, third] = decodeURIComponent(location.hash.slice(1)).split("/");
    if (!first || first === "guide") return { view: "guide", platform: second, lang: third };
    return { view: "builder", service: first, method: second, lang: third };
  }

  function debounce(fn, ms) {
    let timer = 0;
    return () => {
      clearTimeout(timer);
      timer = setTimeout(fn, ms);
    };
  }

  function wire() {
    for (const tab of $("views").children) tab.addEventListener("click", () => setView(tab.dataset.view));
    $("service").addEventListener("change", () => select($("service").value, null));
    $("method").addEventListener("change", () => select(state.service.name, $("method").value));
    $("socket").addEventListener("input", debounce(refresh, 150));
    $("reset").addEventListener("click", () => select(state.service.name, state.method.name));
    $("copy-request").replaceWith(copyButton(() => $("request").textContent, () => $("request")));
    $("copy").addEventListener("click", () => copyText($("copy"), "snippet"));
    $("copy-stubs").addEventListener("click", () => copyText($("copy-stubs"), "stubs"));
  }

  function copyText(button, source) {
    const done = () => {
      button.classList.add("done");
      setTimeout(() => button.classList.remove("done"), 1200);
    };
    navigator.clipboard.writeText($(source).textContent).then(done, () => getSelection().selectAllChildren($(source)));
  }

  /** Selects the RPC a hash names; the form is kept when it is already the one shown. */
  function showMethod(serviceName, methodName) {
    const same = state.form && state.service.name === serviceName && state.method.name === methodName;
    if (!same) select(serviceName, methodName);
  }

  // Back/forward and an edited hash: read it again and show what it names.
  function applyHash() {
    const wanted = readHash();
    if (known(wanted.lang)) state.lang = wanted.lang;
    const platforms = WamuxGuide.PLATFORMS.map((p) => p.id);
    if (platforms.includes(wanted.platform)) state.platform = wanted.platform;
    if (wanted.view === "builder") showMethod(wanted.service, wanted.method);
    markLang($("tabs"));
    markLang($("guide-langs"));
    setView(wanted.view);
  }

  const known = (lang) => LANGS.some(([l]) => l === lang);

  async function start() {
    try {
      const response = await fetch("schema.json");
      state.index = S.indexSchema(await response.json());
    } catch (error) {
      $("status").textContent = `schema.json did not load: ${error.message}`;
      return;
    }
    const wanted = readHash();
    state.lang = [wanted.lang, remembered(STORE_KEY, "")].find(known) || "grpcurl";
    const platforms = WamuxGuide.PLATFORMS.map((p) => p.id);
    state.platform = [wanted.platform, remembered(WamuxGuideView.PLATFORM_KEY, "")].find((p) => platforms.includes(p))
      || WamuxGuideView.guessPlatform(navigator.userAgent);
    $("tabs").replaceChildren(...langTabs(chooseLang));
    $("guide-langs").replaceChildren(...langTabs(chooseLang));
    fillServices();
    wire();
    state.service = state.index.services[0];
    state.method = state.service.methods[0];
    applyHash();
    window.addEventListener("hashchange", applyHash);
  }

  start();
})();
