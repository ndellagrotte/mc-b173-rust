// The whole game, as a player uses it. Needs the player's Prism instance and
// the jar beside it (lib/env.mjs), so it runs only where they are.
import assert from "node:assert/strict";
import { mkdir, rm, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { after, afterEach, before, describe, test } from "node:test";

import { unzipSync } from "fflate";
import { PNG } from "pngjs";

import { Game, instanceZip, launch, readTree, sleep, until } from "../lib/browser.mjs";
import { BROWSERS, HAVE_GAME_FILES, INSTANCE, OUT, temporary } from "../lib/env.mjs";
import { readNbt } from "../lib/nbt.mjs";
import { serve } from "../lib/server.mjs";

const IN_GAME = { action: "wait", in_game: true };
const ticks = (n) => ({ action: "wait", ticks: n });
const click = (label) => ({ action: "click_button", label });
const dump = (path) => ({ action: "dump", path });
const json = (files, path) => JSON.parse(files.get(path));
const sorted = (map) => [...map.keys()].sort();

for (const kind of BROWSERS) {
  describe(kind, { concurrency: false, skip: !HAVE_GAME_FILES && "no Prism instance" }, () => {
    let server, session, game, dir;
    before(async () => {
      dir = temporary("files");
      server = await serve();
      session = await launch(kind);
      game = await Game.open(session, server);
    });
    after(async () => {
      await session?.close();
      server?.close();
      await rm(dir, { recursive: true, force: true });
    });

    // What the page looked like when a test failed.
    afterEach(async (t) => {
      if (t.passed !== false) return;
      const path = join(OUT, "failed", `${kind} ${t.name}`);
      await mkdir(join(OUT, "failed"), { recursive: true });
      await writeFile(`${path}.txt`, game.log.join("\n"));
      await writeFile(`${path}.png`, await game.page.screenshot()).catch(() => {});
    });

    /** Clicks a point of Beta 1.7.3's GUI, which has two pixels to one here. */
    const clickGui = async (x, y) => {
      await game.page.mouse.move(x * 2, y * 2);
      await sleep(150);
      await game.page.mouse.click(x * 2, y * 2, { delay: 80 });
      await sleep(400);
    };
    const world = async (name) => {
      const files = await game.files(`data/saves/${name}`);
      const level = files.get("level.dat");
      return { files, level: level && readNbt(level).Data };
    };

    test("set up from the zipped instance", async () => {
      const path = join(dir, "b1.7.3.zip");
      await writeFile(path, await instanceZip());
      await game.install(path);
      const stored = await game.files("game/resources");
      const own = await readTree(join(INSTANCE, "minecraft/resources"));
      const kinds = /^(sound|newsound|music|newmusic|streaming)\//;
      assert.deepEqual(sorted(stored), sorted(own).filter((p) => kinds.test(p)));
      // The records (.mus) are stored decoded.
      for (const [p, bytes] of stored) if (!p.endsWith(".mus")) assert.ok(bytes.equals(own.get(p)), p);
    });

    test("the second visit goes straight to the title screen", async () => {
      server.state.jar = 503;
      const asked = server.state.jarRequests;
      await game.goto();
      await game.title();
      assert.equal(server.state.jarRequests, asked);
      server.state.jar = "right";
    });

    test("create a world and play, by mouse and keyboard", async () => {
      await clickGui(213, 118); // Singleplayer
      await clickGui(290, 198); // Create New World
      await clickGui(213, 68); // the name's field
      for (let i = 0; i < 12; i++) await game.page.keyboard.press("Backspace");
      await game.page.keyboard.type("By hand", { delay: 30 });
      await clickGui(213, 178); // Create New World
      // A browser may refuse the mouse when loading took long after the click:
      // then the page asks for another one.
      await until(async () => {
        const [held, asks] = await game.page.evaluate(() => [
          document.pointerLockElement?.id === "game",
          !document.getElementById("capture-hint").hidden,
        ]);
        if (asks) await game.page.mouse.click(427, 200, { delay: 80 });
        return held;
      }, "the mouse's capture");
      await sleep(1000);
      // The game, as Beta 1.7.3, only sees F2 when it is down as a frame looks,
      // and the first frames after loading can take longer than a short press.
      await game.page.keyboard.down("F2");
      const { name, bytes } = await session.downloaded(/\.png$/);
      await game.page.keyboard.up("F2");
      assert.match(name, /^\d{4}-\d\d-\d\d_\d\d\.\d\d\.\d\d\.png$/);
      const png = PNG.sync.read(bytes);
      assert.deepEqual([png.width, png.height], [854, 480]);

      await until(async () => (await world("By hand")).level?.Player, "the first save");
      const from = (await world("By hand")).level;
      // Jumping as well: the way may be blocked.
      await game.page.mouse.move(500, 240);
      await game.page.keyboard.down("KeyW");
      await game.page.keyboard.down("Space");
      await sleep(3000);
      await game.page.keyboard.up("Space");
      await game.page.keyboard.up("KeyW");
      await game.page.keyboard.press("KeyE"); // the inventory gives the mouse back
      await until(
        () => game.page.evaluate(() => document.pointerLockElement === null),
        "the mouse's return",
      );
      await game.page.keyboard.press("KeyE");
      await sleep(300);
      await game.page.keyboard.press("Escape");
      await sleep(500);
      await clickGui(213, 174); // Save and quit to title
      await game.title();
      await game.saved();
      const to = (await world("By hand")).level;
      const far = Math.hypot(to.Player.Pos[0] - from.Player.Pos[0], to.Player.Pos[2] - from.Player.Pos[2]);
      assert.ok(far > 1, `moved ${far} blocks`);
      assert.ok(to.Time > from.Time);
      assert.deepEqual(game.errors, []);
    });

    test("reload and continue", async () => {
      const before = (await world("By hand")).level;
      const files = await game.run({
        actions: [
          click("Singleplayer"),
          // A double click has to be done in 250 ms, which a busy machine misses.
          { action: "click_slot", index: 0 },
          click("Play Selected World"),
          IN_GAME,
          dump("a.json"),
        ],
      });
      const { world: w, player } = json(files, "a.json");
      assert.equal(w.level_name, "By hand");
      assert.equal(w.seed, Number(before.RandomSeed)); // rounded by JSON.parse
      assert.ok(Math.hypot(player.pos[0] - before.Player.Pos[0], player.pos[2] - before.Player.Pos[2]) < 1);
      assert.deepEqual(game.errors, []);
    });

    let exported;
    test("export a world", async () => {
      const files = await game.run({
        world: "Travels",
        seed: "123",
        actions: [
          IN_GAME,
          { action: "set_block", rel: true, x: 0, y: 2, z: 0, id: 41 },
          ticks(50),
          { action: "export_world", name: "Travels", path: "exports", report: "r.json" },
        ],
      });
      assert.equal(json(files, "r.json").ok, true);
      exported = await session.downloaded(/\.zip$/);
      const inside = Object.keys(unzipSync(exported.bytes)).filter((n) => !n.endsWith("/"));
      assert.ok(inside.includes("Travels/level.dat"), inside.join());
      assert.ok(inside.some((n) => /region\/r\..*\.mcr$/.test(n)), inside.join());
    });

    test("import that world", async () => {
      const path = join(dir, "Travels.zip");
      await writeFile(path, exported.bytes);
      await game.goto();
      await game.title();
      await sleep(500);
      await clickGui(213, 118); // Singleplayer
      await clickGui(388, 15); // Import...
      if (kind === "chromium") {
        // It takes the input away again when there is no one to choose a file.
        const [dialog] = await Promise.all([game.page.waitForFileChooser(), clickGui(213, 178)]);
        await dialog.accept([path]);
      } else {
        await clickGui(213, 178); // Choose a zip...
        await (await until(() => game.page.$("#picked-file"), "the file dialog")).uploadFile(path);
      }
      const inside = Object.entries(unzipSync(exported.bytes));
      // The game opens it and goes on saving it, but the land stays.
      await until(async () => {
        const saves = await game.files("data/saves");
        const copy = [...saves.keys()].map((p) => p.split("/")[0]).find((n) => /^Travels./.test(n));
        return inside
          .filter(([name]) => name.endsWith(".mcr"))
          .every(([name, bytes]) => saves.get(copy + name.slice("Travels".length))?.length >= bytes.length);
      }, "the imported world");
      assert.deepEqual(game.errors, []);
    });

    test("a killed browser leaves a whole world", async () => {
      await session.close({ keepProfile: true });
      const profile = session.profile;
      for (let round = 0; round < 3; round++) {
        session = await launch(kind, { profile });
        game = await Game.open(session, server);
        await game.start({
          world: "Travels",
          actions: [IN_GAME, { action: "key_down", key: "key.forward" }, ticks(100000)],
        });
        // Killed while a save is on its way: `level.dat_new` is on the disk.
        await until(
          () =>
            game.page.evaluate(async () => {
              let d = await navigator.storage.getDirectory();
              try {
                for (const n of ["data", "saves", "Travels"]) d = await d.getDirectoryHandle(n);
                await d.getFileHandle("level.dat_new");
                return !!window.mcScriptOutput && performance.now() > 6000;
              } catch {
                return false;
              }
            }),
          "a save",
          40_000,
          3,
        );
        session.browser.process().kill("SIGKILL");
        await session.close({ keepProfile: true });
        await sleep(500);
      }
      session = await launch(kind, { profile });
      game = await Game.open(session, server);
      const files = await game.run({ world: "Travels", actions: [IN_GAME, ticks(20), dump("a.json")] });
      const { world: w } = json(files, "a.json");
      assert.equal(BigInt(w.seed), 123n);
      assert.ok(w.world_time > 100);
      assert.deepEqual(game.errors, []);
    });
  });
}
