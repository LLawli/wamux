// #289: the builder's form. A request is built from inputs, never typed as
// JSON, so every field kind a request can hold must round-trip through it.
// Run: node --test site/tests/
"use strict";

const test = require("node:test");
const assert = require("node:assert/strict");
const path = require("node:path");

const SITE = path.join(__dirname, "..");
const S = require(path.join(SITE, "snippets.js"));
const F = require(path.join(SITE, "form.js"));

const index = S.indexSchema(require(path.join(SITE, "schema.json")));
// An absolute floor, not a count derived from the schema.
const MIN_RPCS = 80;

function inputOf(serviceName, methodName) {
  const service = index.services.find((s) => s.name === serviceName);
  return service.methods.find((m) => m.name === methodName).inputType;
}

test("every RPC's skeleton round-trips through the form", () => {
  let rpcs = 0;
  for (const service of index.services) {
    for (const method of service.methods) {
      const skeleton = S.skeletonOf(index, method.inputType);
      const form = F.formOf(index, method.inputType);
      assert.deepEqual(F.requestOf(form), skeleton, `${service.name}/${method.name}`);
      assert.deepEqual(F.errorsOf(form), {}, `${service.name}/${method.name}`);
      rpcs += 1;
    }
  }
  assert.ok(rpcs >= MIN_RPCS, `only ${rpcs} RPCs, expected at least ${MIN_RPCS}`);
});

test("a form seeded with a request keeps it", () => {
  const request = { account: { externalRef: "a" }, to: { value: "1@s.whatsapp.net" }, text: "hi" };
  const form = F.formOf(index, inputOf("MessagingService", "SendText"), request);
  assert.deepEqual(F.requestOf(form), request);
});

test("enabling a nested message adds its skeleton, disabling removes it", () => {
  const form = F.formOf(index, inputOf("MessagingService", "SendText"));
  F.enableField(form, ["quote"]);
  assert.deepEqual(F.requestOf(form).quote, S.skeletonOf(index, "wamux.v1.QuoteContext"));
  F.disableField(form, ["quote"]);
  assert.equal("quote" in F.requestOf(form), false);
});

test("a field inside a nested message is set through its path", () => {
  const form = F.formOf(index, inputOf("MessagingService", "SendText"));
  F.setField(form, ["to", "value"], "5511999999999@s.whatsapp.net");
  F.enableField(form, ["quote"]);
  F.enableField(form, ["quote", "quoted"]);
  F.setField(form, ["quote", "quoted", "id"], "3EB0ABC");
  const request = F.requestOf(form);
  assert.equal(request.to.value, "5511999999999@s.whatsapp.net");
  assert.equal(request.quote.quoted.id, "3EB0ABC");
});

test("enabling a oneof member drops its siblings", () => {
  const form = F.formOf(index, inputOf("EventService", "SubscribeEvents"));
  assert.ok("account" in F.requestOf(form), "the skeleton holds the first member");
  F.enableField(form, ["allAccounts"]);
  const request = F.requestOf(form);
  assert.deepEqual(request.allAccounts, {});
  assert.equal("account" in request, false);
});

test("an optional scalar is absent until enabled", () => {
  const form = F.formOf(index, inputOf("AccountService", "CreateAccount"));
  assert.equal("externalRef" in F.requestOf(form), false);
  F.enableField(form, ["externalRef"]);
  F.setField(form, ["externalRef"], "my-account");
  assert.deepEqual(F.requestOf(form), { externalRef: "my-account" });
});

test("repeated items are added and removed in order", () => {
  const form = F.formOf(index, inputOf("GroupService", "CreateGroup"));
  F.addItem(form, ["participants"]);
  F.addItem(form, ["participants"]);
  F.addItem(form, ["participants"]);
  F.setField(form, ["participants", 0, "value"], "a@s.whatsapp.net");
  F.setField(form, ["participants", 1, "value"], "b@s.whatsapp.net");
  F.setField(form, ["participants", 2, "value"], "c@s.whatsapp.net");
  F.removeItem(form, ["participants"], 1);
  assert.deepEqual(F.requestOf(form).participants.map((p) => p.value), ["a@s.whatsapp.net", "c@s.whatsapp.net"]);
});

test("repeated scalars hold their values", () => {
  const form = F.formOf(index, inputOf("MessagingService", "AggregatePollVotes"));
  F.addItem(form, ["options"]);
  F.setField(form, ["options", 0], "Yes");
  assert.deepEqual(F.requestOf(form).options, ["Yes"]);
});

test("an int64 stays a string, and a bad one is an error at its path", () => {
  const form = F.formOf(index, inputOf("MessagingService", "MuteChat"));
  F.setField(form, ["muteUntilMs"], "1796148537000");
  assert.equal(F.requestOf(form).muteUntilMs, "1796148537000");
  F.setField(form, ["muteUntilMs"], "soon");
  assert.equal(F.requestOf(form).muteUntilMs, "1796148537000", "the last valid value stays");
  assert.match(F.errorsOf(form).muteUntilMs, /int64/);
  F.setField(form, ["muteUntilMs"], "0");
  assert.deepEqual(F.errorsOf(form), {});
});

test("a uint32 is a number", () => {
  const form = F.formOf(index, inputOf("EventService", "SubscribeEvents"));
  F.setField(form, ["replayFromRing"], "25");
  assert.equal(F.requestOf(form).replayFromRing, 25);
});

test("bool and enum inputs store the proto3 JSON value", () => {
  const mute = F.formOf(index, inputOf("MessagingService", "MuteChat"));
  F.setField(mute, ["muted"], true);
  assert.equal(F.requestOf(mute).muted, true);
  const mode = F.formOf(index, inputOf("GroupService", "SetGroupMemberAddMode"));
  const values = index.enums.get("wamux.v1.GroupMemberAddMode").values.map((v) => v.name);
  F.setField(mode, ["mode"], values[values.length - 1]);
  assert.equal(F.requestOf(mode).mode, values[values.length - 1]);
});

test("bytes must be base64, reported at their path", () => {
  const form = F.formOf(index, inputOf("MessagingService", "AggregatePollVotes"));
  F.setField(form, ["messageSecret"], "AAEC");
  assert.equal(F.requestOf(form).messageSecret, "AAEC");
  F.setField(form, ["messageSecret"], "not base64!");
  assert.equal(F.requestOf(form).messageSecret, "AAEC");
  assert.match(F.errorsOf(form).messageSecret, /base64/);
});

test("an error inside a list names the item", () => {
  const form = F.formOf(index, inputOf("MessagingService", "AggregatePollVotes"));
  F.addItem(form, ["votes"]);
  const vote = S.messageOf(index, "wamux.v1.PollVote");
  const bytesField = vote.fields.find((f) => f.kind === "bytes");
  assert.ok(bytesField, "PollVote has a bytes field");
  F.setField(form, ["votes", 0, bytesField.jsonName], "%%%");
  assert.ok(`votes[0].${bytesField.jsonName}` in F.errorsOf(form), JSON.stringify(F.errorsOf(form)));
});

test("fieldAt returns the descriptor the input is drawn from", () => {
  const form = F.formOf(index, inputOf("MessagingService", "MuteChat"));
  assert.equal(F.fieldAt(form, ["muteUntilMs"]).kind, "int64");
  assert.equal(F.fieldAt(form, ["chat", "value"]).kind, "string");
});

test("the form's request is one callOf accepts", () => {
  const service = index.services.find((s) => s.name === "MessagingService");
  const method = service.methods.find((m) => m.name === "SendMedia");
  const form = F.formOf(index, method.inputType);
  F.setField(form, ["header", "mimeType"], "image/jpeg");
  F.setField(form, ["header", "ptt"], true);
  const call = S.callOf(index, service, method, F.requestOf(form), "/run/wamux.sock");
  assert.equal(call.request.header.mimeType, "image/jpeg");
});

// #304: CallMedia is the contract's first bidirectional RPC. Its snippets must
// send and read on the same call; the shape of a client upload would drop every
// reply. Here with the other snippet-facing checks because this file is one the
// gates run.
require(path.join(SITE, "languages.js"));
require(path.join(SITE, "rust.js"));

function callMediaSnippet(lang) {
  const service = index.services.find((s) => s.name === "CallService");
  const method = service.methods.find((m) => m.name === "CallMedia");
  const request = S.skeletonOf(index, method.inputType);
  assert.ok(request.attach, "the skeleton opens with attach");
  return S.generate(lang, S.callOf(index, service, method, request, "/run/wamux.sock"));
}

test("a bidirectional RPC has its own shape", () => {
  const shapes = index.services.flatMap((s) => s.methods).map((m) => [m.name, S.shapeOf(m)]);
  assert.deepEqual(shapes.filter(([, shape]) => shape === "bidi").map(([name]) => name), ["CallMedia"]);
  assert.ok(shapes.some(([name, shape]) => name === "SendMedia" && shape === "client"));
});

test("every language's CallMedia snippet sends attach and a part, and reads replies", () => {
  const reads = {
    grpcurl: /cat\n\} \| grpcurl .* -d @ /,
    python: /for reply in stub\.CallMedia\(frames\(outbox\)\)/,
    go: /stream\.Recv\(\)/,
    rust: /replies\.message\(\)\.await/,
    js: /call\.on\("data"/,
  };
  const sendsPart = {
    grpcurl: /"audio":"%s"/,
    python: /CallMediaRequest\(audio=part\.read\(\)\)/,
    go: /CallMediaRequest_Audio\{Audio: part\}/,
    rust: /call_media_request::Part::Audio\(part\)/,
    js: /call\.write\(\{ audio: fs\.readFileSync\(PART_FILE\) \}\)/,
  };
  for (const lang of Object.keys(reads)) {
    const code = callMediaSnippet(lang);
    assert.match(code, /attach/i, lang);
    assert.match(code, reads[lang], `${lang} reads replies`);
    assert.match(code, sendsPart[lang], `${lang} sends a part`);
    assert.doesNotMatch(code, /CloseAndRecv|photo\.jpg/, `${lang} is not an upload`);
  }
});
