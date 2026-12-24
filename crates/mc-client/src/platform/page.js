// What the storage, the world screens and the frame-rate limit need of the page
// (crates/mc-client/src/platform/web_storage.rs, web.rs).

// ---- animation frames ---------------------------------------------------------
//
// The game draws and runs in animation frames, and a page that is being hidden
// or left gets no more of them. So the callbacks that wait for the next frame
// are kept here, to be run at once then: the game saves in that frame.
//
// The frame-rate limit is here too. A timer of the event loop would do, but
// then there would often be no callback waiting.

const nextFrame = window.requestAnimationFrame.bind(window);
const cancelFrame = window.cancelAnimationFrame.bind(window);
// By the id given out: the callback and the browser's own id.
const waiting = new Map();
let lastId = 0;
let leaving = false;
// The least time between two frames, and when the next one is due.
let interval = 0;
let due = 0;

window.requestAnimationFrame = (callback) => {
  const id = ++lastId;
  const wait = { callback };
  const step = (time) => {
    // Displays are a little early at times.
    if (interval && time < due - 1) {
      wait.frame = nextFrame(step);
      return;
    }
    due = Math.max(due + interval, time);
    waiting.delete(id);
    callback(time);
  };
  wait.frame = nextFrame(step);
  waiting.set(id, wait);
  return id;
};
window.cancelAnimationFrame = (id) => {
  const wait = waiting.get(id);
  if (wait) cancelFrame(wait.frame);
  waiting.delete(id);
};

// Leaves out animation frames to have at most `rate` a second; 0: no limit.
export function limit_frames(rate) {
  interval = rate ? 1000 / rate : 0;
}

function lastFrame() {
  leaving = true;
  for (const [id, { callback }] of [...waiting]) {
    window.cancelAnimationFrame(id);
    callback(performance.now());
  }
}

// Whether the page has been hidden, or is about to be left, since the last
// call.
export function take_leaving() {
  const was = leaving;
  leaving = false;
  return was;
}

// Saves when the page is hidden or left, and asks the player to stay while
// `unsaved()`.
export function watch_leaving(unsaved) {
  document.addEventListener("visibilitychange", () => {
    if (document.hidden) lastFrame();
  });
  window.addEventListener("beforeunload", (e) => {
    try {
      lastFrame();
    } finally {
      if (unsaved()) e.preventDefault();
    }
  });
}

// ---- the rest ---------------------------------------------------------------

// Takes the saves for this tab until it is closed. False when another tab
// keeps them; a page that is just being reloaded gives them up in time.
export function lock_saves() {
  return new Promise((resolve) => {
    const patience = new AbortController();
    const timer = setTimeout(() => patience.abort(), 3000);
    navigator.locks
      .request("mc_b173", { signal: patience.signal }, () => {
        clearTimeout(timer);
        resolve(true);
        return new Promise(() => {});
      })
      .catch(() => resolve(false));
  });
}

// Shows a line over the game; an empty one goes away.
export function notice(text) {
  document.getElementById("notice").textContent = text;
}

// Lets the player choose a file: a promise of it, or of null.
export function pick_file(accept) {
  document.getElementById("picked-file")?.remove();
  const input = document.createElement("input");
  input.id = "picked-file";
  input.type = "file";
  input.accept = accept;
  input.hidden = true;
  document.body.append(input);
  return new Promise((resolve) => {
    const done = () => {
      input.remove();
      resolve(input.files[0] ?? null);
    };
    input.addEventListener("change", done);
    input.addEventListener("cancel", done);
    input.click();
  });
}

// ---- scripts ----------------------------------------------------------------
//
// The browser tests (tests/web) set window.mcScript before the page loads: a
// script (crates/mc-client/README.md) that may also have `world`, `seed` and
// `username`. The address cannot carry one: a link could then play with a
// visitor's worlds. What the script writes is kept in window.mcScriptOutput.

export function page_script() {
  if (!window.mcScript) return undefined;
  window.mcScriptOutput = { files: new Map(), done: false };
  return JSON.stringify(window.mcScript);
}

export function script_output(path, bytes) {
  // A copy: `bytes` is a view of the game's memory.
  window.mcScriptOutput.files.set(path, bytes.slice());
}

export function script_done() {
  window.mcScriptOutput.done = true;
}

export function sleep(ms) {
  return new Promise((resolve) => setTimeout(resolve, ms));
}
