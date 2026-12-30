// Keys, typed text, the mouse and touches, as events for Quill.

import { el } from "./dialogs.js";

/** Kinds of event, numbered as in web/crates/winit/src/runner.rs. */
export const KIND = {
  START: 0, FRAME: 1, TIMER: 2, RESIZED: 3, FOCUSED: 4, MODIFIERS: 5, KEY: 6, COMPOSING: 7, TEXT: 8,
  POINTER: 9, BUTTON: 10, WHEEL: 11, TOUCH: 12, POINTER_LEFT: 13, CLOSE: 14, FILE: 15, LOOK: 16, MOVED: 17, PINCH: 18,
};

// iPadOS calls itself a Mac, but only an iPad has a touch screen.
const APPLE = /Mac|iPhone|iPad/.test(navigator.platform);
// What the hidden field holds between keys, so Backspace on an on-screen
// keyboard has something to delete and is heard.
const FILLER = "\u00a0\u00a0\u00a0\u00a0";

/**
 * The hidden text field that has the keyboard. It sits at the insertion
 * point, so an input method shows its choices there.
 */
export class Typing {
  /** `send(kind, numbers, text)` gives the window in front an event. */
  constructor(send, clipboard) {
    this.send = send;
    this.clipboard = clipboard;
    this.modifiers = 0;
    this.composing = false;
    this.field = el("textarea", { id: "typing", autocapitalize: "off", autocomplete: "off", spellcheck: false, value: FILLER });
    this.field.setAttribute("autocorrect", "off");
    this.describe("");
    this.field.inputMode = "none";
    document.body.append(this.field);
    const on = (name, handler) => this.field.addEventListener(name, handler);
    on("keydown", (e) => this.key(e, true));
    on("keyup", (e) => this.key(e, false));
    on("input", (e) => this.input(e));
    on("compositionstart", () => {
      this.composing = true;
      this.dropped = false;
    });
    on("compositionupdate", (e) => {
      if (this.dropped) return;
      this.composed = e.data;
      this.send(KIND.COMPOSING, [], e.data);
    });
    on("compositionend", (e) => {
      this.composing = false;
      if (!this.dropped) this.commit(e.data);
      this.reset();
    });
    on("paste", (e) => this.paste(e));
    this.reset();
  }

  reset() {
    this.field.value = FILLER;
    this.field.setSelectionRange(FILLER.length, FILLER.length);
    this.composed = "";
  }

  commit(text) {
    this.send(KIND.COMPOSING, [], "");
    if (text) this.send(KIND.TEXT, [], text);
  }

  /** Type in what is being composed before the insertion point moves. */
  finish() {
    if (!this.composing) return;
    this.commit(this.composed);
    this.dropped = true;
    this.composing = false;
    this.reset();
  }

  focus() {
    if (!document.querySelector("dialog[open]")) this.field.focus({ preventScroll: true });
  }

  /** Say what is typed in: `name`, or the document's text. */
  describe(name) {
    const label = name || "Document text";
    if (this.field.getAttribute("aria-label") !== label) this.field.setAttribute("aria-label", label);
  }

  /** Bring up the on-screen keyboard, or put it away. */
  keyboard(show) {
    const mode = show ? "text" : "none";
    if (this.field.inputMode === mode && !(show && !keyboardShows())) return;
    this.field.inputMode = mode;
    // A field that already has the keyboard is not looked at again.
    this.field.blur();
    this.focus();
  }

  place(x, y, height) {
    this.field.style.transform = `translate(${x}px, ${y}px)`;
    this.field.style.height = `${Math.max(16, height)}px`;
  }

  modifiersFrom(e) {
    // Command does on a Mac or an iPad what Control does elsewhere.
    const control = e.ctrlKey || (APPLE && e.metaKey);
    // AltGr types a character; it is not Control and Alt.
    const graph = e.getModifierState?.("AltGraph");
    const now = (e.shiftKey ? 1 : 0) | (control && !graph ? 2 : 0) | (e.altKey && !graph ? 4 : 0);
    if (now !== this.modifiers) {
      this.modifiers = now;
      this.send(KIND.MODIFIERS, [now]);
    }
    return now;
  }

  key(e, pressed) {
    const modifiers = this.modifiersFrom(e);
    if (e.isComposing || this.composing || e.keyCode === 229) return;
    const control = (modifiers & 2) !== 0;
    // The browser's own: reload, and the developer tools.
    if (e.key === "F5" || e.key === "F12" || (APPLE && e.metaKey && e.altKey && e.code === "KeyI")) return;
    // Dead keys and unnamed ones become text of their own.
    if (["Dead", "Process", "Unidentified"].includes(e.key)) return;
    if (control && e.code === "KeyV") {
      // The browser only shows the clipboard to a paste it does itself.
      this.pasted = `${e.code}\n${e.key}`;
      return;
    }
    e.preventDefault();
    // A Mac sends no release for a key let go while Command is down.
    this.send(KIND.KEY, [pressed ? 1 : 0, e.repeat ? 1 : 0], `${e.code}\n${e.key}`);
  }

  press(code, key) {
    this.send(KIND.KEY, [1, 0], `${code}\n${key}`);
    this.send(KIND.KEY, [0, 0], `${code}\n${key}`);
  }

  /** Text that came without a key: on-screen keyboards, dictation. */
  input(e) {
    if (e.isComposing || this.composing) return;
    const now = this.field.value;
    let same = 0;
    while (same < FILLER.length && now[same] === FILLER[same]) same++;
    this.reset();
    for (let i = same; i < FILLER.length; i++) this.press("Backspace", "Backspace");
    const lines = now.slice(same).split("\n");
    lines.forEach((text, i) => {
      if (i) this.press("Enter", "Enter");
      if (text) this.send(KIND.TEXT, [], text);
    });
  }

  async paste(e) {
    e.preventDefault();
    const key = this.pasted ?? "KeyV\nv";
    this.pasted = undefined;
    await this.clipboard.from(e.clipboardData);
    const held = this.modifiers;
    if (!(held & 2)) this.send(KIND.MODIFIERS, [2]);
    this.send(KIND.KEY, [1, 0], key);
    if (!(held & 2)) this.send(KIND.MODIFIERS, [this.modifiers]);
  }
}

function keyboardShows() {
  const seen = window.visualViewport;
  return seen ? window.innerHeight - seen.height * seen.scale > 120 : false;
}

/** The clipboard as far as the page has seen it. */
export class Clipboard {
  constructor() {
    this.text = undefined;
    this.html = undefined;
    this.picture = undefined;
    /** What Quill last copied, with the formatting only it can give back. */
    this.own = undefined;
    this.fresh = false;
  }

  copy(text, html) {
    this.own = { text, html };
    Object.assign(this, { text, html, picture: undefined });
    const give = (e) => {
      e.preventDefault();
      e.stopImmediatePropagation();
      e.clipboardData.setData("text/plain", text);
      if (html) e.clipboardData.setData("text/html", html);
    };
    // The older way works on plain http pages too.
    document.addEventListener("copy", give, { capture: true, once: true });
    const done = document.execCommand("copy");
    document.removeEventListener("copy", give, { capture: true });
    if (done || !navigator.clipboard) return;
    const parts = { "text/plain": new Blob([text], { type: "text/plain" }) };
    if (html) parts["text/html"] = new Blob([html], { type: "text/html" });
    navigator.clipboard.write([new ClipboardItem(parts)]).catch((e) => console.warn("Quill could not copy:", e));
  }

  set(text, html, picture) {
    const plain = (s) => s?.replace(/\r\n?/g, "\n").trimEnd();
    if (this.own && text !== undefined && plain(text) === plain(this.own.text)) {
      // Browsers clean up the HTML they pass on, so use the original.
      ({ text, html } = this.own);
    }
    Object.assign(this, { text, html: html || undefined, picture });
  }

  /** From a paste the person made with the keyboard or a menu. */
  async from(data) {
    const text = data.getData("text/plain") || undefined;
    const html = data.getData("text/html");
    const item = [...data.items].find((i) => i.kind === "file" && i.type.startsWith("image/"));
    const file = item?.getAsFile();
    this.set(text, html, file ? new Uint8Array(await file.arrayBuffer()) : undefined);
    // The paste about to run need not ask for it all again.
    this.fresh = true;
  }

  /** Read it for a Paste chosen from Quill's own menus. */
  async refresh() {
    if (this.fresh) {
      this.fresh = false;
      return;
    }
    try {
      const [item] = await navigator.clipboard.read();
      const get = async (type) => (item?.types.includes(type) ? item.getType(type) : undefined);
      const picture = await get("image/png");
      this.set(await (await get("text/plain"))?.text(), await (await get("text/html"))?.text(), picture && new Uint8Array(await picture.arrayBuffer()));
    } catch (e) {
      // Not allowed, or an http page: what Quill itself copied still works.
      console.warn("Quill could not read the clipboard:", e);
    }
  }
}

/** Send a canvas's mouse, pen, touch and wheel events to its window. */
export function listen(window_, send, typing) {
  const { canvas } = window_;
  const at = (e) => {
    const box = canvas.getBoundingClientRect();
    return [((e.clientX - box.left) * canvas.offsetWidth) / box.width, ((e.clientY - box.top) * canvas.offsetHeight) / box.height];
  };
  const touch = (e, phase) => {
    const [x, y] = at(e);
    send(KIND.TOUCH, [x, y, phase, e.pointerId]);
  };
  const isTouch = (e) => e.pointerType === "touch";
  const button = (e, pressed) => {
    typing.modifiersFrom(e);
    send(KIND.POINTER, at(e));
    send(KIND.BUTTON, [e.button, pressed ? 1 : 0]);
  };
  const on = (name, handler) => canvas.addEventListener(name, handler, { passive: false });

  on("pointerdown", (e) => {
    e.preventDefault();
    typing.finish();
    if (canvas.setPointerCapture) canvas.setPointerCapture(e.pointerId);
    if (isTouch(e)) return touch(e, 0);
    typing.focus();
    if (e.button <= 2) button(e, true);
  });
  on("pointermove", (e) => {
    if (isTouch(e)) return touch(e, 1);
    typing.modifiersFrom(e);
    send(KIND.POINTER, at(e));
  });
  on("pointerup", (e) => {
    if (isTouch(e)) {
      // Before Quill asks for the on-screen keyboard, or none.
      typing.focus();
      return touch(e, 2);
    }
    if (e.button <= 2) button(e, false);
  });
  on("pointercancel", (e) => (isTouch(e) ? touch(e, 3) : button(e, false)));
  on("pointerleave", (e) => {
    if (!isTouch(e)) send(KIND.POINTER_LEFT);
  });
  // iPadOS would start its own gestures, and move the focus, without these.
  for (const name of ["touchstart", "touchend", "contextmenu", "gesturestart"]) on(name, (e) => e.preventDefault());

  let pinching;
  on("wheel", (e) => {
    e.preventDefault();
    send(KIND.POINTER, at(e));
    if (e.ctrlKey) {
      // A pinch on a trackpad, which browsers send as a wheel.
      send(KIND.PINCH, [Math.max(-0.5, Math.min(0.5, -e.deltaY / 100)), 0, 1]);
      clearTimeout(pinching);
      pinching = setTimeout(() => send(KIND.PINCH, [0, 0, 2]), 200);
      return;
    }
    typing.modifiersFrom(e);
    const lines = e.deltaMode === WheelEvent.DOM_DELTA_LINE;
    send(KIND.WHEEL, [-e.deltaX, -e.deltaY, lines ? 1 : 0]);
  });
}
