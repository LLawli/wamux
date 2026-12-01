// #289: the Get started tab. Six steps in every platform and language, each
// request valid against the schema, and the contract kept: a reply judged by
// DELIVERED, no reply to our own messages, no JID spelling tricks.
// Run: node --test site/tests/
"use strict";

const test = require("node:test");
const assert = require("node:assert/strict");
const path = require("node:path");

const SITE = path.join(__dirname, "..");
const S = require(path.join(SITE, "snippets.js"));
require(path.join(SITE, "languages.js"));
require(path.join(SITE, "rust.js"));
const G = require(path.join(SITE, "guide.js"));

const index = S.indexSchema(require(path.join(SITE, "schema.json")));
const LANGS = ["grpcurl", "python", "go", "rust", "js"];
const PLATFORM_IDS = ["linux", "macos", "docker", "termux"];
const STEP_IDS = ["install", "stubs", "account", "pair", "send", "events"];
const TERMUX_SOCKET = "/data/data/com.termux/files/usr/var/run/wamux.sock";
// The reaction must skip our own messages, or a reply answers itself forever.
const FROM_ME = { grpcurl: /fromMe/, python: /from_me/, go: /GetFromMe\(\)|FromMe/, rust: /from_me/, js: /fromMe/ };

function each(fn) {
  for (const platform of PLATFORM_IDS) for (const lang of LANGS) fn(platform, lang);
}

function codeOf(steps) {
  return steps.flatMap((s) => s.blocks.map((b) => b.code)).join("\n");
}

function stepOf(steps, id) {
  const step = steps.find((s) => s.id === id);
  assert.ok(step, `no step ${id}`);
  return step;
}

function serviceOf(name) {
  const service = index.services.find((s) => s.name === name);
  assert.ok(service, `service ${name}`);
  return service;
}

test("the platforms are Linux, macOS, Docker and Termux", () => {
  assert.deepEqual(G.PLATFORMS.map((p) => p.id), PLATFORM_IDS);
  for (const p of G.PLATFORMS) assert.ok(p.label && p.socket, `${p.id} has a label and a socket`);
  assert.equal(G.PLATFORMS.find((p) => p.id === "termux").socket, TERMUX_SOCKET);
});

test("every platform and language has the six steps, each with code", () => {
  each((platform, lang) => {
    const steps = G.guideOf(index, platform, lang);
    assert.deepEqual(steps.map((s) => s.id), STEP_IDS, `${platform}/${lang}`);
    for (const step of steps) {
      assert.ok(step.title, `${platform}/${lang}/${step.id}: title`);
      assert.ok(step.blocks.length > 0, `${platform}/${lang}/${step.id}: no code`);
      for (const block of step.blocks) assert.ok(block.code.trim(), `${platform}/${lang}/${step.id}: empty block`);
    }
  });
});

test("every request the guide shows is valid against the schema", () => {
  let requests = 0;
  each((platform, lang) => {
    const code = codeOf(G.guideOf(index, platform, lang));
    for (const r of G.requestsOf(index, platform, lang)) {
      const service = serviceOf(r.service);
      const method = service.methods.find((m) => m.name === r.method);
      assert.ok(method, `${r.service}/${r.method} does not exist`);
      S.callOf(index, service, method, r.request, "/run/wamux.sock");
      const name = lang === "rust" ? S.snake(r.method) : r.method;
      assert.ok(code.includes(name), `${platform}/${lang}: ${r.method} is listed but not in the code`);
      requests += 1;
    }
  });
  assert.ok(requests >= PLATFORM_IDS.length * LANGS.length * 7, `only ${requests} requests`);
});

test("each platform's socket is the one its snippets use", () => {
  each((platform, lang) => {
    const socket = G.PLATFORMS.find((p) => p.id === platform).socket;
    const steps = G.guideOf(index, platform, lang);
    for (const id of ["account", "send", "events"]) {
      assert.ok(codeOf([stepOf(steps, id)]).includes(socket), `${platform}/${lang}/${id} does not use ${socket}`);
    }
  });
});

test("Termux installs the aarch64 .deb and keeps it running with termux-services", () => {
  for (const lang of LANGS) {
    const install = codeOf([stepOf(G.guideOf(index, "termux", lang), "install")]);
    assert.match(install, /_aarch64\.deb/);
    assert.match(install, /pkg install termux-services/);
    assert.match(install, /sv-enable wamux/);
    const stubs = codeOf([stepOf(G.guideOf(index, "termux", lang), "stubs")]);
    assert.match(stubs, /pkg install/, `termux/${lang}: the toolchain comes from pkg`);
  }
});

test("the pair step leads with a code on Termux and with a QR elsewhere", () => {
  each((platform, lang) => {
    const pairs = G.requestsOf(index, platform, lang).filter((r) => r.step === "pair").map((r) => r.method);
    assert.ok(pairs.includes("PairWithQr") && pairs.includes("PairWithCode"), `${platform}/${lang}: ${pairs}`);
    const lead = platform === "termux" ? "PairWithCode" : "PairWithQr";
    assert.equal(pairs[0], lead, `${platform}/${lang}`);
  });
});

test("the send step sends a text, an image and a voice note", () => {
  each((platform, lang) => {
    const sends = G.requestsOf(index, platform, lang).filter((r) => r.step === "send");
    assert.ok(sends.some((r) => r.method === "SendText"), `${platform}/${lang}: text`);
    const media = sends.filter((r) => r.method === "SendMedia").map((r) => r.request.header);
    assert.ok(media.some((h) => h.mediaType === "MEDIA_TYPE_IMAGE"), `${platform}/${lang}: image`);
    const voice = media.find((h) => h.mediaType === "MEDIA_TYPE_AUDIO");
    assert.ok(voice && voice.ptt === true && voice.seconds > 0, `${platform}/${lang}: voice note`);
    assert.match(voice.mimeType, /ogg/);
    const code = codeOf([stepOf(G.guideOf(index, platform, lang), "send")]);
    assert.match(code, /photo\.jpg/);
    assert.match(code, /voice\.ogg/);
  });
});

test("the reaction skips our own messages and waits for DELIVERED", () => {
  each((platform, lang) => {
    const events = stepOf(G.guideOf(index, platform, lang), "events");
    const code = codeOf([events]);
    assert.match(code, FROM_ME[lang], `${platform}/${lang}: no fromMe check`);
    assert.match(code, /DELIVERED|Delivered/, `${platform}/${lang}: no delivered receipt`);
    const methods = G.requestsOf(index, platform, lang).filter((r) => r.step === "events").map((r) => r.method);
    assert.ok(methods.includes("SubscribeEvents") && methods.includes("SendText"), `${platform}/${lang}: ${methods}`);
  });
});

test("no placeholder version and no @c.us anywhere", () => {
  each((platform, lang) => {
    const code = codeOf(G.guideOf(index, platform, lang));
    assert.doesNotMatch(code, /<version>/, `${platform}/${lang}`);
    assert.doesNotMatch(code, /@c\.us/, `${platform}/${lang}`);
  });
});
