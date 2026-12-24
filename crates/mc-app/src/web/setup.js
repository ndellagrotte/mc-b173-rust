// The setup page's half of crates/mc-app/src/web/setup.rs: shows the parts of
// #setup in web/index.html and hands over the player's answers.

const setup = document.getElementById("setup");
const message = document.getElementById("setup-message");

// The answer `ask` waits for; null while nothing is asked.
let answer = null;
// navigator.storage.persist()'s promise.
let persisted = null;

function give(value) {
  if (!answer) return;
  // Asked at a click or a drop, because Firefox puts the question to the
  // player and wants a reason for it.
  persisted ??= Promise.resolve(navigator.storage.persist?.()).catch(() => false);
  const a = answer;
  answer = null;
  a(value);
}

function show(stage, text) {
  setup.hidden = false;
  setup.dataset.stage = stage;
  message.textContent = text;
}

// Anywhere on the page: a file dropped beside the box would otherwise
// replace the page.
document.addEventListener("dragover", (e) => {
  if (!setup.hidden) e.preventDefault();
});
document.addEventListener("drop", (e) => {
  if (setup.hidden) return;
  e.preventDefault();
  const file = e.dataTransfer.files[0];
  if (file) give(file);
});
for (const input of setup.querySelectorAll("input[type=file]")) {
  input.addEventListener("change", () => {
    const file = input.files[0];
    input.value = ""; // so that the same file can be chosen again
    if (file) give(file);
  });
}
for (const button of setup.querySelectorAll("button")) {
  button.addEventListener("click", () => give(button.value || null));
}

// Shows a stage of the page and waits for a file, or for a button: its value,
// or null if it has none.
export function ask(stage, text) {
  show(stage, text);
  return new Promise((resolve) => (answer = resolve));
}

// Shows what is going on, and lets the browser draw it.
export function busy(text) {
  show("busy", text);
  return new Promise((resolve) => setTimeout(resolve, 30));
}

// Waits for the player's answer to the browser's question about keeping the
// files. Reloading would take the question away; a player who ignores it is
// not kept waiting for ever.
export function persist_answered() {
  return Promise.race([persisted, new Promise((resolve) => setTimeout(resolve, 15000))]);
}

// The bytes at `url`, if they come within `ms` milliseconds.
export async function fetch_within(url, ms) {
  const response = await fetch(url, { signal: AbortSignal.timeout(ms) });
  if (!response.ok) throw new Error(`the server answered ${response.status}`);
  return response.arrayBuffer();
}

// Loads the page again, without `?setup`.
export function reload() {
  const url = new URL(location.href);
  url.searchParams.delete("setup");
  url.hash = "";
  location.replace(url);
}
