// The Get started tab (#289): install, stubs, account, pairing, sends and an
// event reaction, per platform and language. Every request is data, rendered
// by the same generators as the builder; the blocks written by hand (the QR
// loop, the reaction, in guide-hooks.js) are listed with the requests they
// embed so the check validates them against the schema. Pure, no DOM.
"use strict";

const WamuxGuide = (() => {
  const node = typeof module !== "undefined";
  const S = node ? require("./snippets.js") : WamuxSnippets;
  const Install = node ? require("./guide-install.js") : WamuxGuideInstall;
  const Hooks = node ? require("./guide-hooks.js") : WamuxGuideHooks;

  /** Each platform: id, label, the socket path its install leaves ($HOME or a relative path is resolved by the code). */
  const PLATFORMS = [
    { id: "linux", label: "Linux", socket: "$HOME/.local/state/wamux/wamux.sock" },
    { id: "macos", label: "macOS", socket: "$HOME/Library/Application Support/wamux/wamux.sock" },
    { id: "docker", label: "Docker", socket: "$HOME/wamux/run/wamux.sock" },
    { id: "termux", label: "Termux", socket: "/data/data/com.termux/files/usr/var/run/wamux.sock" },
  ];
  /** The step ids, in order. */
  const STEPS = ["install", "stubs", "account", "pair", "send", "events"];

  const ACCOUNT = { externalRef: S.DEFAULT_ACCOUNT };
  const RECIPIENT = { value: "<number>@s.whatsapp.net" };
  const REPLY = { account: ACCOUNT, text: "Got it" };
  const IMAGE = { account: ACCOUNT, to: RECIPIENT, mimeType: "image/jpeg", mediaType: "MEDIA_TYPE_IMAGE" };
  // `seconds` is the clip's length; the recipient's player draws it.
  const VOICE = { account: ACCOUNT, to: RECIPIENT, mimeType: "audio/ogg; codecs=opus", mediaType: "MEDIA_TYPE_AUDIO",
    ptt: true, seconds: 5 };

  const titles = {
    install: "Install wamux", stubs: "Get a client", account: "Create an account", pair: "Pair it",
    send: "Send", events: "Listen and reply",
  };

  const PAIR = {
    qr: { step: "pair", service: "AccountService", method: "PairWithQr", request: { account: ACCOUNT },
      caption: "Pair with a QR code", hook: "qr" },
    code: { step: "pair", service: "AccountService", method: "PairWithCode",
      request: { account: ACCOUNT, phoneNumber: "<number>" }, caption: "Pair with a code", hook: "code" },
  };

  /** Every request of the guide for a platform, in order: what each step shows. */
  function planOf(platformId) {
    const pairs = platformId === "termux" ? [PAIR.code, PAIR.qr] : [PAIR.qr, PAIR.code];
    const send = (caption, request, mediaFile) => ({ step: "send", service: "MessagingService",
      method: method(request), request, caption, mediaFile });
    return [
      { step: "account", service: "AccountService", method: "CreateAccount", request: ACCOUNT, caption: "Create it" },
      { step: "account", service: "AccountService", method: "GetAccountStatus", request: ACCOUNT, caption: "Check its state" },
      ...pairs,
      { step: "send", service: "MessagingService", method: "SendText",
        request: { account: ACCOUNT, to: RECIPIENT, text: "Hello from wamux" }, caption: "A text" },
      send("An image", { header: IMAGE }, "photo.jpg"),
      send("A voice note", { header: VOICE }, "voice.ogg"),
      { step: "events", service: "EventService", method: "SubscribeEvents", request: { account: ACCOUNT },
        caption: "Reply to each incoming text", hook: "events" },
      { step: "events", service: "MessagingService", method: "SendText", request: REPLY, embedded: true },
    ];
  }

  // Only the client-streamed media sends carry a header; the rest is SendText.
  const method = (request) => (request.header ? "SendMedia" : "SendText");

  function callFor(index, platform, entry) {
    const service = index.services.find((s) => s.name === entry.service);
    const rpc = service.methods.find((m) => m.name === entry.method);
    const call = S.callOf(index, service, rpc, entry.request, platform.socket);
    if (entry.mediaFile) call.mediaFile = entry.mediaFile;
    return call;
  }

  function generatedBlock(index, platform, lang, entry) {
    const call = callFor(index, platform, entry);
    if (entry.hook) {
      const options = { index, reply: REPLY, socket: platform.socket, request: entry.request, subscribe: entry.request };
      const hook = Hooks.hookFor(entry.hook, lang, options);
      if (!hook) return { caption: entry.caption, code: Hooks.shellFor(entry.hook, options) };
      call.hook = hook;
    }
    return { caption: entry.caption, code: S.generate(lang, call).trimEnd() };
  }

  function stepBlocks(index, platform, lang, step) {
    return planOf(platform.id).filter((e) => e.step === step && !e.embedded).map((e) => generatedBlock(index, platform, lang, e));
  }

  function stubsBlocks(index, platform, lang) {
    const call = callFor(index, platform, planOf(platform.id)[0]);
    const stubs = platform.id === "termux" && lang === "python" ? Install.termuxPythonStubs(S.PROTO_DIR) : S.STUBS[lang](call);
    const libraries = Install.librariesOf(lang);
    // The Rust stubs end with the build.rs file: it is a file, not shell commands.
    const [commands, buildRs] = Install.releaseClone(stubs).split("\n\n// build.rs\n");
    return [{ caption: "Toolchain", code: Install.toolchainOf(platform.id, lang).join("\n") },
      { caption: lang === "grpcurl" ? "Without reflection" : "Stubs from the protos", code: commands },
      ...(buildRs ? [{ caption: "build.rs", code: buildRs }] : []),
      ...(libraries.length ? [{ caption: "To draw the QR code", code: libraries.join("\n") }] : [])]
      .filter((b) => b.code);
  }

  const TEXT = {
    stubs: (lang) => (lang === "grpcurl" ? "grpcurl finds the services through gRPC reflection, which is on by default. The other tools are for the QR code."
      : "The stubs come from the .proto files; every later step is a complete program in this language."),
    account: () => "externalRef is your own name for the account; every later call addresses it that way. A name already taken answers ALREADY_EXISTS.",
    pair: (platformId) => `${platformId === "termux"
      ? "A phone cannot scan its own screen, so link with a code: it arrives as pairCode, and you type it in WhatsApp under Linked devices, Link a device, Link with phone number instead. The phone number is digits only, country code first, and the stream ends with paired once it is linked."
      : "A new qrCode arrives about every 20 seconds: in WhatsApp open Linked devices and choose Link a device. To link with a code instead, call PairWithCode with the phone number (digits only, country code first); the pairCode goes under Link with phone number instead, and the stream ends with paired."} To switch between the QR and the code on one account, call DisconnectAccount first.`,
    send: () => "Replace <number> with the recipient's number, digits only, country code first. photo.jpg and voice.ogg (Ogg/Opus) sit next to the program, and seconds is the voice note's length.",
    events: () => "It answers each incoming text that is not ours (key.fromMe false, or it would answer itself), into the chat exactly as received (message.sender is who wrote it; in a group, chat is the group). It prints when the RECEIPT_TYPE_DELIVERED receipt of that reply arrives, once per recipient device: SendResult only says the message was accepted.",
  };

  function guideOf(index, platformId, lang) {
    const platform = PLATFORMS.find((p) => p.id === platformId);
    const install = Install.INSTALL[platformId];
    const step = (id, text, blocks) => ({ id, title: titles[id], text, blocks });
    return [
      step("install", install.text, install.blocks.map((b) => ({ caption: b.caption, code: b.code.join("\n") }))),
      step("stubs", TEXT.stubs(lang), stubsBlocks(index, platform, lang)),
      step("account", TEXT.account(), stepBlocks(index, platform, lang, "account")),
      step("pair", TEXT.pair(platformId), stepBlocks(index, platform, lang, "pair")),
      step("send", TEXT.send(), stepBlocks(index, platform, lang, "send")),
      step("events", TEXT.events(), stepBlocks(index, platform, lang, "events")),
    ];
  }

  function requestsOf(index, platformId) {
    return planOf(platformId).map(({ service, method: rpc, request, step }) => ({ service, method: rpc, request, step }));
  }

  return { PLATFORMS, STEPS, guideOf, requestsOf, S };
})();

if (typeof module !== "undefined") module.exports = WamuxGuide;
