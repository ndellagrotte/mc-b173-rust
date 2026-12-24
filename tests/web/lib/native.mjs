// The native client, for the comparison: in a compositor that shows nothing,
// with its sound thrown away.
import { spawn } from "node:child_process";
import { existsSync } from "node:fs";
import { mkdir, rm, writeFile } from "node:fs/promises";
import { dirname, join } from "node:path";

import { readTree, until } from "./browser.mjs";
import { INSTANCE, ROOT, temporary } from "./env.mjs";

/** The binary: `cargo build --release -p mc-app` at the tag `native-final` or before. */
export const NATIVE = process.env.MC_NATIVE ?? join(ROOT, "target/release/mc_b173");

/** Starts the compositor; `run` runs one game in it, and several may at once. */
export async function nativeSession() {
  const dir = temporary("native");
  const socket = `mc-virtual-${process.pid}`;
  // A silent sound card, and none of the user's own KWin settings.
  await writeFile(join(dir, "asound.conf"), "pcm.!default null\nctl.!default null\n");
  const env = {
    ...process.env,
    XDG_CONFIG_HOME: join(dir, "config"),
    ALSA_CONFIG_PATH: join(dir, "asound.conf"),
  };
  const options = ["--virtual", "--width", "1280", "--height", "800", "--scale", "1"];
  const kwin = spawn(
    "kwin_wayland",
    [...options, "--no-lockscreen", "--no-global-shortcuts", "--socket", socket],
    { env, stdio: "ignore" },
  );
  await until(() => existsSync(join(process.env.XDG_RUNTIME_DIR, socket)), "KWin");
  let runs = 0;

  /** As `Game.run` of browser.mjs; `saves` maps a path under `saves/` to its bytes. */
  async function run(script, { saves = new Map(), soundLog = false, timeout = 60_000 } = {}) {
    const home = join(dir, `run-${runs++}`);
    for (const [path, bytes] of saves) {
      await mkdir(dirname(join(home, "data/saves", path)), { recursive: true });
      await writeFile(join(home, "data/saves", path), bytes);
    }
    await mkdir(join(home, "data"), { recursive: true });
    await mkdir(join(home, "out"));
    const { world, seed, username, actions } = script;
    await writeFile(
      join(home, "script.json"),
      JSON.stringify({ actions: [...actions, { action: "quit" }] }),
    );
    const args = ["--data-dir", join(home, "data"), "--script", join(home, "script.json")];
    args.push("--prism-instance", INSTANCE);
    if (world) args.push("--world", world);
    if (seed) args.push("--seed", seed);
    if (username) args.push("--username", username);
    const game = spawn(NATIVE, args, {
      cwd: join(home, "out"),
      env: { ...env, WAYLAND_DISPLAY: socket, DISPLAY: "", MC_SOUND_LOG: soundLog ? "1" : "0" },
    });
    let text = "";
    for (const out of [game.stdout, game.stderr]) out.on("data", (d) => (text += d));
    const timer = setTimeout(() => game.kill("SIGKILL"), timeout);
    const code = await new Promise((done) => game.on("close", done));
    clearTimeout(timer);
    const log = text.replace(/\x1b\[[0-9;]*m/g, "").split("\n");
    if (code !== 0) throw new Error(`native ended with ${code}:\n${log.slice(-12).join("\n")}`);
    const files = await readTree(join(home, "out"));
    const data = await readTree(join(home, "data"));
    await rm(home, { recursive: true, force: true });
    return { files, data, log };
  }

  return {
    run,
    async close() {
      const ended = new Promise((done) => kwin.on("close", done));
      kwin.kill();
      await ended;
      await rm(dir, { recursive: true, force: true });
    },
  };
}

