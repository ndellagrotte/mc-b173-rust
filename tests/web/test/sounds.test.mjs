// The sounds that are played from Mojang's server, which a stand-in plays here
// (lib/server.mjs). Needs the client jar (lib/env.mjs) and, once, Mojang's list
// of the sounds.
import assert from "node:assert/strict";
import { after, before, describe, test } from "node:test";

import { Game, launch, sleep, until } from "../lib/browser.mjs";
import { BROWSERS, HAVE_GAME_FILES } from "../lib/env.mjs";
import { serve, serveSounds } from "../lib/server.mjs";

const CLICK = "/2f/2fe092579d9637e2d160319820ee08e60a237bb7"; // newsound/random/click.ogg
const RECORD_13 = "/9c/9cbed0e40296f68c61090c9b81816061e068a0ec"; // streaming/13.ogg
const STEP_GRASS_1 = "/41/41cbf5dd08e951ad65883854e74d2e034929f572"; // {,new}sound/step/grass1.ogg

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

    const heard = (event, path) =>
      game.page.evaluate(
        (event, path) => window.mcRemote.some(([e, url]) => e === event && url.endsWith(path)),
        event,
        path,
      );
    const played = async (path) => {
      for (const event of ["playing", "ended"]) await until(() => heard(event, path), `${event} ${path}`);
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
    test("a server that fails is told once for each file", async () => {
      server.state.index = "right";
      sounds.state.status = 404;
      await game.goto("?sound-log");
      await game.title();
      await sleep(500);
      await singleplayer();
      const told = () => game.log.filter((l) => /sound: cannot play random\/click\.ogg/.test(l));
      await until(() => told().length, "the warning");
      await clickButton(580, 440); // Cancel
      await singleplayer();
      await sleep(1000);
      assert.equal(told().length, 1);
      sounds.state.status = 200;
    });

    test("the list is kept, and a button clicks", async () => {
      server.state.index = 503;
      await game.goto("?sound-log");
      await game.title();
      assert.ok((await game.files("game")).has("sounds.json"));
      await until(() => sounds.state.requests.includes(STEP_GRASS_1), "the steps, ahead of time");
      await sleep(500);
      await singleplayer();
      await played(CLICK);
      assert.deepEqual(game.errors, []);
    });

    test("a record and footsteps, without the list's server", async () => {
      const forward = (action) => ({ action, key: "key.forward" });
      await game.start({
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
      }, "?sound-log");
      const end = game.finish();
      // A key the game has no use for.
      for (let i = 0; i < 40; i++) {
        await game.page.keyboard.press("F9");
        await sleep(100);
      }
      await end;
      await played(RECORD_13);
      const step = game.log.map((l) => /sound: step\.\S+ -> (\S+)/.exec(l)?.[1]).find(Boolean);
      assert.ok(step, game.log.join("\n"));
      const files = await game.page.evaluate(() => new Set(window.mcRemote.map(([, url]) => url)).size);
      assert.ok(files > 1, "only the record was heard");
      assert.deepEqual(game.errors, []);
    });
  });
}
