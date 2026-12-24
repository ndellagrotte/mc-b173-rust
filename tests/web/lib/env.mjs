// Where things are. Everything can be moved with the environment variables.
import { existsSync, mkdirSync, mkdtempSync } from "node:fs";
import { homedir } from "node:os";
import { join, resolve } from "node:path";

export const ROOT = resolve(import.meta.dirname, "../../..");
/** The page: what `trunk build --release` made. */
export const DIST = process.env.MC_WEB_DIST ?? join(ROOT, "dist/web");
/** Everything the tests write; git ignores it. It holds pictures of Mojang's textures. */
export const OUT = process.env.MC_WEB_OUT ?? join(ROOT, "build/screens/gatew");
/** A new directory for a while. Not in /tmp, which may be memory. */
export function temporary(name) {
  mkdirSync(join(OUT, "tmp"), { recursive: true });
  return mkdtempSync(join(OUT, "tmp", `${name}-`));
}
/** The player's Prism instance and the client jar beside it. */
export const INSTANCE =
  process.env.MC_INSTANCE ?? join(homedir(), ".local/share/PrismLauncher/instances/b1.7.3");
export const JAR = join(
  INSTANCE,
  "../../libraries/com/mojang/minecraft/b1.7.3/minecraft-b1.7.3-client.jar",
);
export const HAVE_GAME_FILES = existsSync(JAR);

/** The browsers to test: `firefox`, `chromium` or both, separated by a comma. */
export const BROWSERS = (process.env.MC_BROWSERS ?? "firefox,chromium").split(",");
export const FIREFOX = process.env.MC_FIREFOX ?? "/usr/bin/firefox";
export const CHROMIUM = process.env.MC_CHROMIUM ?? findChromium();

function findChromium() {
  // The one Playwright downloads: npx playwright install chromium
  const cache = join(homedir(), ".cache/ms-playwright");
  for (const dir of ["chromium-1260/chrome-linux-arm64", "chromium-1260/chrome-linux64"]) {
    if (existsSync(join(cache, dir, "chrome"))) return join(cache, dir, "chrome");
  }
  return "/usr/bin/chromium";
}
