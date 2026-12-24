// A plain static server for the page, on a port of its own: the browser keeps
// the game's files by origin, so every server is a fresh installation.
import { createServer } from "node:http";
import { mkdir, readFile, writeFile } from "node:fs/promises";
import { extname, join, normalize } from "node:path";

import { DIST, JAR, OUT } from "./env.mjs";

const TYPES = {
  ".css": "text/css",
  ".html": "text/html; charset=utf-8",
  ".js": "text/javascript",
  ".mjs": "text/javascript",
  ".wasm": "application/wasm",
  ".zip": "application/zip",
};

/**
 * The page is at `prefix`, in a folder of the site as on GitHub Pages.
 * `/__test/<name>` is what `put` was given, and
 * `/__test/client.jar` stands in for Mojang's server: `jar` is "right",
 * "wrong", or the status it answers with. `/__test/index.json` is Mojang's
 * list of the sounds, with an `index` like `jar`.
 */
export async function serve({ prefix = "/some/folder/", port = 0 } = {}) {
  const files = new Map();
  const state = { jar: "right", jarRequests: 0, index: "right" };
  const server = createServer(async (request, response) => {
    const path = decodeURIComponent(new URL(request.url, "http://x").pathname);
    const answer = (status, body = "", type = "application/octet-stream") => {
      response.writeHead(status, { "content-type": type, "cache-control": "no-store" });
      response.end(body);
    };
    try {
      if (path === "/__test/blank") return answer(200, '<!doctype html><title>blank</title><link rel="icon" href="data:,">', TYPES[".html"]);
      if (path === "/__test/client.jar") {
        state.jarRequests++;
        if (state.jar === "right") return answer(200, await readFile(JAR));
        if (state.jar === "wrong") return answer(200, "this is not the jar");
        return answer(state.jar);
      }
      if (path === "/__test/index.json") {
        if (state.index === "right") return answer(200, await mojangIndex());
        if (state.index === "wrong") return answer(200, '{"objects": {}}');
        return answer(state.index);
      }
      if (path.startsWith("/__test/")) {
        const file = files.get(path.slice("/__test/".length));
        return file ? answer(200, file) : answer(404);
      }
      if (!path.startsWith(prefix)) return answer(404);
      const name = normalize(path.slice(prefix.length)) === "." ? "index.html" : normalize(path.slice(prefix.length));
      if (name.startsWith("..")) return answer(404);
      return answer(200, await readFile(join(DIST, name)), TYPES[extname(name)]);
    } catch {
      return answer(404);
    }
  });
  await new Promise((done) => server.listen(port, "localhost", done));
  const origin = `http://localhost:${server.address().port}`;
  return {
    origin,
    url: origin + prefix,
    state,
    put: (name, bytes) => files.set(name, bytes),
    clear: () => files.clear(),
    close: () => {
      server.closeAllConnections();
      server.close();
    },
  };
}

/** Mojang's real list, whose SHA-1 the page checks; downloaded once. */
async function mojangIndex() {
  const path = join(OUT, "pre-1.6.json");
  const kept = await readFile(path).catch(() => null);
  if (kept) return kept;
  const response = await fetch(
    "https://launchermeta.mojang.com/v1/packages/3d8e55480977e32acd9844e545177e69a52f594b/pre-1.6.json",
  );
  if (!response.ok) throw new Error(`Mojang's server answered ${response.status}`);
  const bytes = Buffer.from(await response.arrayBuffer());
  await mkdir(OUT, { recursive: true });
  await writeFile(path, bytes);
  return bytes;
}

/**
 * Stands in for Mojang's server of sounds: whatever is asked for is the same
 * short tone. It has an origin of its own and, like the real one, does not
 * let pages read its files. `state.status` other than 200 makes it fail;
 * `state.hold(path)` may give a promise to wait for.
 */
export async function serveSounds() {
  const state = { status: 200, requests: [], hold: null };
  const tone = wav(0.3);
  const server = createServer(async (request, response) => {
    state.requests.push(request.url);
    await state.hold?.(request.url);
    const ok = state.status === 200;
    response.writeHead(state.status, { "content-type": ok ? "audio/wav" : "text/plain", "cache-control": "no-store" });
    response.end(ok ? tone : "");
  });
  await new Promise((done) => server.listen(0, "localhost", done));
  return {
    origin: `http://localhost:${server.address().port}`,
    state,
    close: () => {
      server.closeAllConnections();
      server.close();
    },
  };
}

/** A tone as a WAV file: mono, 16 bits. */
function wav(seconds, rate = 22050) {
  const samples = Math.round(seconds * rate);
  const b = Buffer.alloc(44 + samples * 2);
  b.write("RIFF", 0);
  b.writeUInt32LE(36 + samples * 2, 4);
  b.write("WAVEfmt ", 8);
  b.writeUInt32LE(16, 16);
  b.writeUInt16LE(1, 20); // PCM
  b.writeUInt16LE(1, 22);
  b.writeUInt32LE(rate, 24);
  b.writeUInt32LE(rate * 2, 28);
  b.writeUInt16LE(2, 32);
  b.writeUInt16LE(16, 34);
  b.write("data", 36);
  b.writeUInt32LE(samples * 2, 40);
  for (let i = 0; i < samples; i++) {
    b.writeInt16LE(Math.round(8000 * Math.sin((2 * Math.PI * 440 * i) / rate)), 44 + i * 2);
  }
  return b;
}
