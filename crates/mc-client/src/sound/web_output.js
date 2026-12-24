// The browser client's sound (web_output.rs), on Web Audio. The browser
// decodes and mixes on threads of its own, so sounds do not break up while
// the game keeps the page busy.
//
// Effects are decoded once, at their first play, and kept. Music and records
// are media elements that read their files from the disk as they play.
//
// Mojang's sounds are media elements too, effects included. Mojang's server
// lets a page keep and play its files but not read them, so they cannot go
// through Web Audio, which would be silent: they have a volume but no pan.

// ---- the permission to make sound ---------------------------------------------
//
// Browsers stay silent until the player has clicked or pressed a key. The
// context is made then.

let context = null;
// When it was last asked to run.
let asked = 0;
// Those who wait for a click or a key.
let waiting = [];

function wake() {
  if (context?.state !== "running") {
    context ??= new AudioContext();
    asked = performance.now();
    context.resume().catch(() => {});
  }
  const ready = waiting;
  waiting = [];
  for (const go of ready) go();
}
for (const type of ["pointerdown", "pointerup", "keydown", "keyup"]) {
  window.addEventListener(type, wake, { capture: true });
}

const click = () => new Promise((resolve) => waiting.push(resolve));

// ---- playing sounds -------------------------------------------------------------

// By the id the game gives them: { gain, pan, set, stop, position }, where the
// functions come once the sound has started.
const sounds = new Map();
// The ids of those that have ended by themselves since the game last asked.
let ended = [];
// Effects by name: promises of their audio.
const decoded = new Map();

// The end of a sound, or of the attempt to play it.
function end(id, name, error) {
  if (!sounds.delete(id)) return;
  ended.push(id);
  if (error) console.warn(`sound: cannot play ${name}: ${error.message ?? error}`);
}

// Changes of the volume take about 10 ms, so that they do not click.
const smooth = (param, value) => param.setTargetAtTime(value, context.currentTime, 0.003);

// Connects `source` to the output at the sound's gain, and at its pan if it is
// mono. Returns what changes them, and what disconnects it.
function connect(source, mono, sound) {
  // The law of kira, which the native client used (its `Frame::panned`): 1 on both sides in the
  // middle, and the same power everywhere.
  const values = mono
    ? () => [sound.gain * Math.sqrt(1 - sound.pan), sound.gain * Math.sqrt(1 + sound.pan)]
    : () => [sound.gain];
  const gains = values().map((value) => new GainNode(context, { gain: value }));
  let output = gains[0];
  if (mono) {
    output = new ChannelMergerNode(context, { numberOfInputs: 2 });
    gains.forEach((gain, side) => gain.connect(output, 0, side));
  }
  for (const gain of gains) source.connect(gain);
  output.connect(context.destination);
  return {
    set: () => values().forEach((value, i) => smooth(gains[i].gain, value)),
    fade: () => gains.forEach((gain) => smooth(gain.gain, 0)),
    disconnect: () => {
      source.disconnect();
      output.disconnect();
    },
  };
}

// Whether the game has to hand over an effect's file with `load_effect` before
// it can be played.
export function needs_effect(name) {
  return context !== null && !decoded.has(name);
}

// Decodes the OGG file of the effect `name`.
export function load_effect(name, file) {
  // A copy: the file is in the game's memory.
  const audio = context.decodeAudioData(file.slice().buffer);
  audio.catch(() => {}); // told at every play
  decoded.set(name, audio);
}

// Plays an effect. It counts as ended at once if nothing can be heard: before
// the first click, or without a working output.
export async function play_effect(id, name, gain, pan, pitch) {
  const dead = context?.state !== "running" && performance.now() - asked > 1000;
  if (!context || dead) {
    ended.push(id);
    return;
  }
  const sound = { gain, pan };
  sounds.set(id, sound);
  try {
    const buffer = await decoded.get(name);
    if (!sounds.has(id)) return;
    const source = new AudioBufferSourceNode(context, { buffer, playbackRate: pitch });
    const wires = connect(source, buffer.numberOfChannels === 1, sound);
    source.onended = () => {
      wires.disconnect();
      end(id, name);
    };
    source.start();
    sound.set = wires.set;
    sound.stop = () => {
      wires.fade();
      source.stop(context.currentTime + 0.02);
    };
  } catch (e) {
    end(id, name, e);
  }
}

// Plays a music track or a record: `file` is a promise of its OGG file. Before
// the first click it waits.
export async function play_track(id, name, file, gain, pan, pitch) {
  const sound = { gain, pan };
  sounds.set(id, sound);
  let url = null;
  let wires = null;
  const element = new Audio();
  const clean = () => {
    element.pause();
    element.removeAttribute("src");
    wires?.disconnect();
    if (url) URL.revokeObjectURL(url);
  };
  try {
    file = await file;
    // The first page of an OGG file ends with the first Vorbis header: 28
    // bytes, "\1vorbis", the version in 4 bytes, the number of channels.
    const start = new Uint8Array(await file.slice(0, 40).arrayBuffer());
    while (!context && sounds.has(id)) await click();
    if (!sounds.has(id)) return;

    url = URL.createObjectURL(file.slice(0, file.size, "audio/ogg"));
    element.src = url;
    // The pitch is to change with the rate.
    element.preservesPitch = false;
    element.defaultPlaybackRate = element.playbackRate = pitch;
    wires = connect(new MediaElementAudioSourceNode(context, { mediaElement: element }), start[39] === 1, sound);
    const finish = (error) => {
      if (sounds.has(id)) clean();
      end(id, name, error);
    };
    element.onended = () => finish();
    element.onerror = () => finish(element.error ?? "unknown error");
    sound.set = wires.set;
    sound.position = () => element.currentTime;
    sound.stop = () => {
      wires.fade();
      setTimeout(clean, 20);
    };
    while (sounds.has(id)) {
      try {
        await element.play();
        return;
      } catch (e) {
        if (e.name !== "NotAllowedError") throw e;
        await click();
      }
    }
  } catch (e) {
    if (sounds.has(id)) clean();
    end(id, name, e);
  }
}

// ---- Mojang's sounds, kept in this browser -------------------------------------------
//
// They are downloaded once into a cache, from which web/sounds-worker.js plays
// them. A file that is not there is played from Mojang's server. Files are named
// by their address at Mojang throughout.

const CACHE = "mojang-sounds";
// Chromium counts about 7 MB for every file a page cannot read, whatever its
// size, so as not to give that away. This much is left for the worlds.
const KEEP_FREE = 1e9;
// So many failures in a row end a download: the next start goes on with it.
const MAX_FAILURES = 3;

// The cache, once it is known that sounds in it can be played.
let cache = null;
// The files in it.
const stored = new Set();
// The files that this browser cannot play from the cache. Firefox asks for the
// end of files of more than about 1.1 MB at their own address, past the service
// worker, and fails. Remembered for as long as the browser stays the same.
const REFUSED = "mojang-sounds-refused";
let refused = new Set();

function load_refused() {
  try {
    const { browser, files } = JSON.parse(localStorage.getItem(REFUSED));
    if (browser === navigator.userAgent) refused = new Set(files);
  } catch {
    // There are none.
  }
}

function refuse(url) {
  refused.add(url);
  const files = { browser: navigator.userAgent, files: [...refused] };
  localStorage.setItem(REFUSED, JSON.stringify(files));
}

const hash_of = (url) => url.slice(url.lastIndexOf("/") + 1);
const local_address = (url) => new URL(`sounds/${hash_of(url)}`, document.baseURI).href;

// Downloads a file into the cache `into`. The page is not told whether the
// server sent the file or an error; that shows when it is played.
async function download(into, url) {
  const signal = AbortSignal.timeout(60_000);
  await into.put(url, await fetch(url, { mode: "no-cors", credentials: "omit", signal }));
}

// Whether a media element can play what is at `address`: "ready", "error", or
// "slow" if that is still open after some seconds.
async function try_out(address) {
  const element = new_element(address);
  const answer = await loaded(element, 5000);
  discard(element);
  return answer;
}

async function has_room() {
  const { usage = 0, quota = Infinity } = await navigator.storage.estimate();
  return quota - usage > KEEP_FREE;
}

// Makes the cache ready, with `sample` as the file to try it with. If that does
// not work, as in a private window, all is played from Mojang's server. The game
// waits for this, but not for ever: then the cache is used from when it is ready.
let opening = null;
export function open_cache(sample) {
  opening ??= try_cache(sample);
  const too_long = new Promise((resolve) => setTimeout(() => resolve(false), 8000));
  return Promise.race([opening, too_long]);
}

async function try_cache(sample) {
  try {
    const workers = navigator.serviceWorker;
    const registration = await workers.register(new URL("sounds-worker.js", document.baseURI));
    if (!workers.controller) {
      const controlled = new Promise((resolve, reject) => {
        workers.addEventListener("controllerchange", resolve, { once: true });
        setTimeout(() => reject(new Error("the service worker does not start")), 5000);
      });
      registration.active?.postMessage("claim");
      await controlled;
    }
    const opened = await caches.open(CACHE);
    const urls = (await opened.keys()).map((request) => request.url);
    if (!urls.includes(sample)) {
      if (!(await has_room())) throw new Error("there is too little room");
      await download(opened, sample);
      urls.push(sample);
    }
    if ((await try_out(local_address(sample))) !== "ready") {
      await opened.delete(sample);
      throw new Error("they cannot be played from there");
    }
    for (const url of urls) stored.add(url);
    load_refused();
    cache = opened;
    return true;
  } catch (e) {
    console.warn(`sound: the sounds are not kept in this browser: ${e.message ?? e}`);
    return false;
  }
}

// Downloads those of `urls` that are not in the cache, `at_once` at a time, and
// tries them out if `check` is set. False if it gave up before the end.
export async function download_sounds(urls, at_once, check) {
  if (!cache) return false;
  const missing = (url) => !stored.has(url) && !refused.has(url);
  const left = [...new Set(urls)].filter(missing).reverse();
  let failures = 0;
  const work = async () => {
    while (left.length && failures < MAX_FAILURES) {
      const url = left.pop();
      try {
        if (!(await has_room())) throw new Error("there is too little room");
        await download(cache, url);
        failures = 0;
        if (check && (await try_out(local_address(url))) === "error") {
          refuse(url);
          await cache.delete(url);
        } else {
          stored.add(url);
        }
      } catch (e) {
        if (++failures === MAX_FAILURES) console.warn(`sound: download stopped: ${e.message ?? e}`);
      }
    }
  };
  await Promise.all(Array.from({ length: at_once }, work));
  return failures < MAX_FAILURES;
}

// Deletes the kept sounds.
export async function clear_cache() {
  cache = opening = null;
  stored.clear();
  await globalThis.caches?.delete(CACHE).catch(() => {});
}

// Takes a file that cannot be played out of the cache.
function forget(url) {
  stored.delete(url);
  cache?.delete(url).catch(() => {});
}

// ---- playing Mojang's sounds ---------------------------------------------------------

// Elements of effects that are not playing, by address, to be used again: a new
// one would take longer to start. The address used longest ago comes first.
const idle = new Map();
let idle_count = 0;
// More than all the effects the game has a use for.
const MAX_IDLE = 300;
// An effect that has not started after this long is left out: late, it would
// not belong to anything.
const MAX_DELAY_MS = 1000;
// The files whose failure has been told.
const told = new Set();

function new_element(address) {
  const element = new Audio();
  element.preload = "auto";
  element.src = address;
  return element;
}

// An element for the file `url`, from the cache if it is there.
function element_for(url) {
  const kept = stored.has(url);
  const element = new_element(kept ? local_address(url) : url);
  element.kept = kept;
  return element;
}

// Waits until the element is "ready" to play to the end or has an "error", or
// is too "slow" for `ms` milliseconds.
async function loaded(element, ms) {
  const answer = await new Promise((resolve) => {
    element.oncanplaythrough = () => resolve("ready");
    element.onerror = () => resolve("error");
    setTimeout(() => resolve("slow"), ms);
  });
  element.oncanplaythrough = element.onerror = null;
  return answer;
}

function keep(url, element) {
  const elements = idle.get(url) ?? [];
  idle.delete(url);
  idle.set(url, elements);
  elements.push(element);
  if (++idle_count > MAX_IDLE) {
    const [oldest, others] = idle.entries().next().value;
    discard(others.shift());
    if (!others.length) idle.delete(oldest);
    idle_count--;
  }
}

function take(url) {
  const elements = idle.get(url);
  if (!elements) return element_for(url);
  const element = elements.pop();
  if (!elements.length) idle.delete(url);
  idle_count--;
  element.reused = true;
  return element;
}

// Ends the element's download as well.
function discard(element) {
  element.removeAttribute("src");
  element.load();
}

// Loads effects ahead of their first play, a few at a time: those of `effects`
// that are in the cache, and all of `common`.
export async function preload_remote(effects, common) {
  const urls = new Set([...common, ...effects.filter((url) => stored.has(url))]);
  const left = [...urls].filter((url) => !idle.has(url)).reverse();
  const load = async () => {
    for (let url; (url = left.pop()); ) {
      const element = element_for(url);
      const answer = await loaded(element, 10_000);
      if (answer === "ready") {
        keep(url, element);
      } else {
        if (element.kept && answer === "error") forget(url);
        discard(element);
      }
    }
  };
  await Promise.all(Array.from({ length: 6 }, load));
}

// Plays the sound at `url`. As with the others, before the first click an
// effect counts as ended, and a track waits. `anew`: not with an idle element.
export async function play_remote(id, name, url, gain, pitch, streaming, anew = false) {
  if (!streaming && !context) {
    ended.push(id);
    return;
  }
  const sound = { gain };
  sounds.set(id, sound);
  const element = streaming || anew ? element_for(url) : take(url);
  let late = 0;
  let released = false;
  const release = () => {
    if (released) return;
    released = true;
    clearTimeout(late);
    element.onended = element.onerror = null;
    element.pause();
    if (streaming || element.error) {
      discard(element);
    } else {
      element.currentTime = 0;
      keep(url, element);
    }
  };
  const finish = (error) => {
    if (released) return;
    const again = error && element.kept && sounds.get(id) === sound;
    release();
    if (again) {
      // Chromium empties elements that have been idle for half a minute, and
      // cannot fill them again from the cache: a new one can. If it was new, the
      // cache does not have the file as it should be: then from Mojang's server.
      if (!element.reused) forget(url);
      play_remote(id, name, url, sound.gain, pitch, streaming, true);
      return;
    }
    const news = error && !told.has(url);
    if (error) told.add(url);
    end(id, name, news ? error : undefined);
  };
  element.onended = () => finish();
  element.onerror = () => finish(element.error ?? "unknown error");
  // The pitch is to change with the rate.
  element.preservesPitch = false;
  element.defaultPlaybackRate = element.playbackRate = pitch;
  element.volume = gain;
  sound.set = () => (element.volume = sound.gain);
  sound.position = () => element.currentTime;
  sound.stop = () => {
    element.volume = 0;
    setTimeout(release, 20);
  };
  if (!streaming) late = setTimeout(() => finish(), MAX_DELAY_MS);
  while (sounds.get(id) === sound) {
    try {
      await element.play();
      clearTimeout(late);
      return;
    } catch (e) {
      // Stopped before it had started, or started again.
      if (sounds.get(id) !== sound) return;
      if (e.name !== "NotAllowedError" || !streaming) return finish(e);
      await click();
    }
  }
}

// ---- all sounds -------------------------------------------------------------------

// Changes the gain and the pan of a sound.
export function set_levels(id, gain, pan) {
  const sound = sounds.get(id);
  if (!sound) return;
  sound.gain = gain;
  sound.pan = pan;
  sound.set?.();
}

// Stops a sound. For a track, returns the position in seconds.
export function stop(id) {
  const sound = sounds.get(id);
  sounds.delete(id);
  const position = sound?.position?.();
  sound?.stop?.();
  return position;
}

// The sounds that have ended by themselves since the last call.
export function take_ended() {
  const taken = ended;
  ended = [];
  return taken;
}
