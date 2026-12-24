// The page without the game: what it says when something is wrong. Needs no
// file of Mojang's, so this runs in CI.
import assert from "node:assert/strict";
import { rm, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { after, before, describe, test } from "node:test";

import { Game, launch, until, zip } from "../lib/browser.mjs";
import { BROWSERS, temporary } from "../lib/env.mjs";
import { serve } from "../lib/server.mjs";

const text = (t) => Buffer.from(t);

for (const kind of BROWSERS) {
  describe(kind, { concurrency: false }, () => {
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

    const refused = async (name, bytes, message) => {
      const path = join(dir, name);
      await writeFile(path, bytes);
      await game.goto();
      await game.stage("files");
      await game.give(path);
      await until(async () => message.test(await game.text("setup-message")), String(message));
      assert.deepEqual([...(await game.files("game")).keys()], []);
    };

    test("a file that is not a zip", () => refused("a.zip", text("hello"), /zip/i));
    test("a zip that is not an instance", () =>
      refused("b.zip", zip([["readme.txt", text("x")]]), /instance/));
    test("an instance that was never launched", () =>
      refused("c.zip", zip([["b1.7.3/instance.cfg", text("x")]]), /launch/i));
    test("a zip with a path that leaves it", () =>
      refused(
        "d.zip",
        zip([
          ["instance.cfg", text("x")],
          ["minecraft/resources/../../sound/x.ogg", text("x")],
        ]),
        /\.\./,
      ));

    test("Mojang's server fails, then sends something else", async () => {
      server.state.jar = 404;
      await game.goto();
      await game.stage("files");
      await game.press("Play without sound");
      assert.match(await game.stage("jar"), /server answered 404/);
      server.state.jar = "wrong";
      await game.press("Try again");
      await until(async () => /SHA-1/.test(await game.text("setup-message")), "the SHA-1 message");
      const path = join(dir, "own.jar");
      await writeFile(path, "not the jar either");
      await game.give(path);
      await until(async () => /own\.jar cannot be used/.test(await game.text("setup-message")), "own.jar");
      assert.deepEqual([...(await game.files("game")).keys()], []);
    });

    test("a second tab", async () => {
      await game.goto();
      await game.stage("files");
      const second = await Game.open(session, server);
      await second.goto();
      await until(async () => /another tab/.test(await second.text("error")), "the refusal", 20_000);
      await second.page.close();
    });

    test("no WebGPU", async () => {
      const plain = await launch(kind, { webgpu: false });
      try {
        const g = await Game.open(plain, server);
        await g.goto();
        await until(async () => /needs WebGPU/.test(await g.text("error")), "the message");
      } finally {
        await plain.close();
      }
    });
  });
}
