// The request form (#289): the builder's request as inputs instead of raw
// JSON. Pure state over a proto3 JSON object, no DOM, so node tests it and
// the page renders it. A path is the list of JSON keys and list indices from
// the request root to a field: ["quote", "quoted", "id"], ["participants", 0].
"use strict";

const WamuxForm = (() => {
  const S = typeof module !== "undefined" ? require("./snippets.js") : WamuxSnippets;
  const INT32 = [-(2 ** 31), 2 ** 31 - 1];
  const UINT32 = [0, 2 ** 32 - 1];
  const RANGES = { int32: INT32, sint32: INT32, sfixed32: INT32, uint32: UINT32, fixed32: UINT32 };
  const clone = (value) => JSON.parse(JSON.stringify(value));

  /** "votes[0].encPayload" from ["votes", 0, "encPayload"]. */
  function joinPath(path) {
    return path.map((step, i) => (typeof step === "number" ? `[${step}]` : i ? `.${step}` : step)).join("");
  }

  function fieldNamed(message, key) {
    const field = message.fields.find((f) => f.jsonName === key || f.name === key);
    if (!field) throw new Error(`${message.name} has no field "${key}"`);
    return field;
  }

  /** Walks `path`: the field it ends on, its container and key, and the message that owns the field. */
  function locate(form, path) {
    let node = form.value;
    let message = S.messageOf(form.index, form.typeName);
    const spot = { parent: null, key: null, field: null, owner: null };
    for (const step of path) {
      if (node === undefined || node === null) throw new Error(`${joinPath(path)}: the parent is not set`);
      if (typeof step === "string") {
        spot.owner = message;
        spot.field = fieldNamed(message, step);
        message = spot.field.kind === "message" ? S.messageOf(form.index, spot.field.typeName) : null;
      }
      Object.assign(spot, { parent: node, key: step });
      node = node[step];
    }
    return spot;
  }

  function elementDefault(index, field) {
    if (field.kind === "message") return S.skeletonOf(index, field.typeName);
    return S.defaultOf(index, { ...field, label: "singular" });
  }

  function dropKeys(errors, prefix) {
    for (const key of Object.keys(errors)) {
      if (key === prefix || key.startsWith(`${prefix}.`) || key.startsWith(`${prefix}[`)) delete errors[key];
    }
  }

  function numberOf(field, raw, where) {
    const text = S.numberText(field.kind, typeof raw === "string" ? raw.trim() : raw, where);
    if (S.INT64_KINDS.includes(field.kind)) return text;
    const range = RANGES[field.kind];
    if (range && (Number(text) < range[0] || Number(text) > range[1])) {
      throw new Error(`${where}: out of range for ${field.kind}`);
    }
    return Number(text);
  }

  /** The stored value for an input's raw value; throws when it is not one. */
  function parsed(form, field, raw, where) {
    if (field.kind === "bool") return raw === true || raw === "true";
    if (field.kind === "string") return String(raw);
    if (field.kind === "enum") return S.enumValueOf(form.index, field.typeName, raw, where).name;
    if (field.kind === "bytes") {
      S.bytesOf(raw, where);
      return raw;
    }
    return numberOf(field, raw, where);
  }

  function fieldDefault(index, field) {
    if (field.label === "repeated") return [];
    if (field.label === "map") return {};
    return elementDefault(index, field);
  }

  function formOf(index, typeName, request) {
    const value = request ? clone(request) : S.skeletonOf(index, typeName);
    return { index, typeName, value, errors: {} };
  }

  function enableField(form, path) {
    const { parent, key, field, owner } = locate(form, path);
    for (const other of owner.fields) {
      if (field.oneof && other.oneof === field.oneof) delete parent[other.jsonName];
    }
    parent[key] = fieldDefault(form.index, field);
  }

  function disableField(form, path) {
    const { parent, key, field } = locate(form, path);
    delete parent[key];
    delete parent[field.name];
    dropKeys(form.errors, joinPath(path));
  }

  function setField(form, path, raw) {
    const { parent, key, field } = locate(form, path);
    const where = joinPath(path);
    try {
      parent[key] = parsed(form, field, raw, where);
      delete form.errors[where];
    } catch (error) {
      form.errors[where] = error.message;
    }
  }

  function addItem(form, path) {
    const { parent, key, field } = locate(form, path);
    if (!Array.isArray(parent[key])) parent[key] = [];
    parent[key].push(elementDefault(form.index, field));
  }

  /** Drops the errors of item `i` and renumbers those of the items after it. */
  function reindexErrors(errors, listPath, i) {
    const prefix = joinPath(listPath);
    const kept = {};
    for (const [key, text] of Object.entries(errors)) {
      const hit = key.startsWith(`${prefix}[`) ? /^\[(\d+)\](.*)$/.exec(key.slice(prefix.length)) : null;
      if (!hit) kept[key] = text;
      else if (Number(hit[1]) !== i) kept[`${prefix}[${Number(hit[1]) > i ? Number(hit[1]) - 1 : hit[1]}]${hit[2]}`] = text;
    }
    for (const key of Object.keys(errors)) delete errors[key];
    Object.assign(errors, kept);
  }

  function removeItem(form, path, i) {
    const { parent, key } = locate(form, path);
    parent[key].splice(i, 1);
    reindexErrors(form.errors, path, i);
  }

  function valueAt(form, path) {
    return path.reduce((node, step) => (node === undefined || node === null ? undefined : node[step]), form.value);
  }

  return {
    /** The value stored at `path`, or undefined when the field is absent. */
    valueAt,
    /** A form over `typeName`, seeded with `request` or the skeleton. */
    formOf,
    /** The field descriptor at `path` (its message's field). */
    fieldAt: (form, path) => locate(form, path).field,
    /** Adds the field at `path` with its default; drops its oneof siblings. */
    enableField,
    /** Removes the field at `path`. */
    disableField,
    /** Sets a scalar or enum from an input's raw value; a bad value is an error at `path`. */
    setField,
    /** Appends a default element to the repeated field at `path`. */
    addItem,
    /** Removes element `i` of the repeated field at `path`. */
    removeItem,
    /** The request as proto3 JSON, the object `S.callOf` takes. */
    requestOf: (form) => clone(form.value),
    /** Input errors by joined path ("participants[0].value"). */
    errorsOf: (form) => ({ ...form.errors }),
    joinPath,
    S,
  };
})();

if (typeof module !== "undefined") module.exports = WamuxForm;
