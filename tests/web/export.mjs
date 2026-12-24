// Makes a world in the page, exports it as a player would, and unpacks the zip
// for the original game to open:
//
//   node export.mjs chromium|firefox
//   ../../tools/parity/run.sh build/screens/gatew/exported/BROWSER OUT Travels:98
//
// BROWSER.png beside it is what the page showed: gold, a lit torch and a chest
// before the player, which a world made anew from the seed does not have.
import { rm, writeFile } from "node:fs/promises";
import { dirname, join } from "node:path";

import { unzipSync } from "fflate";

import { Game, instanceZip, launch, makeDir } from "./lib/browser.mjs";
import { OUT } from "./lib/env.mjs";
import { serve } from "./lib/server.mjs";

const kind = process.argv[2];
const out = join(await makeDir(join(OUT, "exported")), kind);
const server = await serve();
const browser = await launch(kind);
try {
  const game = await Game.open(browser, server);
  const zip = `${out}-instance.zip`;
  await writeFile(zip, await instanceZip());
  await game.install(zip);
  await rm(zip);
  const put = (x, y, z, id, meta = 0) => ({ action: "set_block", rel: true, x, y, z, id, meta });
  const wall = [-2, -1, 0, 1, 2].flatMap((x) => [-1, 0, 1].map((y) => put(x, y, 5, 41)));
  const files = await game.run({
    world: "Travels",
    seed: "123",
    actions: [
      { action: "wait", in_game: true },
      { action: "wait", ticks: 40 },
      { action: "look", yaw: 0, pitch: 10 },
      ...wall,
      put(0, 2, 5, 50, 5),
      put(-3, -1, 5, 54),
      { action: "wait", ticks: 60 },
      { action: "screenshot", path: "page.png" },
      { action: "wait", ticks: 10 },
      { action: "export_world", name: "Travels", path: "exports", report: "r.json" },
    ],
  });
  if (!JSON.parse(files.get("r.json")).ok) throw new Error(files.get("r.json").toString());
  await writeFile(`${out}.png`, files.get("page.png"));
  const { bytes } = await browser.downloaded(/\.zip$/);
  await rm(out, { recursive: true, force: true });
  for (const [path, content] of Object.entries(unzipSync(bytes))) {
    if (path.endsWith("/")) continue;
    await makeDir(dirname(join(out, path)));
    await writeFile(join(out, path), content);
  }
  // The first chunk's zlib header tells the level: 78 01 or 78 5e is a fast one.
  const region = Object.entries(unzipSync(bytes)).find(([p]) => p.endsWith(".mcr"))[1];
  const at = region.findIndex((b, i) => i < 4096 && b !== 0);
  const sector = Buffer.from(region).readUInt32BE(at - (at % 4)) >>> 8;
  console.log("zlib header", Buffer.from(region.subarray(sector * 4096 + 5, sector * 4096 + 7)).toString("hex"));
} finally {
  await browser.close();
  server.close();
}
process.exit(0);
