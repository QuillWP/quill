// Where documents live. Quill sees one folder tree in memory:
//
//   /documents/...        kept in this browser, and there next time
//   /device/<n>/<name>    a file from, or going to, the person's device
//   /home/quill/...       settings, recovery copies and the dictionary
//
// A file saved under /device goes back to the file it came from where the
// browser can do that, and is downloaded where it cannot.

import { choose, el, tell } from "./dialogs.js";

const DOCUMENTS = "/documents";
const DEVICE = "/device";
const KEPT = ["/documents/", "/home/quill/"];
const TYPES = {
  qwp: "application/octet-stream",
  docx: "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
  rtf: "application/rtf",
  odt: "application/vnd.oasis.opendocument.text",
  html: "text/html",
  md: "text/markdown",
  txt: "text/plain",
  pdf: "application/pdf",
};

const nameOf = (path) => path.slice(path.lastIndexOf("/") + 1);
const extensionOf = (name) => (name.includes(".") ? name.slice(name.lastIndexOf(".") + 1).toLowerCase() : "");
/** Quill's own working files beside a document, never the person's. */
const isWorking = (name) => name.startsWith(".") || name.includes(".qwp-saving-") || name.includes("-backup");

function request(r) {
  return new Promise((done, fail) => {
    r.onsuccess = () => done(r.result);
    r.onerror = () => fail(r.error);
  });
}

/** The browser's store of kept files, by path. */
class Store {
  static async open() {
    const opening = indexedDB.open("quill", 1);
    opening.onupgradeneeded = () => opening.result.createObjectStore("files");
    const store = new Store();
    store.db = await request(opening);
    return store;
  }

  async all() {
    const files = this.db.transaction("files").objectStore("files");
    const [paths, values] = await Promise.all([request(files.getAllKeys()), request(files.getAll())]);
    return paths.map((path, i) => [path, values[i]]);
  }

  /** Put or, where the value is undefined, delete each path, all or none. */
  write(changes) {
    const t = this.db.transaction("files", "readwrite", { durability: "strict" });
    const files = t.objectStore("files");
    for (const [path, value] of changes) {
      if (value === undefined) files.delete(path);
      else files.put(value, path);
    }
    return new Promise((done, fail) => {
      t.oncomplete = done;
      t.onerror = t.onabort = () => fail(t.error);
    });
  }
}

export class Documents {
  constructor(fs) {
    this.fs = fs;
    this.waiting = new Set();
    this.handles = new Map();
    this.folders = 0;
    this.warned = false;
    fs.changed = (path) => this.changed(path);
  }

  /** Read back what an earlier visit kept. */
  async load() {
    for (const path of [DOCUMENTS, DEVICE, "/home/quill/.config", "/tmp"]) this.fs.mkdirs(path);
    try {
      this.store = await Store.open();
      for (const [path, { bytes, mtime }] of await this.store.all()) this.fs.put(path, bytes, mtime);
    } catch (e) {
      console.warn("Quill cannot keep files in this browser:", e);
      this.store = undefined;
    }
    // Ask the browser not to clear them to save space. It may say no.
    navigator.storage?.persist?.().catch(() => {});
  }

  changed(path) {
    if (KEPT.some((k) => path.startsWith(k)) && !path.includes(".qwp-saving-")) {
      this.waiting.add(path);
      clearTimeout(this.timer);
      this.timer = setTimeout(() => this.flush(), 150);
    } else if (path.startsWith(`${DEVICE}/`) && !isWorking(nameOf(path)) && this.fs.files.has(path)) {
      // Once Quill has finished with the file.
      setTimeout(() => this.deliver(path));
    }
  }

  /** Put what changed in the browser's store. */
  async flush() {
    clearTimeout(this.timer);
    const paths = [...this.waiting];
    this.waiting.clear();
    if (!paths.length) return;
    const changes = paths.map((path) => {
      const bytes = this.fs.read(path);
      return [path, bytes && { bytes: bytes.slice(), mtime: this.fs.files.get(path).mtime }];
    });
    try {
      if (!this.store) throw new Error("This browser is not letting the page keep files.");
      await this.store.write(changes);
      this.warned = false;
    } catch (e) {
      for (const path of paths) this.waiting.add(path);
      // Once is enough for settings and recovery copies, but a document
      // that was not kept is always worth saying.
      if (!this.warned || paths.some((p) => p.startsWith(`${DOCUMENTS}/`))) {
        this.warned = true;
        tell("Quill could not keep this in the browser.", `${e.message ?? e}\n\nSave a copy to this device so nothing is lost.`);
      }
    }
  }

  /** Give the device a file Quill has just written. */
  async deliver(path) {
    const bytes = this.fs.read(path);
    if (!bytes) return;
    const handle = this.handles.get(path);
    if (handle) {
      try {
        if ((await handle.queryPermission?.({ mode: "readwrite" })) === "prompt") {
          await handle.requestPermission({ mode: "readwrite" });
        }
        const out = await handle.createWritable();
        await out.write(bytes.slice());
        await out.close();
        return;
      } catch (e) {
        console.warn("Quill could not write to the file:", e);
        const again = await choose("Quill could not write to the file on this device.", `${e.message ?? e}\n\nDownload a copy instead?`, ["Download", "Cancel"]);
        if (again !== 0) return;
      }
    }
    download(nameOf(path), bytes);
  }

  /** Take a file from the device and say where Quill finds it. */
  async take(file, handle) {
    const path = `${DEVICE}/${++this.folders}/${file.name.replace(/[/\\]/g, "_")}`;
    this.fs.put(path, new Uint8Array(await file.arrayBuffer()), file.lastModified);
    if (handle) this.handles.set(path, handle);
    return path;
  }

  /** The person's documents in this browser, newest first. */
  kept(extensions) {
    const any = !extensions.length || extensions.includes("*");
    return [...this.fs.files]
      .filter(([path]) => path.startsWith(`${DOCUMENTS}/`) && !isWorking(nameOf(path)))
      .filter(([path]) => any || extensions.includes(extensionOf(path)))
      .sort((a, b) => b[1].mtime - a[1].mtime)
      .map(([path, f]) => ({ path, name: nameOf(path), size: f.size, mtime: f.mtime }));
  }

  // ----- choosing files -----

  /** The Open dialog. Gives the paths chosen, none when it was canceled. */
  open(title, extensions, multiple) {
    const wanted = extensions.includes("*") ? extensions.filter((e) => e !== "*") : extensions;
    return new Promise((done) => {
      const dialog = el("dialog", { className: "files" });
      const finish = (paths) => {
        dialog.close();
        dialog.remove();
        done(paths);
      };
      const rows = el("div", { className: "rows" });
      const draw = () => {
        const kept = this.kept(wanted);
        rows.replaceChildren(
          ...(kept.length
            ? kept.map((doc) => this.row(doc, () => finish([doc.path]), draw))
            : [el("p", { className: "none", textContent: "Nothing is saved in this browser yet." })]),
        );
      };
      draw();
      dialog.append(
        el("h1", { textContent: title }),
        el("h2", { textContent: "In this browser" }),
        rows,
        el("div", { className: "buttons" }, [
          el("button", { textContent: "Cancel", onclick: () => finish([]) }),
          el("button", {
            textContent: "From This Device\u2026",
            className: "default",
            autofocus: true,
            onclick: async () => {
              const paths = await this.fromDevice(wanted, multiple);
              if (paths.length) finish(paths);
            },
          }),
        ]),
      );
      dialog.oncancel = (e) => {
        e.preventDefault();
        finish([]);
      };
      document.body.append(dialog);
      dialog.showModal();
    });
  }

  row(doc, open, redraw) {
    const when = new Date(doc.mtime).toLocaleString([], { dateStyle: "medium", timeStyle: "short" });
    return el("div", { className: "row" }, [
      el("button", { className: "name", onclick: open }, [
        el("span", { textContent: doc.name }),
        el("small", { textContent: `${when}, ${Math.max(1, Math.round(doc.size / 1024))} KB` }),
      ]),
      el("button", {
        textContent: "Download",
        title: `Put a copy of ${doc.name} on this device`,
        onclick: () => download(doc.name, this.fs.read(doc.path)),
      }),
      el("button", {
        textContent: "Delete",
        title: `Delete ${doc.name} from this browser`,
        onclick: async () => {
          const answer = await choose(`Delete \u201c${doc.name}\u201d from this browser?`, "This cannot be undone.", ["Delete", "Cancel"]);
          if (answer !== 0) return;
          this.fs.files.delete(doc.path);
          this.changed(doc.path);
          redraw();
        },
      }),
    ]);
  }

  /** The browser's own file picker. */
  async fromDevice(extensions, multiple) {
    const pictures = extensions.length > 0 && extensions.every((e) => ["png", "jpg", "jpeg", "gif", "bmp", "tif", "tiff", "webp"].includes(e));
    if (window.showOpenFilePicker && !pictures) {
      try {
        const handles = await window.showOpenFilePicker({
          multiple,
          types: extensions.length ? [{ description: "Documents", accept: { "application/octet-stream": extensions.map((e) => `.${e}`) } }] : undefined,
        });
        return Promise.all(handles.map(async (h) => this.take(await h.getFile(), h)));
      } catch (e) {
        if (e.name === "AbortError") return [];
        console.warn("Falling back to a plain file picker:", e);
      }
    }
    const input = el("input", { type: "file", multiple, hidden: true });
    // iPadOS grays out every type it does not know, .qwp among them, so
    // only pictures are asked for by type.
    if (pictures) input.accept = "image/*";
    document.body.append(input);
    const files = await new Promise((done) => {
      input.onchange = () => done([...input.files]);
      input.oncancel = () => done([]);
      input.click();
    });
    input.remove();
    return Promise.all(files.map((f) => this.take(f)));
  }

  /**
   * The Save dialog. `kinds` are [extension, name] pairs. Gives the path to
   * write, or undefined when it was canceled.
   */
  save(title, suggested, kinds) {
    const system = typeof window.showSaveFilePicker === "function";
    const stem = (name) => (kinds.some(([e]) => e === extensionOf(name)) ? name.slice(0, name.lastIndexOf(".")) : name);
    return new Promise((done) => {
      const name = el("input", { type: "text", value: stem(suggested), autocomplete: "off", spellcheck: false });
      const kind = el(
        "select",
        {},
        kinds.map(([extension, label]) => el("option", { value: extension, textContent: `${label} (.${extension})` })),
      );
      if (kinds.some(([e]) => e === extensionOf(suggested))) kind.value = extensionOf(suggested);
      const places = [
        ["browser", "In this browser", "It is here the next time you open Quill in this browser."],
        ["device", "On this device", system ? "Choose the folder next." : "The browser downloads it each time you save."],
      ];
      let place = system ? "device" : "browser";
      const note = el("p", { className: "note" });
      const radios = places.map(([value, label, about]) => {
        const radio = el("input", { type: "radio", name: "place", value, checked: value === place });
        radio.onchange = () => {
          place = value;
          note.textContent = about;
        };
        if (value === place) note.textContent = about;
        return el("label", { className: "place" }, [radio, label]);
      });
      const form = el("form", {}, [
        el("h1", { textContent: title }),
        el("label", {}, ["Name", name]),
        ...(kinds.length > 1 ? [el("label", {}, ["Format", kind])] : []),
        el("fieldset", {}, [el("legend", { textContent: "Save" }), ...radios, note]),
        el("div", { className: "buttons" }, [
          el("button", { type: "button", textContent: "Cancel", onclick: () => finish() }),
          el("button", { type: "submit", textContent: "Save", className: "default" }),
        ]),
      ]);
      const dialog = el("dialog", { className: "files" }, [form]);
      const finish = (path) => {
        dialog.close();
        dialog.remove();
        done(path);
      };
      form.onsubmit = async (e) => {
        e.preventDefault();
        const typed = name.value.trim().replace(/[/\\]/g, "_").replace(/^\.+/, "");
        if (!typed) return name.focus();
        const extension = kinds.length ? kind.value : extensionOf(suggested);
        const full = extension ? `${stem(typed)}.${extension}` : typed;
        const path = place === "browser" ? await this.inBrowser(full) : await this.onDevice(full);
        if (path) finish(path);
      };
      dialog.oncancel = (e) => {
        e.preventDefault();
        finish();
      };
      document.body.append(dialog);
      dialog.showModal();
      name.select();
    });
  }

  async inBrowser(name) {
    const path = `${DOCUMENTS}/${name}`;
    if (this.fs.files.has(path)) {
      const answer = await choose(`\u201c${name}\u201d is already in this browser.`, "Do you want to replace it?", ["Replace", "Cancel"]);
      if (answer !== 0) return undefined;
    }
    return path;
  }

  async onDevice(name) {
    const folder = `${DEVICE}/${++this.folders}`;
    this.fs.mkdirs(folder);
    if (!window.showSaveFilePicker) return `${folder}/${name}`;
    try {
      const extension = extensionOf(name);
      const handle = await window.showSaveFilePicker({
        suggestedName: name,
        types: extension ? [{ accept: { [TYPES[extension] ?? "application/octet-stream"]: [`.${extension}`] } }] : undefined,
      });
      const path = `${folder}/${handle.name}`;
      this.handles.set(path, handle);
      return path;
    } catch (e) {
      if (e.name === "AbortError") return undefined;
      console.warn("Falling back to a download:", e);
      return `${folder}/${name}`;
    }
  }
}

export function download(name, bytes) {
  const url = URL.createObjectURL(new Blob([bytes.slice()], { type: TYPES[extensionOf(name)] ?? "application/octet-stream" }));
  el("a", { href: url, download: name }).click();
  setTimeout(() => URL.revokeObjectURL(url), 60000);
}
