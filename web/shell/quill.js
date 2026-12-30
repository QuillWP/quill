// Runs Quill in a page: starts the program, shows its windows and passes
// events between the two. web/crates/host has the other half of each call.

import { choose, choosePlain, el, ended, read } from "./dialogs.js";
import { Documents } from "./files.js";
import { Clipboard, KIND, Typing, listen } from "./input.js";
import { Exit, FileSystem, wasi } from "./wasi.js";

// Lets Quill stop inside a call and wait for a promise. Without it the
// page's own dialogs cannot be waited for (see docs/web.md).
const CAN_WAIT = typeof WebAssembly.Suspending === "function" && typeof WebAssembly.promising === "function";
const TITLE_BAR = 26;
// Events that make no sense by the time a dialog has been answered.
const INPUT = new Set([
  KIND.KEY, KIND.COMPOSING, KIND.TEXT, KIND.POINTER, KIND.BUTTON, KIND.WHEEL, KIND.TOUCH, KIND.PINCH,
]);

const screen_ = document.getElementById("quill");
const fs = new FileSystem();
const documents = new Documents(fs);
const clipboard = new Clipboard();
const typing = new Typing((kind, n, text) => post(kind, front()?.id ?? 0, n, text), clipboard);

let memory;
let page; // Quill's two functions: `alloc` and `event`.
let running = false;
let suspended = false;
let stopped = false;
let unsaved = false;
const queue = [];
const windows = new Map();
const order = []; // Window ids, the front one last.

// ----- calling Quill -----

/** Send Quill an event, now or once it has finished with the last one. */
function post(kind, window_ = 0, numbers = [], text = "") {
  if (stopped || !page || (suspended && INPUT.has(kind))) return;
  const last = queue.at(-1);
  if (last && last.kind === kind && last.window === window_ && [KIND.POINTER, KIND.FRAME, KIND.TIMER, KIND.RESIZED].includes(kind)) {
    queue.pop();
  }
  queue.push({ kind, window: window_, numbers, text });
  drain();
}

function drain() {
  while (!running && !stopped && queue.length) {
    const { kind, window: id, numbers: [a = 0, b = 0, c = 0, d = 0], text } = queue.shift();
    running = true;
    let answer;
    try {
      const bytes = new TextEncoder().encode(text);
      if (bytes.length) new Uint8Array(memory.buffer, page.alloc(bytes.length), bytes.length).set(bytes);
      answer = page.event(kind, id, a, b, c, d, bytes.length);
    } catch (e) {
      return stop(e);
    }
    if (suspended) {
      // Quill is waiting for a dialog. Carry on when it is done.
      answer.then(() => {
        running = false;
        drain();
      }, stop);
      return;
    }
    answer?.catch?.(stop);
    running = false;
  }
}

/** Quill has quit, or hit a fault. */
function stop(e) {
  if (stopped) return;
  stopped = true;
  unsaved = false;
  documents.flush();
  if (e instanceof Exit && e.code === 0) return closed();
  console.error(e);
  ended(
    "Quill has stopped",
    "Something went wrong. Reload the page to start again. Quill brings back the last recovery copy of any document that was not saved.",
    "Reload",
    () => location.reload(),
  );
}

function closed() {
  ended("Quill is closed", "Your documents and settings are kept in this browser.", "Open Quill", () => location.reload());
}

/** A call that Quill waits for, however long the answer takes. */
function waiting(work) {
  return new WebAssembly.Suspending(async (...args) => {
    suspended = true;
    try {
      return await work(...args);
    } finally {
      suspended = false;
      typing.focus();
    }
  });
}

// ----- windows -----

const front = () => windows.get(order.findLast((id) => windows.get(id).kind !== 2));

function pageSize() {
  // What the on-screen keyboard leaves.
  const seen = window.visualViewport;
  return seen ? [seen.width * seen.scale, seen.height * seen.scale] : [window.innerWidth, window.innerHeight];
}

/** Pixels to a point. Past 2 a page costs far more to draw than it gains. */
const density = () => Math.min(window.devicePixelRatio || 1, matchMedia("(pointer: coarse)").matches ? 2 : 3);

function raise(id) {
  const before = front();
  const i = order.indexOf(id);
  if (i >= 0) order.splice(i, 1);
  order.push(id);
  restack();
  const now = front();
  if (before !== now) {
    if (before && windows.has(before.id)) post(KIND.FOCUSED, before.id, [0]);
    if (now) post(KIND.FOCUSED, now.id, [document.hasFocus() ? 1 : 0]);
  }
  title();
}

function restack() {
  const top = front();
  order.forEach((id, i) => {
    const w = windows.get(id);
    // A small window stays over the document it belongs to.
    w.frame.style.zIndex = w.kind === 2 ? 1000 + i : i;
    w.frame.classList.toggle("behind", w.kind !== 2 && w !== top);
  });
}

function title() {
  document.title = front()?.title || "Quill";
}

function createWindow(id, kind, x, y, width, height) {
  const canvas = el("canvas");
  const frame = el("div", { className: ["full", "centered", "floating"][kind] });
  const w = { id, kind, canvas, frame, width, height, x, y, title: "" };
  if (kind === 2) {
    const bar = el("div", { className: "bar" }, [
      el("span"),
      el("button", { textContent: "\u00d7", title: "Close", onclick: () => post(KIND.CLOSE, id) }),
    ]);
    drag(w, bar);
    frame.append(bar);
  }
  frame.append(canvas);
  screen_.append(frame);
  windows.set(id, w);
  listen(w, (k, numbers, text) => post(k, id, numbers, text), typing);
  size(w);
  raise(id);
}

/** Move a small window by its title bar. */
function drag(w, bar) {
  let from;
  bar.onpointerdown = (e) => {
    if (e.target.tagName === "BUTTON") return;
    e.preventDefault();
    bar.setPointerCapture(e.pointerId);
    from = [e.clientX - w.x, e.clientY - w.y];
  };
  bar.onpointermove = (e) => {
    if (from) move(w, e.clientX - from[0], e.clientY - from[1]);
  };
  bar.onpointerup = bar.onpointercancel = () => {
    if (from) post(KIND.MOVED, w.id, [w.x, w.y]);
    from = undefined;
  };
}

function move(w, x, y) {
  const [pw, ph] = pageSize();
  w.x = Math.max(0, Math.min(x, pw - w.width));
  w.y = Math.max(TITLE_BAR, Math.min(y, ph - 40));
  w.frame.style.transform = `translate(${w.x}px, ${w.y - TITLE_BAR}px)`;
}

/** Fit a window to the page. */
function size(w) {
  const [pw, ph] = pageSize();
  if (w.kind === 0) [w.width, w.height] = [pw, ph];
  if (w.kind === 1) {
    const k = Math.min(1, (pw - 16) / w.width, (ph - 16) / w.height);
    w.frame.style.transform = `translate(${(pw - w.width * k) / 2}px, ${Math.max(8, (ph - w.height * k) / 2)}px) scale(${k})`;
  }
  if (w.kind === 2) move(w, w.x, w.y);
}

function resized() {
  const [pw, ph] = pageSize();
  screen_.style.width = `${pw}px`;
  screen_.style.height = `${ph}px`;
  document.documentElement.style.setProperty("--seen", `${ph}px`);
  // iPadOS scrolls the page to show the hidden field. Quill scrolls itself.
  window.scrollTo(0, 0);
  for (const w of windows.values()) {
    size(w);
    post(KIND.RESIZED, w.id, [w.width, w.height, density(), document.fullscreenElement ? 1 : 0]);
  }
}

// ----- what Quill asks of the page -----

function imports() {
  const text = (at, len) => new TextDecoder().decode(new Uint8Array(memory.buffer, at, len).slice());
  const fields = (at, len) => text(at, len).split("\u001f");
  const number = (at, i, value) => new DataView(memory.buffer).setFloat64(at + i * 8, value, true);
  let kept = new Uint8Array(0);
  const answer = (value) => {
    if (value === undefined || value === "") return -1;
    kept = typeof value === "string" ? new TextEncoder().encode(value) : value;
    return kept.length;
  };
  let timer;
  let frame;
  const painted = new Map();

  const kinds = (list) => (list ? list.split("\n").map((k) => k.split(/=(.*)/s).slice(0, 2)) : []);
  const message = (ask) => (at, len) => {
    const [, title_, body, ...buttons] = fields(at, len);
    return ask(title_, body, buttons);
  };
  const extensions = (list) => (list ? list.split(",") : []);

  // Without a way to wait, Open answers "canceled" and the documents
  // chosen come later, as if they had been dropped on the window.
  const waits = CAN_WAIT
    ? {
        message: waiting(message(choose)),
        pick_open: waiting(async (at, len) => {
          const [title_, several, list] = fields(at, len);
          return answer((await documents.open(title_, extensions(list), several === "1")).join("\n"));
        }),
        pick_save: waiting(async (at, len) => {
          const [title_, name, list] = fields(at, len);
          return answer(await documents.save(title_, name, kinds(list)));
        }),
        clipboard_refresh: waiting(() => clipboard.refresh()),
      }
    : {
        message: message(choosePlain),
        pick_open: (at, len) => {
          const [title_, several, list] = fields(at, len);
          documents.open(title_, extensions(list), several === "1").then((paths) => {
            for (const path of paths) post(KIND.FILE, front()?.id, [], path);
            typing.focus();
          });
          return -1;
        },
        pick_save: (at, len) => {
          const [, name, list] = fields(at, len);
          const known = kinds(list).map(([e]) => `.${e}`);
          let typed = window.prompt(`Save in this browser as (${known.join(", ")}):`, name)?.trim().replace(/[/\\]/g, "_");
          if (typed && !known.some((e) => typed.toLowerCase().endsWith(e))) typed += known[0];
          return answer(typed ? `/documents/${typed}` : undefined);
        },
        clipboard_refresh: () => {
          clipboard.fresh = false;
        },
      };

  return {
    ...waits,
    register(alloc, event) {
      const { __indirect_function_table: table } = program.exports;
      page = {
        alloc: table.get(alloc),
        event: CAN_WAIT ? WebAssembly.promising(table.get(event)) : table.get(event),
      };
    },
    wait_until(milliseconds) {
      clearTimeout(timer);
      if (milliseconds >= 0) timer = setTimeout(() => post(KIND.TIMER), Math.min(Math.ceil(milliseconds), 0x7fffffff));
    },
    request_frame() {
      frame ??= requestAnimationFrame(() => {
        frame = undefined;
        post(KIND.FRAME);
      });
    },
    exit: () => {
      stopped = true;
      unsaved = false;
      documents.flush().then(closed);
    },
    viewport(out) {
      const [w, h] = pageSize();
      [w, h, density(), matchMedia("(prefers-color-scheme: dark)").matches ? 1 : 0].forEach((v, i) => number(out, i, v));
    },
    window_create: createWindow,
    window_close(id) {
      windows.get(id)?.frame.remove();
      windows.delete(id);
      painted.delete(id);
      order.splice(order.indexOf(id), 1);
      const next = front();
      if (next) raise(next.id);
    },
    window_focus: (id) => raise(id),
    window_title(id, at, len) {
      const w = windows.get(id);
      w.title = text(at, len);
      const label = w.frame.querySelector(".bar span");
      if (label) label.textContent = w.title;
      title();
    },
    window_cursor(id, at, len) {
      windows.get(id).canvas.style.cursor = text(at, len);
    },
    window_text_area(id, x, y, _w, h) {
      if (front()?.id === id) typing.place(x, y, h);
    },
    window_move: (id, x, y) => move(windows.get(id), x, y),
    window_present(id, rgba, width, height, top, rows) {
      const { canvas } = windows.get(id);
      if (canvas.width !== width || canvas.height !== height) {
        canvas.width = width;
        canvas.height = height;
        // Shown at the size it was drawn for. The page can change size while
        // Quill waits for a dialog and cannot draw.
        canvas.style.width = `${width / density()}px`;
        canvas.style.height = `${height / density()}px`;
        painted.set(id, canvas.getContext("2d", { alpha: false }));
      }
      if (!painted.has(id)) painted.set(id, canvas.getContext("2d", { alpha: false }));
      const pixels = new Uint8ClampedArray(memory.buffer, rgba, width * rows * 4);
      painted.get(id).putImageData(new ImageData(pixels, width, rows), 0, top);
    },
    full_screen(on) {
      const root = document.documentElement;
      const change = on ? root.requestFullscreen?.() : document.exitFullscreen?.();
      change?.catch((e) => console.warn("Quill could not change to full screen:", e));
    },
    keyboard: (show) => typing.keyboard(show !== 0),
    typing_in: (at, len) => typing.describe(text(at, len)),
    vibrate: () => navigator.vibrate?.(12),
    unsaved(any) {
      unsaved = any !== 0;
    },
    local_time(out) {
      const d = new Date();
      const parts = [d.getFullYear(), d.getMonth() + 1, d.getDate(), d.getHours(), d.getMinutes(), d.getSeconds(), d.getDay()];
      new Int32Array(memory.buffer, out, 7).set(parts);
    },
    take_answer(out) {
      new Uint8Array(memory.buffer, out, kept.length).set(kept);
      kept = new Uint8Array(0);
    },
    clipboard_set(at, len, html, htmlLen) {
      clipboard.copy(text(at, len), htmlLen ? text(html, htmlLen) : undefined);
    },
    clipboard_get: (kind) => answer([clipboard.text, clipboard.html, clipboard.picture][kind]),
    open_url(at, len) {
      el("a", { href: text(at, len), target: "_blank", rel: "noopener noreferrer" }).click();
      return 1;
    },
    show_text: (at, len, body, bodyLen) => read(text(at, len), text(body, bodyLen)),
    show_pdf: (at, len, print) => showPdf(new Uint8Array(memory.buffer, at, len).slice(), print !== 0),
  };
}

function showPdf(bytes, print) {
  const url = URL.createObjectURL(new Blob([bytes], { type: "application/pdf" }));
  if (print && !matchMedia("(pointer: coarse)").matches && navigator.pdfViewerEnabled) {
    document.getElementById("print")?.remove();
    const paper = el("iframe", { id: "print", src: url });
    paper.onload = () => paper.contentWindow.print();
    document.body.append(paper);
    return;
  }
  // Browsers open a tab only for a click, so give the person one.
  const dialog = el("dialog", { className: "ask" }, [
    el("h1", { textContent: "Your PDF is ready" }),
    el("p", { textContent: print ? "Open it, then print it from the browser's own menu." : "" }),
    el("div", { className: "buttons" }, [
      el("button", { textContent: "Done", onclick: () => dialog.close() }),
      el("a", { textContent: "Download", href: url, download: "Quill.pdf" }),
      el("a", { textContent: "Open", href: url, target: "_blank", className: "default" }),
    ]),
  ]);
  dialog.onclose = () => dialog.remove();
  document.body.append(dialog);
  dialog.showModal();
}

// ----- the page's own events -----

function watchPage() {
  window.addEventListener("resize", resized);
  window.visualViewport?.addEventListener("resize", resized);
  document.addEventListener("fullscreenchange", resized);
  matchMedia("(prefers-color-scheme: dark)").addEventListener("change", (e) => {
    for (const id of windows.keys()) post(KIND.LOOK, id, [e.matches ? 1 : 0]);
  });
  window.addEventListener("focus", () => {
    typing.focus();
    if (front()) post(KIND.FOCUSED, front().id, [1]);
  });
  window.addEventListener("blur", () => {
    if (front()) post(KIND.FOCUSED, front().id, [0]);
  });
  document.addEventListener("visibilitychange", () => {
    if (document.hidden) documents.flush();
  });
  window.addEventListener("pagehide", () => documents.flush());
  window.addEventListener("beforeunload", (e) => {
    if (unsaved && !stopped) e.preventDefault();
  });
  window.addEventListener("dragover", (e) => e.preventDefault());
  window.addEventListener("drop", async (e) => {
    e.preventDefault();
    // The handles can be asked for only while the drop is being handled.
    const items = [...e.dataTransfer.items].filter((i) => i.kind === "file");
    const dropped = items.map((i) => [i.getAsFile(), i.getAsFileSystemHandle?.().catch(() => undefined)]);
    for (const [file, handle] of dropped) {
      if (file) post(KIND.FILE, front()?.id, [], await documents.take(file, await handle));
    }
  });
}

/**
 * Two pages sharing one set of files would undo each other's work, so only
 * one runs. Resolves when this page may start.
 */
async function onlyOne() {
  if (!window.BroadcastChannel) return;
  const others = new BroadcastChannel("quill");
  let heard = () => {};
  others.onmessage = async ({ data }) => {
    if (data.ask === "anyone" && page && !stopped) others.postMessage({ here: true, unsaved });
    if (data.ask === "leave" && page && !stopped) {
      stopped = true;
      unsaved = false;
      await documents.flush();
      others.postMessage({ left: true });
      ended("Quill is open in another tab", ONE_TAB, "Use It Here", () => location.reload());
    }
    // A tab the device had put to sleep, answering after this one started.
    if (data.here && page && !stopped) others.postMessage({ ask: "leave" });
    if (data.here || data.left) heard(data);
  };
  const ask = (message, wait) =>
    new Promise((done) => {
      heard = done;
      others.postMessage({ ask: message });
      setTimeout(done, wait);
    });
  for (;;) {
    const other = await ask("anyone", 250);
    if (!other) return;
    const answer = await choose(
      "Quill is open in another tab",
      other.unsaved ? `${ONE_TAB} Save your changes there first.` : ONE_TAB,
      [other.unsaved ? "Try Again" : "Use It Here"],
    );
    if (answer === 0 && !other.unsaved) return void (await ask("leave", 2000));
  }
}

const ONE_TAB = "It runs in one tab at a time, so that two copies never save over each other.";

// ----- starting -----

async function get(path) {
  const r = await fetch(path);
  if (!r.ok) throw new Error(`${path}: ${r.status} ${r.statusText}`);
  return r;
}

async function start() {
  const status = document.getElementById("status");
  const manifest = await (await get("files.json")).json();
  let done = 0;
  const total = manifest.files.length + 1;
  const count = () => {
    status.value = ++done / total;
  };
  const load = async ([from, to]) => {
    fs.put(to, new Uint8Array(await (await get(from)).arrayBuffer()));
    count();
  };
  const compiling = get("quill.wasm").then(async (r) => {
    const module_ = await WebAssembly.compile(await r.arrayBuffer());
    count();
    return module_;
  });
  const [module_] = await Promise.all([compiling, documents.load(), ...manifest.files.map(load)]);

  const language = `${(navigator.language || "en-US").replace("-", "_")}.UTF-8`;
  const options = new URLSearchParams(location.search).has("events") ? ["--with-events"] : [];
  program = await WebAssembly.instantiate(module_, {
    wasi_snapshot_preview1: wasi({
      fs,
      args: ["quill", ...options],
      env: ["HOME=/home/quill", "XDG_CONFIG_HOME=/home/quill/.config", "TMPDIR=/tmp", `LANG=${language}`],
      memory: () => memory,
    }),
    quill: imports(),
  });
  memory = program.exports.memory;
  resized();
  const main = program.exports._start;
  await (CAN_WAIT ? WebAssembly.promising(main)() : main());
  if (!page) throw new Error("Quill did not start");
  document.getElementById("loading").remove();
  watchPage();
  typing.focus();
  post(KIND.START);
}

let program;
onlyOne().then(start).catch((e) => {
  console.error(e);
  stopped = true;
  document.getElementById("loading")?.remove();
  ended("Quill could not start", String(e.message ?? e), "Try Again", () => location.reload());
});
