// The boxes the page itself shows, with the browser's own dialog element.

/** An element with these properties and children. */
export function el(tag, properties = {}, children = []) {
  const out = Object.assign(document.createElement(tag), properties);
  out.append(...children);
  return out;
}

/**
 * Ask a question and wait. Gives the index of the button chosen, or -1 when
 * the box was closed with Escape. The first button is the one Return presses.
 */
export function choose(title, body, buttons) {
  return new Promise((done) => {
    const dialog = el("dialog", { className: "ask" });
    const finish = (i) => {
      dialog.close();
      dialog.remove();
      done(i);
    };
    dialog.append(
      el("h1", { textContent: title }),
      ...(body ? [el("p", { textContent: body })] : []),
      el(
        "div",
        { className: "buttons" },
        buttons
          .map((label, i) => el("button", { textContent: label, onclick: () => finish(i), autofocus: i === 0, className: i === 0 ? "default" : "" }))
          .reverse(),
      ),
    );
    dialog.oncancel = (e) => {
      e.preventDefault();
      finish(-1);
    };
    document.body.append(dialog);
    dialog.showModal();
  });
}

export const tell = (title, body) => choose(title, body, ["OK"]);

/**
 * The same question for a browser that cannot hold Quill while the page
 * shows a box: its own plain ones, a button at a time.
 */
export function choosePlain(title, body, buttons) {
  const text = [title, body].filter(Boolean).join("\n\n");
  if (buttons.length < 2) {
    window.alert(text);
    return 0;
  }
  for (let i = 0; i < buttons.length - 1; i++) {
    const last = i === buttons.length - 2;
    const other = last ? buttons[i + 1] : "more choices";
    if (window.confirm(`${text}\n\nOK: ${buttons[i]}\nCancel: ${other}`)) return i;
  }
  return buttons.length - 1;
}

/** A long text to read, such as the licenses. */
export function read(title, body) {
  const dialog = el("dialog", { className: "read" });
  dialog.append(
    el("h1", { textContent: title }),
    el("pre", { textContent: body, tabIndex: 0 }),
    el("div", { className: "buttons" }, [el("button", { textContent: "Done", className: "default", onclick: () => dialog.close() })]),
  );
  dialog.onclose = () => dialog.remove();
  document.body.append(dialog);
  dialog.showModal();
}

/** A notice that covers the page when Quill is no longer running. */
export function ended(title, body, button, action) {
  document.body.append(
    el("div", { className: "ended" }, [
      el("div", {}, [
        el("h1", { textContent: title }),
        el("p", { textContent: body }),
        el("button", { textContent: button, className: "default", onclick: action }),
      ]),
    ]),
  );
}
