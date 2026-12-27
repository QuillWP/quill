// The system calls Rust's standard library makes, answered from files kept
// in memory. files.js decides which of them outlive the page.

const OK = 0, BADF = 8, EXIST = 20, INVAL = 28, ISDIR = 31, NOENT = 44, NOSYS = 52, NOTDIR = 54, NOTEMPTY = 55;
const DIRECTORY = 3, REGULAR = 4, TERMINAL = 2;

/** Thrown to unwind Quill when it asks to end. */
export class Exit extends Error {
  constructor(code) {
    super(`Quill ended with ${code}`);
    this.code = code;
  }
}

/** Files by their full path. A folder is in `dirs`, a file in `files`. */
export class FileSystem {
  constructor() {
    this.files = new Map();
    this.dirs = new Set(["/"]);
    /** Told the path of each file written, renamed into place or removed. */
    this.changed = () => {};
  }

  /** Make `path` and every folder above it. */
  mkdirs(path) {
    let at = "";
    for (const part of path.split("/").filter(Boolean)) {
      at += `/${part}`;
      this.dirs.add(at);
    }
  }

  put(path, bytes, mtime = Date.now()) {
    this.mkdirs(path.slice(0, path.lastIndexOf("/")));
    this.files.set(path, { bytes, size: bytes.length, mtime, ino: nextInode++ });
  }

  /** A file's contents, or undefined when there is none. */
  read(path) {
    const f = this.files.get(path);
    return f && f.bytes.subarray(0, f.size);
  }

  /** The names in a folder, and which of them are folders. */
  list(path) {
    const prefix = path === "/" ? "/" : `${path}/`;
    const out = new Map();
    for (const [set, kind] of [[this.dirs, DIRECTORY], [this.files.keys(), REGULAR]]) {
      for (const p of set) {
        if (p.startsWith(prefix) && p !== "/" && !p.slice(prefix.length).includes("/")) {
          out.set(p.slice(prefix.length), kind);
        }
      }
    }
    return [...out];
  }
}

let nextInode = 1;

/** `path` from folder `base`, with "." and ".." worked out. */
function resolve(base, path) {
  const out = [];
  for (const part of (path.startsWith("/") ? path : `${base}/${path}`).split("/")) {
    if (part === "..") out.pop();
    else if (part && part !== ".") out.push(part);
  }
  return `/${out.join("/")}`;
}

/**
 * The `wasi_snapshot_preview1` module. `memory` gives the program's memory,
 * which moves when it grows, so it is asked for each time.
 */
export function wasi({ fs, args, env, memory }) {
  const utf8 = new TextEncoder();
  const text = new TextDecoder();
  const view = () => new DataView(memory().buffer);
  const bytes = (at, len) => new Uint8Array(memory().buffer, at, len);
  const string = (at, len) => text.decode(bytes(at, len).slice());
  const now = () => BigInt(Math.round((performance.timeOrigin + performance.now()) * 1000)) * 1000n;

  // 0 to 2 are the console, 3 is the root folder.
  const open = new Map([[3, { path: "/", dir: true }]]);
  let nextFd = 4;
  let line = ["", "", ""];

  const list = (items) => items.map((s) => utf8.encode(`${s}\0`));
  const sizes = (items) => (count, size) => {
    const all = list(items);
    view().setUint32(count, all.length, true);
    view().setUint32(size, all.reduce((n, b) => n + b.length, 0), true);
    return OK;
  };
  const strings = (items) => (pointers, buffer) => {
    for (const b of list(items)) {
      view().setUint32(pointers, buffer, true);
      bytes(buffer, b.length).set(b);
      pointers += 4;
      buffer += b.length;
    }
    return OK;
  };
  const vectors = function* (at, count) {
    for (let i = 0; i < count; i++) {
      yield bytes(view().getUint32(at + i * 8, true), view().getUint32(at + i * 8 + 4, true));
    }
  };

  function readAt(f, at, iovs, count, out) {
    let done = 0;
    for (const to of vectors(iovs, count)) {
      const part = f.bytes.subarray(at + done, Math.min(f.size, at + done + to.length));
      to.set(part);
      done += part.length;
    }
    view().setUint32(out, done, true);
    return done;
  }

  function writeAt(f, at, iovs, count, out) {
    let done = 0;
    for (const from of vectors(iovs, count)) {
      const end = at + done + from.length;
      if (end > f.bytes.length) {
        const bigger = new Uint8Array(Math.max(end, f.bytes.length * 2, 4096));
        bigger.set(f.bytes.subarray(0, f.size));
        f.bytes = bigger;
      }
      f.bytes.set(from, at + done);
      f.size = Math.max(f.size, end);
      done += from.length;
    }
    f.mtime = Date.now();
    view().setUint32(out, done, true);
    return done;
  }

  function stat(path, out) {
    const f = fs.files.get(path);
    if (!f && !fs.dirs.has(path)) return NOENT;
    const v = view();
    bytes(out, 64).fill(0);
    v.setBigUint64(out + 8, BigInt(f ? f.ino : 0), true);
    v.setUint8(out + 16, f ? REGULAR : DIRECTORY);
    v.setBigUint64(out + 24, 1n, true);
    v.setBigUint64(out + 32, BigInt(f ? f.size : 0), true);
    const time = BigInt(Math.round(f ? f.mtime : 0)) * 1000000n;
    for (const at of [40, 48, 56]) v.setBigUint64(out + at, time, true);
    return OK;
  }

  const at = (fd, path, len) => {
    const dir = open.get(fd);
    return dir && resolve(dir.path, string(path, len));
  };

  const calls = {
    args_sizes_get: sizes(args),
    args_get: strings(args),
    environ_sizes_get: sizes(env),
    environ_get: strings(env),

    clock_res_get(_clock, out) {
      view().setBigUint64(out, 1000n, true);
      return OK;
    },
    clock_time_get(clock, _precision, out) {
      const time = clock === 0 ? now() : BigInt(Math.round(performance.now() * 1e6));
      view().setBigUint64(out, time, true);
      return OK;
    },
    random_get(at, len) {
      for (let done = 0; done < len; done += 65536) {
        crypto.getRandomValues(bytes(at + done, Math.min(65536, len - done)));
      }
      return OK;
    },
    sched_yield: () => OK,
    // A page cannot sleep, so every wait is over at once.
    poll_oneoff(subscriptions, events, count, out) {
      for (let i = 0; i < count; i++) {
        bytes(events + i * 32, 32).fill(0);
        view().setBigUint64(events + i * 32, view().getBigUint64(subscriptions + i * 48, true), true);
        view().setUint8(events + i * 32 + 10, view().getUint8(subscriptions + i * 48 + 8));
      }
      view().setUint32(out, count, true);
      return OK;
    },
    proc_exit(code) {
      throw new Exit(code);
    },

    fd_prestat_get(fd, out) {
      if (fd !== 3) return BADF;
      view().setUint32(out, 0, true);
      view().setUint32(out + 4, 1, true);
      return OK;
    },
    fd_prestat_dir_name(_fd, out) {
      bytes(out, 1)[0] = 47;
      return OK;
    },
    fd_fdstat_get(fd, out) {
      const f = open.get(fd);
      if (!f && fd > 2) return BADF;
      bytes(out, 24).fill(0);
      view().setUint8(out, fd <= 2 ? TERMINAL : f.dir ? DIRECTORY : REGULAR);
      view().setUint16(out + 2, f?.append ? 1 : 0, true);
      view().setBigUint64(out + 8, 0x1fffffffn, true);
      view().setBigUint64(out + 16, 0x1fffffffn, true);
      return OK;
    },
    fd_fdstat_set_flags(fd, flags) {
      const f = open.get(fd);
      if (f) f.append = (flags & 1) !== 0;
      return OK;
    },
    fd_filestat_get(fd, out) {
      const f = open.get(fd);
      return f ? stat(f.path, out) : BADF;
    },
    fd_filestat_set_size(fd, size) {
      const f = open.get(fd)?.file;
      if (!f) return BADF;
      const to = new Uint8Array(Number(size));
      to.set(f.bytes.subarray(0, Math.min(f.size, to.length)));
      f.bytes = to;
      f.size = to.length;
      open.get(fd).written = true;
      return OK;
    },
    fd_filestat_set_times: () => OK,
    fd_sync: () => OK,
    fd_datasync: () => OK,
    fd_advise: () => OK,

    fd_write(fd, iovs, count, out) {
      if (fd === 1 || fd === 2) {
        let done = 0;
        for (const part of vectors(iovs, count)) {
          line[fd] += text.decode(part.slice());
          done += part.length;
        }
        const lines = line[fd].split("\n");
        line[fd] = lines.pop();
        for (const l of lines) console[fd === 2 ? "warn" : "log"](l);
        view().setUint32(out, done, true);
        return OK;
      }
      const f = open.get(fd);
      if (!f?.file) return BADF;
      if (f.append) f.at = f.file.size;
      f.at += writeAt(f.file, f.at, iovs, count, out);
      f.written = true;
      return OK;
    },
    fd_pwrite(fd, iovs, count, offset, out) {
      const f = open.get(fd);
      if (!f?.file) return BADF;
      writeAt(f.file, Number(offset), iovs, count, out);
      f.written = true;
      return OK;
    },
    fd_read(fd, iovs, count, out) {
      const f = open.get(fd);
      if (!f) return BADF;
      if (f.dir) return ISDIR;
      f.at += readAt(f.file, f.at, iovs, count, out);
      return OK;
    },
    fd_pread(fd, iovs, count, offset, out) {
      const f = open.get(fd);
      if (!f?.file) return BADF;
      readAt(f.file, Number(offset), iovs, count, out);
      return OK;
    },
    fd_seek(fd, offset, whence, out) {
      const f = open.get(fd);
      if (!f?.file) return BADF;
      const to = Number(offset) + [0, f.at, f.file.size][whence];
      if (to < 0) return INVAL;
      f.at = to;
      view().setBigUint64(out, BigInt(to), true);
      return OK;
    },
    fd_tell(fd, out) {
      const f = open.get(fd);
      if (!f?.file) return BADF;
      view().setBigUint64(out, BigInt(f.at), true);
      return OK;
    },
    fd_close(fd) {
      const f = open.get(fd);
      if (!f) return BADF;
      open.delete(fd);
      if (f.written && fs.files.get(f.path) === f.file) fs.changed(f.path);
      return OK;
    },
    fd_readdir(fd, buffer, size, cookie, out) {
      const f = open.get(fd);
      if (!f) return BADF;
      if (!f.dir) return NOTDIR;
      // One listing for the whole reading, however many calls it takes.
      if (cookie === 0n || !f.names) f.names = fs.list(f.path);
      let used = 0;
      for (let i = Number(cookie); i < f.names.length && used < size; i++) {
        const [name, kind] = f.names[i];
        const encoded = utf8.encode(name);
        const entry = new Uint8Array(24 + encoded.length);
        const v = new DataView(entry.buffer);
        v.setBigUint64(0, BigInt(i + 1), true);
        v.setUint32(16, encoded.length, true);
        v.setUint8(20, kind);
        entry.set(encoded, 24);
        const part = entry.subarray(0, size - used);
        bytes(buffer + used, part.length).set(part);
        used += part.length;
      }
      view().setUint32(out, used, true);
      return OK;
    },

    path_open(fd, _follow, name, len, flags, _rights, _inherited, fdFlags, out) {
      const path = at(fd, name, len);
      if (path === undefined) return BADF;
      const [create, directory, exclusive, truncate] = [1, 2, 4, 8].map((bit) => (flags & bit) !== 0);
      let entry;
      if (fs.dirs.has(path)) {
        if (create && exclusive) return EXIST;
        entry = { path, dir: true };
      } else {
        let file = fs.files.get(path);
        if (file && create && exclusive) return EXIST;
        if (file && directory) return NOTDIR;
        if (!file) {
          if (!create) return NOENT;
          if (!fs.dirs.has(path.slice(0, path.lastIndexOf("/")) || "/")) return NOENT;
          fs.put(path, new Uint8Array(0));
          file = fs.files.get(path);
        }
        if (truncate) {
          file.bytes = new Uint8Array(0);
          file.size = 0;
        }
        entry = { path, file, at: 0, append: (fdFlags & 1) !== 0, written: create || truncate };
      }
      open.set(nextFd, entry);
      view().setUint32(out, nextFd++, true);
      return OK;
    },
    path_filestat_get(fd, _follow, name, len, out) {
      const path = at(fd, name, len);
      return path === undefined ? BADF : stat(path, out);
    },
    path_filestat_set_times: () => OK,
    path_create_directory(fd, name, len) {
      const path = at(fd, name, len);
      if (path === undefined) return BADF;
      if (fs.dirs.has(path) || fs.files.has(path)) return EXIST;
      if (!fs.dirs.has(path.slice(0, path.lastIndexOf("/")) || "/")) return NOENT;
      fs.dirs.add(path);
      return OK;
    },
    path_remove_directory(fd, name, len) {
      const path = at(fd, name, len);
      if (!fs.dirs.has(path)) return NOENT;
      if (fs.list(path).length) return NOTEMPTY;
      fs.dirs.delete(path);
      return OK;
    },
    path_unlink_file(fd, name, len) {
      const path = at(fd, name, len);
      if (fs.dirs.has(path)) return ISDIR;
      if (!fs.files.delete(path)) return NOENT;
      fs.changed(path);
      return OK;
    },
    path_rename(fd, name, len, toFd, toName, toLen) {
      const [from, to] = [at(fd, name, len), at(toFd, toName, toLen)];
      if (fs.dirs.has(from)) return NOSYS;
      const file = fs.files.get(from);
      if (!file) return NOENT;
      if (fs.dirs.has(to)) return ISDIR;
      if (!fs.dirs.has(to.slice(0, to.lastIndexOf("/")) || "/")) return NOENT;
      fs.files.delete(from);
      fs.files.set(to, file);
      fs.changed(from);
      fs.changed(to);
      return OK;
    },
    // There are no links here.
    path_readlink: () => INVAL,
  };
  // Anything else is a call Quill never makes; say so if it does.
  return new Proxy(calls, {
    get: (known, name) =>
      known[name] ??
      (() => {
        console.warn(`Quill made an unknown system call: ${String(name)}`);
        return NOSYS;
      }),
  });
}
