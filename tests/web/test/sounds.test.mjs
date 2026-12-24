// Mojang's sounds, which the browser downloads and keeps. A stand-in plays
// Mojang's server here (lib/server.mjs). Needs the client jar (lib/env.mjs) and,
// once, Mojang's list of the sounds.
import assert from "node:assert/strict";
import { after, before, describe, test } from "node:test";

import { Game, launch, sleep, until } from "../lib/browser.mjs";
import { BROWSERS, HAVE_GAME_FILES } from "../lib/env.mjs";
import { serve, serveSounds } from "../lib/server.mjs";

const CLICK = "2fe092579d9637e2d160319820ee08e60a237bb7"; // newsound/random/click.ogg
const RECORD_13 = "9cbed0e40296f68c61090c9b81816061e068a0ec"; // streaming/13.ogg
const CAT_MEOW = "newsound/mob/cat/meow1.ogg"; // of a later version
const EFFECTS = 169;
const TRACKS = 14; // 12 of music, 2 records
const CACHE = "mojang-sounds";

for (const kind of BROWSERS) {
  describe(kind, { concurrency: false, skip: !HAVE_GAME_FILES && "no client jar" }, () => {
    let server, sounds, session, game;
    before(async () => {
      [server, sounds] = [await serve(), await serveSounds()];
      session = await launch(kind);
      game = await Game.open(session, server, sounds.origin);
    });
    after(async () => {
      await session?.close();
      server?.close();
      sounds?.close();
    });

    /** Waits until the sound has been played to its end, from the cache or not. */
    const played = async (hash, kept) => {
      const heard = () => game.page.evaluate(() => window.mcRemote.map((sound) => sound.join(" ")));
      for (const event of ["playing", "ended"]) {
        const want = [event, hash, kept].join(" ");
        await until(async () => (await heard()).includes(want), want, 10_000).catch(async (e) => {
          const told = game.log.filter((l) => /sound/.test(l)).slice(-10);
          throw new Error(`${e.message}; heard: ${await heard()}; log:\n${told.join("\n")}`);
        });
      }
    };
    /** The SHA-1s of the sounds in the cache. */
    const cached = () =>
      game.page.evaluate(async (name) => {
        if (!(await caches.has(name))) return [];
        return (await (await caches.open(name)).keys()).map((r) => r.url.slice(-40));
      }, CACHE);
    const start = async (query = "?sound-log") => {
      await game.goto(query);
      await game.title();
      await sleep(500);
    };
    // Real clicks: the page may make sound only after them. The first frames
    // after loading can take longer than one, so it is done again if the game
    // did not see it, which `?sound-log` tells.
    const clickButton = async (x, y) => {
      const seen = () => game.log.filter((l) => /sound: random\.click ->/.test(l)).length;
      const before = seen();
      for (let i = 0; i < 5 && seen() === before; i++) {
        await game.page.mouse.move(x, y);
        await sleep(150);
        await game.page.mouse.click(x, y, { delay: 80 });
        await until(() => seen() > before, "the click", 1500).catch(() => {});
      }
      assert.equal(seen(), before + 1);
    };
    const singleplayer = () => clickButton(426, 236);

    for (const index of [503, "wrong"]) {
      test(`without the list (${index}) the game starts, silent`, async () => {
        server.state.index = index;
        if (index === 503) await game.install();
        else await game.goto();
        await game.title();
        assert.ok(game.log.some((l) => /no sound: Mojang's list/.test(l)), game.log.join("\n"));
        assert.deepEqual([...(await game.files("game")).keys()].sort(), ["client.jar", "version"]);
        assert.equal(sounds.state.requests.length, 0);
      });
    }

    // Before any sound has been heard: Firefox keeps those, and plays them
    // whatever the server says.
    test("a server that fails: nothing is kept, and it is told once", async () => {
      server.state.index = "right";
      sounds.state.status = 404;
      await start();
      assert.ok(game.log.some((l) => /not kept in this browser/.test(l)), game.log.join("\n"));
      assert.deepEqual(await cached(), []);
      await singleplayer();
      const told = () => game.log.filter((l) => /sound: cannot play random\/click\.ogg/.test(l));
      await until(() => told().length, "the warning");
      await clickButton(580, 440); // Cancel
      await singleplayer();
      await sleep(1000);
      assert.equal(told().length, 1);
      sounds.state.status = 200;
    });

    test("setup downloads the effects, the game the music", async (t) => {
      t.after(() => (sounds.state.hold = null));
      server.state.index = "right";
      await game.goto("?setup");
      await game.stage("replace");
      sounds.state.requests.length = 0;
      // The music waits until the game runs.
      const music = [];
      sounds.state.hold = (path) => path.includes(RECORD_13) && new Promise((go) => music.push(go));
      await game.press("Use the sounds on Mojang's servers");
      await until(async () => /Downloading the sounds .*\d+ of 169/.test(await game.text("setup-message").catch(() => "")), "the progress");
      await game.title();
      const now = await cached();
      assert.ok(now.length >= EFFECTS, `${now.length} files`);
      assert.ok(!now.includes(RECORD_13));
      await until(() => music.length, "the record's download");
      sounds.state.hold = null;
      music.forEach((go) => go());
      await until(async () => (await cached()).length === EFFECTS + TRACKS, "the music");
      // None of a later version's.
      const index = JSON.parse(await (await fetch(`${server.origin}/__test/index.json`)).text());
      const meow = index.objects[CAT_MEOW].hash;
      assert.ok(!(await cached()).includes(meow));
      assert.deepEqual(game.errors, []);
    });

    test("a damaged file is played from the server, and downloaded again", async () => {
      // In a new browser: Firefox keeps what the last page has loaded.
      const { profile } = session;
      await session.close({ keepProfile: true });
      session = await launch(kind, { profile });
      game = await Game.open(session, server, sounds.origin);
      await game.blank();
      await game.page.evaluate(
        async (name, hash) => {
          const url = `https://resources.download.minecraft.net/${hash.slice(0, 2)}/${hash}`;
          await (await caches.open(name)).put(url, new Response("not a sound"));
        },
        CACHE,
        CLICK,
      );
      await start();
      await singleplayer();
      await played(CLICK, false);
      assert.ok(!(await cached()).includes(CLICK));
      await start();
      await until(async () => (await cached()).includes(CLICK), "the new download");
    });

    test("then all sounds are played without Mojang's servers", async () => {
      server.state.index = 503;
      sounds.state.status = 404;
      sounds.state.requests.length = 0;
      await start();
      await singleplayer();
      await played(CLICK, true);

      const forward = (action) => ({ action, key: "key.forward" });
      await game.start(
        {
          world: "Sounds",
          seed: "123",
          actions: [
            { action: "wait", in_game: true },
            { action: "wait", ticks: 60 },
            { action: "aux_sfx", kind: 1005, x: 0, y: 64, z: 0, data: 2256 },
            { action: "key_down", key: "key.jump" },
            forward("key_down"),
            { action: "wait", ticks: 80 },
            forward("key_up"),
          ],
        },
        "?sound-log",
      );
      const end = game.finish();
      // A key the game has no use for.
      for (let i = 0; i < 40; i++) {
        await game.page.keyboard.press("F9");
        await sleep(100);
      }
      await end;
      await played(RECORD_13, true);
      assert.ok(game.log.some((l) => /sound: step\.\S+ ->/.test(l)), game.log.join("\n"));
      const heard = await game.page.evaluate(() => window.mcRemote);
      assert.ok(new Set(heard.map(([, hash]) => hash)).size > 1, "only the record was heard");
      assert.ok(heard.every(([, , kept]) => kept));
      assert.deepEqual(sounds.state.requests, []);
      assert.deepEqual(game.errors, []);
    });

    test("without its service worker, the page starts it again", async () => {
      sounds.state.requests.length = 0;
      // Chromium takes a minute for it while a world is open.
      await game.blank();
      await game.page.evaluate(async () => {
        for (const r of await navigator.serviceWorker.getRegistrations()) await r.unregister();
      });
      await start();
      await singleplayer();
      await played(CLICK, true);
      assert.deepEqual(sounds.state.requests, []);
    });
  });
}
