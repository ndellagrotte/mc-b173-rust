# Playing the game

`mc_b173` is a Rust rewrite of Minecraft Beta 1.7.3 that runs in a web page:
**https://ndellagrotte.github.io/mc_b1.7.3-rust-rewrite/**

**It contains nothing of Mojang's.** Your browser gets the textures, sounds and
music from Mojang's own servers.

## 1. What you need

- A computer with a mouse and a keyboard, and a browser with WebGPU:

  | Browser | Tested on |
  |---|---|
  | Chrome | macOS, Linux |
  | Safari 26 or newer | macOS |
  | Firefox 162 | Linux, with `dom.webgpu.enabled` set in `about:config` |

  Chrome on Linux may need Vulkan and WebGPU switched on in `chrome://flags`.
  The page says so when WebGPU is missing. Windows has not been tested.
- A connection, for the sounds. Only with sounds of your own (below) can you play
  without one.

## 2. The first visit

Press "Play". The page downloads the client jar, with the textures, from Mojang and
checks it. If that fails, it asks you for the file: in Prism Launcher's folder it is
`libraries/com/mojang/minecraft/b1.7.3/minecraft-b1.7.3-client.jar`. The sounds and
the music are played from Mojang's server when they are needed.

After that the page goes straight to the title screen. "Replace game files", or
`?setup` at the end of the address, brings the setup back. It does not touch your
worlds.

### With the sounds of your own copy

A page can play the files on Mojang's server but not work on them, so you do not
hear whether a sound is to your left or right. With the files of your own
[Prism Launcher](https://prismlauncher.org/) instance you do, and you can play
without a connection. On the setup page, open "Use the sounds of your own copy
instead":

1. Download `b1.7.3.zip` from the page and add it in Prism (*Add Instance →
   Import*). It is an empty instance of Minecraft b1.7.3: two config files.
2. Launch it from Prism once, up to the title screen. Prism then downloads the
   sounds.
3. Zip the instance's folder (`PrismLauncher/instances/b1.7.3`; the page says where
   that is) and drop the zip on the page. The game keeps its sounds, and offers to
   import its worlds. The zip stays in your browser and is never sent anywhere.

## 3. Your worlds

Worlds, options and statistics are kept in the browser, for this page's address
only. Another browser, another profile or a private window has none of them.

**Clearing the site's data deletes your worlds.** A browser that runs out of space
may delete them too, and Safari may after a while without a visit. Export the
worlds you care about.

- **Export:** Singleplayer, select the world, "Export...". You get a zip with the
  world's folder in it. Unpacked into `.minecraft/saves`, it opens in the original
  game.
- **Import:** Singleplayer, "Import...", and choose a zip with a world's folder in
  it. A world with a block or item that Beta 1.7.3 does not have is refused.
- The game runs in one tab at a time.
- It saves as the original does, a little all the time, and everything with "Save
  and quit to title". A tab that is closed in the middle loses the last seconds,
  not the world.

### Worlds from version 0.1

The versions up to 0.1.1 were programs for Linux, Windows and macOS. Their worlds
are folders in

| System | Folder |
|---|---|
| Linux | `~/.local/share/mc_b173/saves` |
| macOS | `~/Library/Application Support/mc_b173/saves` |
| Windows | `%APPDATA%\mc_b173\saves` |
| Portable builds | `data/saves` beside the game |

Zip a world's folder and import the zip.

## 4. Differences from the original

The game itself is meant to be the same. The page around it brings a few
differences:

- **Esc** releases the mouse, because the browser wants it so, and opens the pause
  menu. The next click takes the mouse again.
- **No sound before the first click or key.** Browsers do not allow it.
- **Sounds have no left and right**, unless they are
  [your own](#with-the-sounds-of-your-own-copy). They still fade with the distance.
- **The frame rate** follows the display, whatever "Performance" says, except that
  "Power saver" keeps to about 40 frames a second.
- **Screenshots** (F2) are downloads.
- There is no "Quit Game": close the tab.
- Multiplayer and texture packs are missing.

## 5. Host it yourself

Each [release](https://github.com/ndellagrotte/mc_b1.7.3-rust-rewrite/releases)
has the page as `mc_b173_<version>_web.zip`. Unpack it into any folder of any
static web server. Browsers allow WebGPU only over HTTPS and on `localhost`:

```sh
cd mc_b173_v2.0.0_web
python3 -m http.server 8080        # then http://localhost:8080
```

Have the server compress the `.wasm` file: it is 32 MB, 8.7 MB with gzip and 5 MB
with Brotli. Worlds belong to the page's address, so they do not follow when you
move it.

## 6. Development

You need Rust through `rustup` and [trunk](https://trunkrs.dev):

```sh
trunk serve                        # http://localhost:8080, builds again after a change
trunk build --release              # the page to publish, in dist/web
cargo test --workspace             # the unit and golden tests, without a browser
```

In the page's address, `?sound-log` and `?perf-log` write what the sound engine
does and how long frames take to the browser's console. The browser's own tests
are in `tests/web/README.md`, scripted play in `crates/mc-client/README.md`.

A `v*` tag publishes: `.github/workflows/release.yaml` builds the page, puts it on
GitHub Pages and attaches the zip to the release.
