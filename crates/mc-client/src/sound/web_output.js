// The browser client's sound (web_output.rs), on Web Audio. The browser
// decodes and mixes on threads of its own, so sounds do not break up while
// the game keeps the page busy.
//
// Effects are decoded once, at their first play, and kept. Music and records
// are media elements that read their files from the disk as they play.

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
