// A plain static server for the page, on a port of its own: the browser keeps
// the game's files by origin, so every server is a fresh installation.
import { createServer } from "node:http";
import { readFile } from "node:fs/promises";
import { extname, join, normalize } from "node:path";

import { DIST, JAR } from "./env.mjs";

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
 * "wrong", or the status it answers with.
 */
export async function serve({ prefix = "/some/folder/", port = 0 } = {}) {
  const files = new Map();
  const state = { jar: "right", jarRequests: 0 };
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
