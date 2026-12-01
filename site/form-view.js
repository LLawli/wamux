// Draws the request form (#289) from the state in form.js: one row per field,
// with a presence toggle and, when it is on, the input for its kind. Typing
// updates the form in place (the input keeps focus); adding, removing or
// switching a field asks the page to draw the form again.
"use strict";

const WamuxFormView = (() => {
  const F = WamuxForm;
  const { el } = WamuxDom;
  const NUMBER_MODE = { double: "decimal", float: "decimal" };
  const MINUS_ICON = '<svg viewBox="0 0 16 16" aria-hidden="true"><path d="M3.5 8h9" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"/></svg>';
  const PLUS_ICON = '<svg viewBox="0 0 16 16" aria-hidden="true"><path d="M8 3.5v9M3.5 8h9" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"/></svg>';

  function typeLabel(field) {
    const short = field.typeName ? field.typeName.split(".").pop() : field.kind;
    if (field.label === "repeated") return `${short}[]`;
    if (field.label === "map") return `map<${field.mapKey}, ${short}>`;
    return field.label === "optional" ? `${short}?` : short;
  }

  function iconButton(icon, title, onClick) {
    const button = el("button", { type: "button", className: "icon-button", title, innerHTML: icon });
    button.setAttribute("aria-label", title);
    button.addEventListener("click", onClick);
    return button;
  }

  // ---- inputs ----------------------------------------------------------------

  function controlOf(ctx, field, path, current) {
    const set = (raw) => F.setField(ctx.form, path, raw);
    if (field.kind === "bool") {
      const box = el("input", { type: "checkbox", className: "switch", checked: current === true });
      box.setAttribute("role", "switch");
      return { node: box, event: "change", read: () => box.checked, set };
    }
    if (field.kind === "enum") {
      const values = ctx.form.index.enums.get(field.typeName).values;
      const select = el("select", { className: "finput" }, values.map((v) => el("option", { value: v.name, textContent: v.name })));
      select.value = current;
      return { node: select, event: "change", read: () => select.value, set };
    }
    const input = el("input", { type: "text", className: "finput", value: current ?? "", spellcheck: false, autocomplete: "off" });
    if (field.kind === "bytes") input.placeholder = "base64";
    else if (field.kind !== "string") input.inputMode = NUMBER_MODE[field.kind] || "numeric";
    return { node: input, event: "input", read: () => input.value, set };
  }

  function scalarInput(ctx, field, path) {
    const key = F.joinPath(path);
    const control = controlOf(ctx, field, path, F.valueAt(ctx.form, path));
    const error = el("span", { className: "ferror", role: "alert", textContent: F.errorsOf(ctx.form)[key] || "" });
    control.node.classList.toggle("invalid", Boolean(error.textContent));
    control.node.addEventListener(control.event, () => {
      control.set(control.read());
      error.textContent = F.errorsOf(ctx.form)[key] || "";
      control.node.classList.toggle("invalid", Boolean(error.textContent));
      ctx.notify(false);
    });
    return el("div", { className: "fcontrol" }, [control.node, error]);
  }

  // ---- bodies: a message, a list, a scalar -----------------------------------

  function elementBody(ctx, field, path) {
    if (field.kind !== "message") return scalarInput(ctx, field, path);
    const message = ctx.form.index.messages.get(field.typeName);
    return el("div", { className: "group" }, [fieldList(ctx, message, path)]);
  }

  function listBody(ctx, field, path) {
    const items = F.valueAt(ctx.form, path) || [];
    const rows = items.map((_, i) => el("li", { className: "fitem" }, [
      elementBody(ctx, field, [...path, i]),
      iconButton(MINUS_ICON, "Remove", () => {
        F.removeItem(ctx.form, path, i);
        ctx.notify(true);
      }),
    ]));
    const add = iconButton(PLUS_ICON, "Add", () => {
      F.addItem(ctx.form, path);
      ctx.notify(true);
    });
    return el("div", { className: "flist" }, [el("ul", {}, rows), add]);
  }

  function bodyOf(ctx, field, path) {
    if (field.label === "repeated") return listBody(ctx, field, path);
    return elementBody(ctx, field, path);
  }

  // ---- rows ------------------------------------------------------------------

  function presenceInput(ctx, field, path, base, present) {
    const kind = field.oneof ? "radio" : "checkbox";
    const box = el("input", { type: kind, checked: present, disabled: field.label === "map" });
    if (field.oneof) box.name = `${F.joinPath(base)}|${field.oneof}`;
    box.title = field.label === "map" ? "Maps are not editable here" : `Include ${field.jsonName}`;
    box.addEventListener("change", () => {
      if (box.checked) F.enableField(ctx.form, path);
      else F.disableField(ctx.form, path);
      ctx.notify(true);
    });
    return box;
  }

  function fieldRow(ctx, field, base) {
    const path = [...base, field.jsonName];
    const present = F.valueAt(ctx.form, path) !== undefined;
    const name = el("code", { className: "fname", textContent: field.jsonName, title: field.comment || "" });
    const type = el("span", { className: "ftype", textContent: typeLabel(field) });
    if (field.kind === "enum") type.title = ctx.form.index.enums.get(field.typeName).values.map((v) => v.name).join("\n");
    const head = el("label", { className: "fhead" }, [presenceInput(ctx, field, path, base, present), name, type]);
    if (field.oneof) head.append(el("span", { className: "oneof", textContent: field.oneof, title: `Only one of ${field.oneof}` }));
    const row = el("li", { className: "frow" }, [head]);
    if (present && field.label !== "map") row.append(bodyOf(ctx, field, path));
    return row;
  }

  function fieldList(ctx, message, base) {
    return el("ul", { className: "fields" }, message.fields.map((f) => fieldRow(ctx, f, base)));
  }

  /**
   * Draws the fields of `message` (at `base` in the request) into `container`.
   * `notify(structural)` is called after every change; true means draw again.
   */
  function render(container, form, message, base, notify) {
    container.replaceChildren(fieldList({ form, notify }, message, base));
  }

  return { render };
})();
