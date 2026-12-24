// The browsers, and the game in one of their tabs.
import { mkdir, readFile, readdir, rm, stat } from "node:fs/promises";
import { join, relative } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";

import { zipSync } from "fflate";
import puppeteer from "puppeteer-core";

import { CHROMIUM, FIREFOX, INSTANCE, temporary } from "./env.mjs";

export { sleep };

/** Beta 1.7.3's own window, and one device pixel per CSS pixel. */
export const VIEW = { width: 854, height: 480, deviceScaleFactor: 1 };

/**
 * Starts a browser with a profile of its own. `profile` keeps it for another
 * start; `webgpu: false` is a browser without WebGPU.
 */
export async function launch(kind, { profile, webgpu = true, headless = true } = {}) {
  const own = profile ?? temporary(kind);
  const downloads = temporary("downloads");
  const options = { headless, userDataDir: own, defaultViewport: VIEW, protocolTimeout: 120_000 };
  if (kind === "firefox") {
    options.browser = "firefox";
    options.executablePath = FIREFOX;
    options.extraPrefsFirefox = {
      "dom.webgpu.enabled": webgpu,
      "browser.download.dir": downloads,
      "browser.download.folderList": 2,
      "browser.download.useDownloadDir": true,
      "browser.download.always_ask_before_handling_new_types": false,
      "browser.helperApps.neverAsk.saveToDisk": "application/zip,image/png,application/octet-stream",
      // Nobody is there to answer whether the page may keep its files.
      "permissions.default.persistent-storage": 1,
      "media.autoplay.default": 0,
      "media.volume_scale": "0.0",
    };
  } else {
    options.executablePath = CHROMIUM;
    options.downloadBehavior = { policy: "allow", downloadPath: downloads };
    const gpu = process.env.MC_CHROMIUM_ARGS?.split(" ") ?? GPU_ARGS;
    options.args = webgpu ? gpu : ["--disable-features=WebGPU", "--disable-gpu"];
  }
  const browser = await puppeteer.launch(options);
  return {
    kind,
    browser,
    profile: own,
    downloads,
    /** The one new file among the downloads, when it is complete. */
    async downloaded(pattern, timeout = 20_000) {
      return until(async () => {
        const names = await readdir(downloads);
        const name = names.find((n) => pattern.test(n));
        if (!name || names.some((n) => /\.(part|crdownload)$/.test(n))) return null;
        const path = join(downloads, name);
        if (!(await stat(path)).size) return null;
        const bytes = await readFile(path);
        await rm(path);
        return { name, bytes };
      }, `a download like ${pattern}`, timeout);
    },
    async close({ keepProfile = false } = {}) {
      await browser.close().catch(() => {});
      await rm(downloads, { recursive: true, force: true });
      if (!keepProfile) await rm(own, { recursive: true, force: true, maxRetries: 5 });
    },
  };
}

// Vulkan, for a WebGPU adapter on Linux. A machine without a GPU gets
// Chromium's own software one.
const GPU_ARGS = [
  "--enable-unsafe-webgpu",
  "--enable-features=Vulkan",
  "--use-angle=vulkan",
  "--ignore-gpu-blocklist",
  "--autoplay-policy=no-user-gesture-required",
  "--mute-audio",
];

/** Asks `what` until it gives something true. */
export async function until(what, name, timeout = 30_000, step = 100) {
  const end = Date.now() + timeout;
  for (;;) {
    const got = await what();
    if (got) return got;
    if (Date.now() > end) throw new Error(`timed out waiting for ${name}`);
    await sleep(step);
  }
}

/** Runs in the page before anything of the game's does. */
function preload(origin, sounds) {
  const mojang = "https://resources.download.minecraft.net";
  // Mojang's servers, without asking them every time.
  const fetch = window.fetch.bind(window);
  window.fetch = (what, options) => {
    const url = String(what?.url ?? what);
    if (url.startsWith("https://launcher.mojang.com/")) what = `${origin}/__test/client.jar`;
    if (url.startsWith("https://launchermeta.mojang.com/")) what = `${origin}/__test/index.json`;
    if (sounds && url.startsWith(mojang)) what = url.replace(mojang, sounds);
    return fetch(what, options);
  };
  // What becomes of the sounds that come from there: [event, SHA-1, whether it
  // was played from this browser's cache].
  window.mcRemote = [];
  const src = Object.getOwnPropertyDescriptor(HTMLMediaElement.prototype, "src");
  Object.defineProperty(HTMLMediaElement.prototype, "src", {
    ...src,
    set(url) {
      const hash = /\/([0-9a-f]{40})$/.exec(url)?.[1];
      if (hash) {
        const kept = !url.startsWith(mojang);
        for (const event of ["playing", "ended"]) {
          this.addEventListener(event, () => window.mcRemote.push([event, hash, kept]));
        }
        if (sounds) url = url.replace(mojang, sounds);
      }
      src.set.call(this, url);
    },
  });
  const script = sessionStorage.getItem("mcScript");
  if (script) window.mcScript = JSON.parse(script);
}

/**
 * A tab with the game, served by `server` (server.mjs). `sounds` is the origin
 * that stands in for Mojang's server of sounds; without it, that is asked.
 */
export class Game {
  static async open(session, server, sounds = null) {
    const page = await session.browser.newPage();
    const game = new Game();
    Object.assign(game, { session, server, page, log: [], errors: [] });
    page.on("console", (m) => {
      const line = m.text().replace(/%c/g, "").replace(/( (color|background|font-style): \S+;?)+$/, "").trimEnd();
      game.log.push(line);
      if (m.type() === "error") game.errors.push(line);
    });
    page.on("pageerror", (e) => game.errors.push(String(e)));
    page.on("dialog", (d) => d.accept().catch(() => {}));
    await page.setViewport(VIEW);
    await page.evaluateOnNewDocument(preload, server.origin, sounds);
    return game;
  }

  /** Leaves the game for an empty page of the same site. */
  async blank() {
    await this.page.goto(`${this.server.origin}/__test/blank`);
  }

  async goto(query = "") {
    this.log.length = 0;
    this.errors.length = 0;
    await this.page.goto(this.server.url + query);
  }

  text(id) {
    return this.page.evaluate((id) => document.getElementById(id)?.textContent ?? "", id);
  }

  /** Waits for a part of the setup page, and gives its message. */
  async stage(name, timeout = 60_000) {
    await until(
      () =>
        this.page.evaluate((name) => {
          const setup = document.getElementById("setup");
          return setup && !setup.hidden && setup.dataset.stage === name;
        }, name),
      `the setup page's "${name}" (${await this.text("error")})`,
      timeout,
    );
    return this.text("setup-message");
  }

  /** Clicks a visible button of the setup page. */
  async press(label) {
    const buttons = await this.page.$$("#setup button");
    for (const b of buttons) {
      const [text, box] = [await b.evaluate((e) => e.textContent), await b.boundingBox()];
      if (box && text === label) return b.click();
    }
    throw new Error(`no visible button ${label}`);
  }

  /** Gives the setup page a file, by its visible file input. */
  async give(path) {
    for (const input of await this.page.$$("#setup input[type=file]")) {
      if (await input.evaluate((e) => e.closest("section").offsetParent !== null || e.closest("section").getClientRects().length > 0)) {
        return input.uploadFile(path);
      }
    }
    throw new Error("no visible file input");
  }

  /** From the first visit to the title screen, with the sounds of `zip` or of Mojang's server. */
  async install(zip) {
    await this.goto();
    await this.stage("files");
    if (zip) await this.give(zip);
    else await this.press("Play");
    await this.title();
  }

  /** Waits for the title screen, by the link that shows only there. */
  async title(timeout = 60_000) {
    await until(
      async () => {
        const error = await this.text("error").catch(() => "");
        if (error) throw new Error(`the page says: ${error}`);
        return this.page
          .evaluate(() => document.getElementById("setup-link")?.hidden === false)
          .catch(() => false);
      },
      "the title screen",
      timeout,
    );
  }

  /** The files under `dir` of the browser's private file system: path to bytes. */
  async files(dir) {
    // A file that the game replaces while it is being read cannot be read.
    for (let i = 0; ; i++) {
      try {
        return await this.readFiles(dir);
      } catch (e) {
        if (i === 5 || !/NotReadable|NotFound|AbortError/.test(String(e))) throw e;
        await sleep(100);
      }
    }
  }

  async readFiles(dir) {
    const files = await this.page.evaluate(async (dir) => {
      const found = {};
      const walk = async (handle, prefix) => {
        for await (const entry of handle.values()) {
          if (entry.kind === "directory") await walk(entry, `${prefix}${entry.name}/`);
          else {
            const bytes = new Uint8Array(await (await entry.getFile()).arrayBuffer());
            let text = "";
            for (let i = 0; i < bytes.length; i += 32768) {
              text += String.fromCharCode(...bytes.subarray(i, i + 32768));
            }
            found[prefix + entry.name] = btoa(text);
          }
        }
      };
      let handle = await navigator.storage.getDirectory();
      try {
        for (const part of dir.split("/")) handle = await handle.getDirectoryHandle(part);
      } catch {
        return {};
      }
      await walk(handle, "");
      return found;
    }, dir);
    return new Map(Object.entries(files).map(([k, v]) => [k, Buffer.from(v, "base64")]));
  }

  /** Puts `files` (path to bytes) into the private file system, under an emptied `dir`. */
  async store(dir, files) {
    this.server.clear();
    const urls = [...files].map(([path, bytes], i) => {
      this.server.put(String(i), bytes);
      return [path, `/__test/${i}`];
    });
    await this.page.evaluate(
      async (dir, urls) => {
        const root = await navigator.storage.getDirectory();
        const folder = async (path) => {
          let handle = root;
          for (const part of path.split("/").filter(Boolean)) {
            handle = await handle.getDirectoryHandle(part, { create: true });
          }
          return handle;
        };
        const [, parent, name] = /^(.*?)([^/]+)$/.exec(dir);
        await (await folder(parent)).removeEntry(name, { recursive: true }).catch(() => {});
        await Promise.all(
          urls.map(async ([path, url]) => {
            const [, sub, name] = /^(.*?)([^/]+)$/.exec(`${dir}/${path}`);
            const file = await (await folder(sub)).getFileHandle(name, { create: true });
            const out = await file.createWritable();
            await out.write(await (await fetch(url)).arrayBuffer());
            await out.close();
          }),
        );
      },
      dir,
      urls,
    );
  }

  /**
   * Loads the page with a script (crates/mc-client/README.md; `world`, `seed`
   * and `username` besides `actions`) and gives what it wrote: path to bytes.
   */
  async run(script, { query = "", timeout = 60_000 } = {}) {
    await this.start(script, query);
    return this.finish(timeout);
  }

  async start(script, query = "") {
    if (!this.page.url().startsWith(this.server.origin)) await this.blank();
    await this.page.evaluate((s) => sessionStorage.setItem("mcScript", s), JSON.stringify(script));
    await this.goto(query);
    await this.page.evaluate(() => sessionStorage.removeItem("mcScript"));
  }

  async finish(timeout = 60_000) {
    await until(
      async () => {
        const [done, error] = await this.page.evaluate(() => [
          window.mcScriptOutput?.done,
          document.getElementById("error").textContent,
        ]);
        if (error) throw new Error(`the page says: ${error}`);
        return done;
      },
      `the script's end; the last lines:\n${this.log.slice(-5).join("\n")}`,
      timeout,
    );
    const files = await this.page.evaluate(() =>
      [...window.mcScriptOutput.files].map(([path, bytes]) => {
        let text = "";
        for (let i = 0; i < bytes.length; i += 32768) {
          text += String.fromCharCode(...bytes.subarray(i, i + 32768));
        }
        return [path, btoa(text)];
      }),
    );
    return new Map(files.map(([path, bytes]) => [path, Buffer.from(bytes, "base64")]));
  }

  /** Waits until everything the game has queued is in the private file system. */
  async saved() {
    // The game asks before the page is left as long as something is not.
    await until(
      () =>
        this.page.evaluate(() => {
          const e = new Event("beforeunload", { cancelable: true });
          window.dispatchEvent(e);
          return !e.defaultPrevented;
        }),
      "the saves",
    );
  }
}

/** All files under `dir`: path to bytes. */
export async function readTree(dir) {
  const files = new Map();
  for (const entry of await readdir(dir, { recursive: true, withFileTypes: true })) {
    if (!entry.isFile()) continue;
    const path = join(entry.parentPath, entry.name);
    files.set(relative(dir, path).replaceAll("\\", "/"), await readFile(path));
  }
  return files;
}

export function zip(files) {
  return Buffer.from(zipSync(Object.fromEntries(files), { level: 0 }));
}

/** The player's Prism instance as they would zip it; `extra` files on top. */
export async function instanceZip(extra = []) {
  const files = new Map([["instance.cfg", await readFile(join(INSTANCE, "instance.cfg"))]]);
  for (const game of ["minecraft", ".minecraft"]) {
    const resources = await readTree(join(INSTANCE, game, "resources")).catch(() => new Map());
    for (const [path, bytes] of resources) files.set(`${game}/resources/${path}`, bytes);
  }
  for (const [path, bytes] of extra) files.set(path, bytes);
  return zip(files);
}

export async function makeDir(dir) {
  await mkdir(dir, { recursive: true });
  return dir;
}
