# Browser tests

These drive the page that `trunk build --release` makes, in Firefox and in
Chromium, both without a window. They use
[Puppeteer](https://pptr.dev), because Playwright cannot drive an installed
Firefox.

```sh
npm ci                                         # once
npx playwright install chromium                # once, for a Chromium
npm run test:page                              # setup page and error messages
npm test                                       # and the whole game
```

- `test/page.test.mjs` needs nothing of Mojang's and runs in CI.
- `test/sounds.test.mjs` needs the client jar, and Mojang's list of the sounds, which
  it downloads once. The sounds themselves are a tone of its own.
- `test/game.test.mjs` needs your Prism instance and the client jar beside it
  (as `docs/RUNNING.md` says); without them it is skipped.

What they use can be changed with environment variables (`lib/env.mjs`):
`MC_BROWSERS` (`firefox,chromium`), `MC_FIREFOX`, `MC_CHROMIUM`,
`MC_CHROMIUM_ARGS`, `MC_INSTANCE`, `MC_WEB_DIST`, `MC_WEB_OUT`, `MC_NATIVE`.

On Linux, Firefox has WebGPU only with `dom.webgpu.enabled`, which the tests set
in a profile of their own, and Chromium only with Vulkan. A machine without a GPU
can use Chromium's software one:

```sh
MC_CHROMIUM_ARGS="--enable-unsafe-webgpu --use-webgpu-adapter=swiftshader --enable-unsafe-swiftshader"
```

## How it works

`lib/server.mjs` serves the page on a port of its own, so every run is a fresh
installation, and stands in for Mojang's servers. `lib/browser.mjs` drives the
page. The game itself is driven by scripts (`crates/mc-client/README.md`): the test
sets `window.mcScript` before the page loads. The page is in a folder of its site, as
on GitHub Pages.

## The comparison with native

The native client was removed in version 2.0. To compare with it, build commit
`465cf1e`, the last that has it, in a worktree of its own, and name the binary
with `MC_NATIVE`:

```sh
git worktree add ../mc-native 465cf1e
(cd ../mc-native && cargo build --release -p mc-app)
export MC_NATIVE=$PWD/../mc-native/target/release/mc_b173
```

`compare.mjs` runs the stations of `docs/PARITY_CHECKLIST.md`
(`lib/stations.mjs`) in the page and in the native client, and reports how far
their pictures, sounds and final states are apart. Nothing is judged by the
script: look at the pictures it marks.

```sh
cargo run --release -p mc-golden --example parity_world -- build/screens/gatew/worlds
cd tests/web
node compare.mjs capture native native
node compare.mjs capture native native2        # the noise: native against itself
node compare.mjs capture firefox firefox
node compare.mjs capture chromium chromium
node compare.mjs report native native2 firefox chromium
```

A third argument to `capture` is a regular expression for the names of the
stations. `MC_JOBS` is how many run at once. Capture one client at a time: under
too much load the pictures come late and browsers stop answering.

Native runs in a KWin of its own that shows nothing (`lib/native.mjs`), so this
needs Linux with KDE.

`tools/parity/run.sh` does the same for the original game: it opens worlds and
takes a picture of each.

`node export.mjs chromium` makes a world in the page, exports it and unpacks it,
for `run.sh` to open.
