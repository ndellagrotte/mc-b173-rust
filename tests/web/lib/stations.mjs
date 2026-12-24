// What the comparison looks at: docs/PARITY_CHECKLIST.md as scripts. The worlds
// and views come from `cargo run --release -p mc-golden --example parity_world`.
import { readFile } from "node:fs/promises";
import { join } from "node:path";

import { readTree } from "./browser.mjs";
import { ROOT } from "./env.mjs";

const wait = (ticks) => ({ action: "wait", ticks });
const inGame = { action: "wait", in_game: true };
const shot = (name) => ({ action: "screenshot", path: `${name}.png` });
const key = (key, ticks = 2) => [{ action: "key_down", key }, wait(ticks), { action: "key_up", key }];
const hold = (button, ticks = 2) => [
  { action: "mouse_down", button },
  wait(ticks),
  { action: "mouse_up", button },
];
const left = (ticks) => hold("left", ticks);
const right = (ticks) => hold("right", ticks);
const times = (n, ticks, what) => Array.from({ length: n }, () => [...what, wait(ticks)]).flat();
const press = (label) => ({ action: "click_button", label });
const screen = (name, ticks = 4) => [wait(ticks), shot(name)];

/** What is done at a view, before its picture is taken. The rest just waits. */
const ACTIONS = {
  st_workbench: right(),
  st_furnace: right(),
  st_dispenser: right(),
  st_bed: [...right(), wait(40)],
  st_sign: [...key("5"), ...right(), wait(4), { action: "type_text", text: "Gate W" }],
  snd_dig: [...key("2"), ...left(60)],
  snd_place: [...key("6"), ...right()],
  snd_walk: key("key.forward", 50),
  snd_door: times(2, 10, right()),
  snd_lever: times(2, 10, right()),
  snd_note: times(3, 10, right()),
  snd_button: [...right(), wait(30)],
  snd_plate: [...key("key.forward", 9), wait(30)],
  snd_bow: [...key("3"), ...times(2, 30, right())],
  snd_tnt: [...right(), wait(280)],
  snd_flint: [...right(), wait(80)],
  snd_record: [...key("8"), ...right(), wait(30)],
  snd_piston: times(2, 15, right()),
  snd_dispenser: [...right(), wait(40)],
  snd_pig: [...key("1"), ...times(6, 12, left())],
  snd_glass: [...key("2"), ...left(30)],
  snd_water: [...key("key.forward", 40)],
  snd_fall: wait(60),
  snd_portal: wait(100),
  snd_portal_walk: [...key("key.forward", 14), wait(130), inGame, wait(40)],
  snd_rain: wait(120),
  snd_lava: wait(100),
  snd_chest: right(),
  snd_fizz: right(),
  snd_pigzombie: [...key("1"), ...times(8, 12, left())],
  snd_slime: wait(140),
  snd_snowball: times(3, 8, right()),
  snd_egg: times(3, 8, right()),
  snd_fishing: [...right(), wait(40)],
  snd_lavamix: [...right(), wait(60)],
  snd_thunder: [wait(60), { action: "spawn_entity", kind: "LightningBolt", ahead: 12 }, wait(60)],
  death: wait(110),
  creeper_swell: wait(60),
};

/** The screens of §5, in two runs. */
const SCREENS = {
  title: [
    wait(20),
    shot("m_title"),
    press("Options..."),
    ...screen("m_options"),
    press("Video Settings..."),
    ...screen("m_video"),
    press("Done"),
    wait(2),
    press("Controls..."),
    ...screen("m_controls"),
    press("Done"),
    wait(2),
    press("Done"),
    wait(2),
    press("Mods and Texture Packs"),
    ...screen("m_texturepacks"),
    press("Done"),
    wait(2),
    press("Singleplayer"),
    ...screen("m_select"),
    { action: "click_slot", index: 0 },
    ...screen("m_selected"),
    press("Rename"),
    ...screen("m_rename"),
    press("Cancel"),
    wait(2),
    { action: "click_slot", index: 0 },
    press("Delete"),
    ...screen("m_delete"),
    press("Cancel"),
    wait(2),
    press("Create New World"),
    ...screen("m_create"),
  ],
  in_game: [
    inGame,
    wait(30),
    // Something for the statistics.
    { action: "look", yaw: 0, pitch: 70 },
    ...key("2"),
    ...left(50),
    { action: "look", yaw: 0, pitch: 22 },
    wait(20),
    ...key("ESCAPE"),
    ...screen("m_pause", 10),
    press("Achievements"),
    ...screen("m_achievements"),
    press("Done"),
    wait(4),
    ...key("ESCAPE"),
    wait(4),
    press("Statistics"),
    ...screen("m_statistics"),
    press("Blocks"),
    ...screen("m_stat_blocks"),
    press("Items"),
    ...screen("m_stat_items"),
    press("Done"),
    wait(2),
    press("Options..."),
    ...screen("m_options_in_game"),
    press("Done"),
    wait(2),
    press("Back to game"),
    wait(10),
    ...key("key.inventory"),
    ...screen("m_inventory", 10),
    ...key("key.inventory"),
    wait(4),
    ...key("F5"),
    ...screen("m_third_person", 10),
    ...key("F5"),
    ...key("F1"),
    ...screen("m_hidden_gui", 10),
    ...key("F1"),
    ...key("F3"),
    ...screen("m_f3", 10),
    ...key("F3"),
    ...key("key.chat"),
    ...screen("m_chat_key", 10),
  ],
  fog: [
    inGame,
    wait(120),
    shot("fog_far"),
    ...["normal", "short", "tiny"].flatMap((d) => [...key("key.fog"), wait(40), shot(`fog_${d}`)]),
  ],
};

/**
 * The runs: `{ name, script, saves, sound }`. `worlds` is what the example
 * wrote. The still views of one world share a few runs and are reached by
 * `set_pos`; whatever has an action starts from a fresh copy of its world.
 */
export async function runs(worlds) {
  const views = JSON.parse(await readFile(join(worlds, "views.json"), "utf8"));
  const trees = {};
  for (const w of ["parity", "parity2", "parity_nether"]) trees[w] = await readTree(join(worlds, w));
  const copy = async (view) => {
    const files = new Map();
    for (const [path, bytes] of trees[view.world]) files.set(`${view.name}/${path}`, bytes);
    const level = join(worlds, "views", view.name, "level.dat");
    return files.set(`${view.name}/level.dat`, await readFile(level));
  };
  const all = [];
  const add = (name, world, actions, saves, sound = false) =>
    all.push({ name, sound, saves, script: { world, username: "parity", actions } });

  // Mobs far from the player vanish, so theirs are fresh copies too.
  const still = (v) => !ACTIONS[v.name] && !/^(edge|nether|snd_pickup|zoo.*|things)$/.test(v.name);
  for (const world of ["parity", "parity2"]) {
    const here = views.filter((v) => v.world === world && still(v));
    // Neighbours together, so that little has to be drawn anew.
    here.sort((a, b) => a.time - b.time || a.z - b.z || a.x - b.x);
    for (let i = 0; i < here.length; i += 14) {
      const some = here.slice(i, i + 14);
      const actions = [inGame, wait(60)];
      // The eye is 1.62 above the feet; any less and the player sinks into the ground.
      for (const v of some) {
        actions.push(
          { action: "set_time", world_time: v.time },
          { action: "set_pos", x: v.x, y: v.y + 1.63, z: v.z },
          { action: "look", yaw: v.yaw, pitch: v.pitch },
          wait(36),
          shot(v.name),
        );
      }
      add(`${world}-${i / 14 + 1}`, some[0].name, actions, await copy(some[0]));
    }
  }
  for (const v of views.filter((v) => !still(v))) {
    const actions = [inGame, wait(30), ACTIONS[v.name] ?? wait(60), wait(8), shot(v.name)].flat();
    add(v.name, v.name, actions, await copy(v), true);
  }

  const g01 = views.find((v) => v.name === "g01");
  add("screens-title", undefined, SCREENS.title, await copy(g01));
  add("screens-game", "g01", SCREENS.in_game, await copy(g01));
  add("fog", "g01", SCREENS.fog, await copy(g01));

  const testWorld = new Map();
  const golden = await readTree(join(ROOT, "tests/golden/save/testworld/world"));
  for (const [path, bytes] of golden) testWorld.set(`testWorld/${path}`, bytes);
  const at = (name, x, y, z, yaw, pitch, time) => [
    { action: "set_time", world_time: time },
    { action: "set_pos", x, y, z },
    { action: "look", yaw, pitch },
    wait(60),
    shot(name),
  ];
  add("testworld", "testWorld", [
    inGame,
    wait(80),
    shot("tw_spawn"),
    ...at("tw_mobs", -15.5, 65.62, -53.5, 0, 10, 6000),
    ...at("tw_night", -15.5, 65.62, -53.5, 0, 10, 18000),
  ], testWorld);
  for (const run of all) run.script.actions.push({ action: "dump", path: "state.json" });
  return all;
}
