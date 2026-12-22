// What the game needs of the page for the mouse, the wheel, the clipboard and
// the full screen (crates/mc-client/src/platform/web_input.rs). The windowing
// library passes on keys, buttons and motion, but not these.

const canvas = () => document.getElementById("game");

// ---- the mouse ----------------------------------------------------------------
//
// The browser may refuse the pointer lock, and it takes it back when the player
// presses Esc, a key it then keeps to itself. The game has to know of both.

const FREE = 0, HELD = 1, LOST = 2, REFUSED = 3;
let wanted = false;
// LOST or REFUSED until the game has asked.
let news = FREE;

const held = () => document.pointerLockElement !== null;

function request() {
  if (!wanted || held()) return;
  try {
    // A promise in some browsers. The events tell the same in all of them.
    canvas().requestPointerLock()?.catch?.(() => {});
  } catch {
    refused();
  }
}

function refused() {
  if (!wanted || held()) return;
  // Chrome refuses for about a second after the player pressed Esc. A click
  // counts for longer than that, so trying again helps.
  if (navigator.userActivation?.isActive) {
    setTimeout(request, 200);
  } else {
    wanted = false;
    news = REFUSED;
  }
}

document.addEventListener("pointerlockerror", refused);
document.addEventListener("pointerlockchange", () => {
  if (held()) {
    // Too late: the game has opened a screen in the meantime.
    if (!wanted) document.exitPointerLock();
  } else if (wanted) {
    if (performance.now() < changing) {
      // Firefox lets go of the mouse when it changes to or from the full screen.
      request();
    } else {
      wanted = false;
      news = LOST;
    }
  }
});
// Safari grants the lock only while it handles a click or a key.
for (const type of ["pointerup", "keydown"]) window.addEventListener(type, request);

// Takes the mouse for the game, or gives it back. Called in every frame.
export function capture_mouse(on) {
  if (on === wanted) return;
  wanted = on;
  if (on) request();
  else if (held()) document.exitPointerLock();
}

// How the capture stands. LOST and REFUSED are told once.
export function mouse_state() {
  if (news === FREE) return held() ? HELD : FREE;
  const state = news;
  news = FREE;
  return state;
}

// Shows how to give the mouse to the game, while it has none.
export function capture_hint(shown) {
  document.getElementById("capture-hint").hidden = !shown;
}

// The side buttons would leave the page.
for (const type of ["mousedown", "mouseup", "auxclick"]) {
  window.addEventListener(type, (e) => {
    if (e.button >= 3) e.preventDefault();
  });
}

// ---- the wheel ----------------------------------------------------------------
//
// `deltaY` has another size in every browser. `wheelDeltaY` is 120 for a notch
// in all of them, and proportionally less for a touchpad.

let turns = [];

window.addEventListener(
  "wheel",
  (e) => {
    if (e.target !== canvas()) return;
    // Some browsers turn it sideways while Shift, the sneak key, is held.
    const delta = e.wheelDeltaY || (e.shiftKey ? e.wheelDeltaX : 0);
    if (delta) turns.push(delta, e.timeStamp);
  },
  { passive: true },
);

// The turns since the last call: size and time in milliseconds, in turn.
export function take_wheel() {
  const taken = turns;
  turns = [];
  return taken;
}

// ---- pasting --------------------------------------------------------------------
//
// Reading the clipboard makes browsers ask the player, but a paste event brings
// the text along. It comes only if nobody prevents Ctrl+V, as the windowing
// library does with every key. So that key is kept from it, unless the player is
// in the world, where there is nothing to paste into.

let pasting = false;
let pasted = null;

window.addEventListener(
  "keydown",
  (e) => {
    if (wanted || e.target !== canvas() || e.altKey || !(e.ctrlKey || e.metaKey)) return;
    // By the letter, or by the place of the key where it types another script.
    const v = /^[a-z]$/i.test(e.key) ? e.key.toLowerCase() === "v" : e.code === "KeyV";
    if (!v) return;
    pasting = true;
    e.stopPropagation();
  },
  { capture: true },
);
document.addEventListener("paste", (e) => {
  // Not a middle click, which pastes too on Linux.
  if (!pasting) return;
  pasting = false;
  e.preventDefault();
  pasted = e.clipboardData?.getData("text/plain") ?? null;
});

export function take_pasted() {
  const text = pasted;
  pasted = null;
  return text ?? undefined;
}

// ---- keys and buttons that are never released -----------------------------------

let letGo = false;

window.addEventListener("blur", () => (letGo = true));
window.addEventListener("keyup", (e) => {
  // macOS does not tell when a key is released while Command is held.
  if (e.key === "Meta") letGo = true;
});

// Whether everything held counts as released since the last call.
export function take_let_go() {
  const was = letGo;
  letGo = false;
  return was;
}

// ---- the full screen --------------------------------------------------------------

let full = false;
let fullEnded = false;
// Until when a lost lock comes from a change the game has asked for.
let changing = 0;

// Esc, so that it reaches the game, and the keys that close the page or open
// another when Ctrl is held. Holding Esc still leaves the full screen.
const LOCKED_KEYS = ["Escape", "KeyW", "KeyN", "KeyT"];

// Changes to or from the full screen. Called in every frame.
export function set_fullscreen(on) {
  if (on === full) return;
  full = on;
  if (on === (document.fullscreenElement !== null)) return;
  changing = performance.now() + 1000;
  if (on) {
    // The whole page, so that its notices show too.
    document.documentElement
      .requestFullscreen({ navigationUI: "hide" })
      .then(() => navigator.keyboard?.lock?.(LOCKED_KEYS))
      .catch(() => {
        if (document.fullscreenElement === null) ended();
      });
  } else {
    navigator.keyboard?.unlock?.();
    document.exitFullscreen().catch(() => {});
  }
}

function ended() {
  if (full) fullEnded = true;
  full = false;
}

document.addEventListener("fullscreenchange", () => {
  if (document.fullscreenElement === null) ended();
});

// Whether the player or the browser has left the full screen, or refused it,
// since the last call.
export function take_fullscreen_ended() {
  const was = fullEnded;
  fullEnded = false;
  return was;
}
