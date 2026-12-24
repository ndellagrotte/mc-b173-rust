// The comparison of the page with the native client over docs/PARITY_CHECKLIST.md
// (README.md).
//
//   node compare.mjs capture CLIENT NAME [RUNS]   CLIENT: native, firefox, chromium
//   node compare.mjs report BASE SECOND OTHER...
//
// `capture` runs the stations whose name matches the regular expression RUNS
// and writes what they gave to build/screens/gatew/compare/NAME. `report`
// compares every OTHER with BASE, and BASE with SECOND, another capture of the
// same client: the game is not the same twice (PARITY_CHECKLIST §9), and that
// is how far apart two runs are anyway.
import { readFile, readdir, writeFile } from "node:fs/promises";
import { join } from "node:path";

import { PNG } from "pngjs";

import { Game, instanceZip, launch, makeDir, readTree } from "./lib/browser.mjs";
import { OUT } from "./lib/env.mjs";
import { nativeSession } from "./lib/native.mjs";
import { serve } from "./lib/server.mjs";
import { runs } from "./lib/stations.mjs";

const DIR = join(OUT, "compare");
const [command, ...args] = process.argv.slice(2);
if (command === "capture") await capture(...args);
else if (command === "report") await report(...args);
else throw new Error("capture or report");
process.exit(process.exitCode ?? 0);

// ---- capture ------------------------------------------------------------------

async function capture(client, name, only = "") {
  const todo = (await runs(join(OUT, "worlds"))).filter((r) => new RegExp(only).test(r.name));
  // The longest first, so that they are not what is left at the end.
  const length = (r) => r.script.actions.reduce((n, a) => n + (a.ticks ?? 0), 0);
  todo.sort((a, b) => length(b) - length(a));
  const workers = Number(process.env.MC_JOBS ?? (client === "native" ? 4 : 2));
  const session = client === "native" ? await nativeSession() : null;
  await Promise.all(
    Array.from({ length: Math.min(workers, todo.length) }, async () => {
      let game = session ?? (await page(client));
      for (let run; (run = todo.shift()); ) {
        try {
          const { files, log } = await game.run(run.script, {
            saves: run.saves,
            soundLog: true,
            timeout: 40_000 + length(run) * 100,
          });
          const dir = await makeDir(join(DIR, name, run.name));
          for (const [path, bytes] of files) await writeFile(join(dir, path), bytes);
          await writeFile(join(dir, "log.txt"), log.join("\n"));
          console.log(`${name}: ${run.name}`);
        } catch (e) {
          console.log(`${name}: ${run.name} FAILED: ${e.message}`);
          // Once more, and in a new browser: this one may be broken.
          if (run.again) process.exitCode = 1;
          else todo.push({ ...run, again: true });
          if (!session) {
            await game.close().catch(() => {});
            game = await page(client);
          }
        }
      }
      if (!session) await game.close();
    }),
  );
  await session?.close();
}

/** An installed game in a browser of its own, with `run` as `nativeSession`'s. */
async function page(kind) {
  const server = await serve();
  const browser = await launch(kind);
  const game = await Game.open(browser, server);
  const zip = join(await makeDir(join(OUT, "zips")), `${process.pid}-${server.origin.split(":")[2]}.zip`);
  await writeFile(zip, await instanceZip());
  await game.install(zip);
  return {
    async run(script, { saves, timeout }) {
      await game.blank();
      await game.store("data", new Map([...saves].map(([p, b]) => [`saves/${p}`, b])));
      const files = await game.run(script, { query: "?sound-log", timeout });
      return { files, log: [...game.log] };
    },
    async close() {
      await browser.close();
      server.close();
    },
  };
}

// ---- report -------------------------------------------------------------------

async function report(base, second, ...others) {
  const lines = [];
  const say = (line) => lines.push(line);
  const names = (await readdir(join(DIR, base))).sort();
  const pairs = await makeDir(join(DIR, "pairs"));
  const list = [second, ...others];
  say(`Difference from ${base}: mean of the largest channel difference / % of pixels over 24.`);
  say(["picture".padEnd(20), ...list.map((n) => n.padEnd(14))].join(" "));
  const loud = [];
  for (const run of names) {
    const a = await readTree(join(DIR, base, run));
    for (const file of [...a.keys()].filter((f) => f.endsWith(".png")).sort()) {
      const cells = [];
      for (const other of list) {
        const b = await readFile(join(DIR, other, run, file)).catch(() => null);
        if (!b) {
          cells.push(null);
          continue;
        }
        const d = difference(PNG.sync.read(a.get(file)), PNG.sync.read(b));
        cells.push(d);
        if (other !== second) {
          const out = join(pairs, `${file.slice(0, -4)}-${other}.png`);
          await writeFile(out, PNG.sync.write(d.picture));
        }
      }
      const noise = cells[0]?.mean ?? 0;
      const far = cells.slice(1).some((c) => !c || c.mean > noise * 1.5 + 1);
      if (far) loud.push(file);
      const shown = cells.map((c) => (c ? `${c.mean.toFixed(1)} / ${c.share.toFixed(1)}` : "missing"));
      say([file.slice(0, -4).padEnd(20), ...shown.map((c) => c.padEnd(14)), far ? "<" : ""].join(" "));
    }
  }
  say("");
  say("Sounds: name, times, volumes, ranges, lowest and highest pitch.");
  for (const run of names) {
    const heard = [];
    for (const client of [base, ...list]) {
      const log = await readFile(join(DIR, client, run, "log.txt"), "utf8").catch(() => "");
      heard.push(sounds(log));
    }
    const all = [...new Set(heard.flatMap((h) => [...h.keys()]))].sort();
    for (const name of all) {
      const cells = heard.map((h) => h.get(name) ?? "-");
      const what = (c) => c.replace(/^\d+x /, "").replace(/ pitch.*/, "");
      const same = cells.every((c) => what(c) === what(cells[0]));
      say(`${run.padEnd(16)} ${name.padEnd(26)} ${cells.join(" | ")} ${same ? "" : "<"}`);
    }
  }
  say("");
  say("States: what differs from the first besides the player's exact place.");
  for (const run of names) {
    const states = [];
    for (const client of [base, ...list]) {
      const text = await readFile(join(DIR, client, run, "state.json"), "utf8").catch(() => "null");
      states.push(summary(JSON.parse(text)));
    }
    for (const key of Object.keys(states[0])) {
      const values = states.map((s) => JSON.stringify(s[key]));
      if (new Set(values).size > 1) say(`${run.padEnd(16)} ${key}: ${values.join(" | ")}`);
    }
  }
  await writeFile(join(DIR, "report.txt"), lines.join("\n") + "\n");
  console.log(lines.join("\n"));
  console.log(`\n${loud.length} pictures to look at: ${loud.join(" ")}`);
}

/** The pair above each other, and the difference four times as strong below. */
function difference(a, b) {
  const { width, height } = a;
  if (b.width !== width || b.height !== height) {
    return { mean: 255, share: 100, picture: b };
  }
  const picture = new PNG({ width, height: height * 3 });
  a.data.copy(picture.data, 0);
  b.data.copy(picture.data, a.data.length);
  let sum = 0;
  let over = 0;
  for (let i = 0; i < a.data.length; i += 4) {
    let most = 0;
    for (let c = 0; c < 3; c++) {
      const d = Math.abs(a.data[i + c] - b.data[i + c]);
      most = Math.max(most, d);
      picture.data[a.data.length * 2 + i + c] = Math.min(255, d * 4);
    }
    picture.data[a.data.length * 2 + i + 3] = 255;
    sum += most;
    if (most > 24) over++;
  }
  const pixels = width * height;
  return { mean: sum / pixels, share: (100 * over) / pixels, picture };
}

function sounds(log) {
  const heard = new Map();
  for (const line of log.split("\n")) {
    const m = /sound: (record )?(\S+)( \(fx\))? -> \S+(?: \S+)* vol (\S+)(?: pitch (\S+))?(?: range (\S+))?/.exec(line);
    if (!m || m[2] === "music") continue;
    const name = (m[1] ?? "") + m[2] + (m[3] ?? "");
    const h = heard.get(name) ?? { n: 0, vol: new Set(), range: new Set(), pitch: [] };
    h.n++;
    h.vol.add(Number(m[4]).toFixed(2));
    if (m[6]) h.range.add(m[6]);
    if (m[5]) h.pitch.push(Number(m[5]));
    heard.set(name, h);
  }
  const several = (set) => {
    const all = [...set].sort();
    return all.length > 2 ? `${all[0]}..${all.at(-1)}` : all.join(",");
  };
  return new Map(
    [...heard].map(([name, h]) => {
      const pitch = h.pitch.length
        ? ` pitch ${Math.min(...h.pitch).toFixed(2)}-${Math.max(...h.pitch).toFixed(2)}`
        : "";
      return [name, `${h.n}x vol ${several(h.vol)} range ${several(h.range)}${pitch}`];
    }),
  );
}

function summary(state) {
  if (!state) return { missing: true };
  const { world: w, player: p } = state;
  return {
    screen: state.screen,
    level: w?.level_name,
    seed: w?.seed,
    dimension: w?.dimension,
    raining: w?.raining,
    spawn: w?.spawn,
    health: p?.health,
    item: p?.current_item,
    block: p?.pos.map(Math.floor),
    looksAt: state.object_mouse_over?.block,
  };
}
