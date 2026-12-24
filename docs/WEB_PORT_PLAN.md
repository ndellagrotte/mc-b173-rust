# WEB_PORT_PLAN: from native client to browser game

**Status:** all phases done, 2026-12-24; released as v2.0.0. Amends `PLAN_v4.md`: D3 (native target), D6 (audio path), D8 (where Mojang's files come from). D1, D2, D5, D7 and D9 stand.

**Goal:** the same Beta 1.7.3 singleplayer game, with the same proven parity, running from a static web page. The native client is retired once the web client passes Gate W.

## 1. Decisions

| # | Decision | Consequence |
|---|---|---|
| W1 | Web replaces native | Native keeps building until Gate W, as the comparison reference. Removal is the last phase. Unit and golden tests keep running on the host after that |
| W2 | WebGPU only | Needs HTTPS or localhost. Unsupported browsers get a clear message. No WebGL2 workarounds |
| W3 | Player uploads a zip of the `b1.7.3` instance folder, once | Supplies `resources/` (sounds) and optionally `saves/`. Read in the browser, never sent anywhere. **Optional since 2026-12-24:** without it, the browser downloads the sounds from Mojang's server, see Phase 2 |
| W4 | Page fetches `client.jar` from Mojang | The jar is **not** in the instance folder (`paths.rs`, `PRISM_JAR_REL`: it is in Prism's `libraries/`). SHA-1 checked, cached, file picker as fallback |
| W5 | Everything on the main thread at first | Bevy has no wasm threads. No `SharedArrayBuffer`, so any static host works without special headers. A mesh worker is added only if Phase 6 measurements demand it |
| W6 | Files live in OPFS, the browser's private file system | Vanilla McRegion bytes unchanged, so worlds still move to and from the real client |

Out of scope: multiplayer, touch or mobile, texture packs, cloud saves, WebGL2.

## 2. Starting point

**Already in our favour**
- `mc-core`, `mc-nbt` and `mc-sim` have no file, thread or clock access (D9) and passed `cargo check --target wasm32-unknown-unknown` at Gate 4.
- Saves go through one five-method trait, `mc_sim::save::Storage`; `MemoryStorage` already implements it.
- World loading is already incremental (`Game::step_pending`, 25 ms per frame), so it will not freeze a tab.
- `JarAssets::from_bytes` already reads a jar from memory. Import already validates in a `MemoryStorage`.
- The simulation is cheap: 2,000-3,000 ticks/s native against the 20 needed.

**What breaks in a browser**

| Problem | Where | Fixed in |
|---|---|---|
| `Instant::now`, `SystemTime::now` panic | `clock.rs`, `perf.rs` | 1 |
| `thread::sleep` panics | `terrain::power_saver_sleep` | 1 |
| `kira::sound::streaming` does not exist on wasm32, so `sound/mod.rs` **does not compile** | `StreamOutput`, `Live`, `start_stream` | 1 (stub), 5 |
| Command line, Prism lookup, `process::exit`, window icon | `mc-app/src/main.rs`, `paths.rs` | 1 |
| Blocking file I/O and a writer thread | `storage.rs` (`FsStorage`) | 3 |
| Direct `std::fs` outside `Storage` | `import.rs`, `export.rs`, `screenshot.rs`, `script.rs`, `assets.rs`, `sound/mod.rs`, `textures/mod.rs`, `debug.rs` | 1-5 |
| Mesh "background" tasks run on the main thread, up to 16 in a burst | `terrain/mod.rs`, `max_pending_jobs` | 6 |
| Mesh time budget starts at the previous frame's end, so waiting for the display uses it up | `terrain::mark_render_end` | 6 |
| Browser takes Esc to release the mouse; no cursor warping | `input::apply_cursor_grab` | 4 |
| Clipboard reads are asynchronous; the code accepts only immediate ones | `gui/mod.rs:313-321` | 4 |

## 3. Phases

Each phase ends in something that runs. Native must still build, and `cargo test --workspace` must pass, after every phase up to 7.

### Phase 0: Toolchain and two go/no-go checks

1. Install `rustup` (the dev machine currently has no `rustc` on PATH). Add `targets = ["wasm32-unknown-unknown", "wasm32-wasip1"]` to `rust-toolchain.toml`.
2. Install `trunk`, `wasmtime`, and `wasm-bindgen-cli` at **exactly** the `Cargo.lock` version (0.2.129).
3. **Check A, WebGPU on the dev machine.** Run a stock Bevy 0.19 `webgpu` example in Chrome. WebGPU on Linux is still partial, and Asahi's GPU probably needs a browser flag. Record the working browser and flags here. If none works, pick another test machine or reopen W2 before going on.
4. **Check B, simulation correctness on wasm.** Run the golden suite as `wasm32-wasip1` under `wasmtime`, with the repository mounted (`--dir`) at its own path because fixtures are located by `CARGO_MANIFEST_DIR`. Then run the five soaks. This is what catches 32-bit `usize` and float differences.
5. Add both to `ci.yml`: a wasm32 check of the sim crates, and the default golden suite on WASI.

**Exit:** a WebGPU sample renders here; all default fixtures and soaks pass on WASI.

**Results (2026-12-22)**

- **Tools:** Rust 1.99.0, `trunk` 0.22.3, `wasmtime` 52.0.0, `wasm-bindgen` 0.2.129, on Fedora 45 Asahi (aarch64, 16K pages). All prebuilt binaries work.
- **Check A: pass.** Bevy's hosted WebGPU example (`bevy.org/examples-webgpu/`, 3D Scene) renders in Firefox 162 with `dom.webgpu.enabled` set to true in `about:config`. A fresh Firefox profile here has no WebGPU without it (corrected in Phase 1; the note first said "no flags", but the profile used had the preference set). Chrome is not installed and was not tried.
- **Check B: pass.** On WASI, 724 default tests pass and none fail; all five soaks match the oracle, at 885-1,323 ticks/s with the five running at once. Not run on WASI: two `#[should_panic]` tests (a wasm panic aborts, so the test harness skips them) and two tests that need the oracle build.
- **Found and fixed:** `jmath::sqrt` returned a NaN with the wrong sign bit for negative inputs. It failed three `math_sweep_report` tests on wasm and on native ARM alike. x86-64 hardware already gives the expected bits.

To repeat check B from the repository root (add `-p mc-golden --test golden_soak -- --ignored` in place of the packages for the soaks):

```bash
CARGO_TARGET_WASM32_WASIP1_RUNNER="wasmtime run --dir $PWD" \
  cargo test --target wasm32-wasip1 -p mc-core -p mc-nbt -p mc-sim -p mc-golden
```

### Phase 1: Boot to the title screen

1. Add `crates/mc-client/src/platform/` with `native.rs` and `web.rs`: clocks, sleep, local time, file download, storage constructor. This is the only place for `cfg(target_arch = "wasm32")` apart from audio and `mc-app`.
2. Clocks: use `web-time` (already in `Cargo.lock`) in `clock.rs` and `perf.rs`. Local time for screenshot names comes from JS `Date` instead of `libc::localtime_r`.
3. Power saver: on web, skip frames to reach 40 fps instead of sleeping.
4. Sound: put streaming behind a small `MusicOutput` type; the web version is silent for now.
5. `ClientConfig`: let it be built from bytes. `ResourcesDir` becomes a sorted list of names plus a reader, native or web.
6. `mc-app`: split `main` into the native path and an async web path that:
   - checks `navigator.gpu`;
   - fetches the jar from `https://launcher.mojang.com/v1/objects/43db9b498cb67058d2e12d394e6507722e71bb45/client.jar` and checks that SHA-1;
   - starts Bevy with `MemoryStorage`.
7. Window: set `canvas`, `fit_canvas_to_parent` and `prevent_default_event_handling`. Enable Bevy's `webgpu` feature for wasm32 only.
8. Linker: `-zstack-size=8388608`. The wasm default is 1 MB, and vanilla's block-update chains recurse deeply.
9. Add `web/index.html`, `web/style.css`, `Trunk.toml`, and a panic hook that shows the error on the page.

**Exit:** `trunk serve` shows the title screen; a new world generates and renders, silent and unsaved.

**Results (2026-12-22)**

- **Pass**, in headless Firefox 162 on the dev machine, driven over WebDriver BiDi: title screen, options, Create New World, terrain generation, walking and looking around, F3.
- **Also checked:** F2 downloads a PNG named in local time; a failed download, a 404 and a file with the wrong SHA-1 each show their own message, as do missing WebGPU and a panic. "Power saver" updates 38.7 times a second whatever the display does.
- **Against native:** seed 5 seen from the same place (107.5, 71.62, 72.5) shows the same terrain, trees and shoreline in both clients. Spawn points differ from run to run in both, as in vanilla (the search uses a clock-seeded `Random`), so compare by coordinates.
- **Choices:** the stack size is set in `mc-app/build.rs`, not in `RUSTFLAGS`, so every way of building gets it. `MusicOutput` (`sound/music.rs`) replaces `StreamOutput`; its browser half ends each track at once. The jar relies on the browser's HTTP cache (Mojang allows 14 days) until Phase 2 stores it.
- **Not checked:** a visible browser window, so real frame rates and mouse capture are open. Headless Firefox delivers only about 30-50 frames a second here.
- **For Phase 6:** the release `.wasm` is 120 MB, 19 MB with gzip, before `wasm-opt`. About one section is rebuilt per frame, as section 2 predicted for the mesh budget, so distant terrain is still filling in 20 seconds after a world opens. Item 3 there should fix most of it.
- **Memory while building:** a release wasm build and a native test build together exhaust the dev machine's 7.5 GB. Run them one after the other.

### Phase 2: First-run setup

1. Setup page: one drop zone, "Zip your Prism `b1.7.3` instance folder and drop it here", with the folder's location per OS and a link to `b1.7.3-mmc-instance/b1.7.3.zip` for players without one. State that the file stays in the browser.
2. Read the zip with the `zip` crate already in use. Find `instance.cfg` at any depth, then `minecraft/resources/` or `.minecraft/resources/`.
3. Keep only `sound/`, `newsound/`, `music/`, `newmusic/` and `streaming/`, reusing `ResourcesDir::install_resource_kind`. Decode `.mus` records here with `mus::decode_mus`, keeping its file-name quirk.
4. Refuse clearly: not an instance; never launched (no `resources/`); path containing `..`; unreasonable unpacked size.
5. If the zip has `saves/`, offer to import those worlds (wired up in Phase 3).
6. Store jar and sounds in OPFS with a version marker written **last**, so an interrupted setup restarts cleanly. Call `navigator.storage.persist()`. Reload the page afterwards, since wasm memory never shrinks.
7. Offer "Play without sound" and "Replace game files".

**Exit:** a fresh browser profile goes from zip to title screen; a second visit goes straight there, offline from Mojang.

**Results (2026-12-22)**

- **Pass**, in headless Firefox 162 on the dev machine, with the real Prism instance zipped (98 MB unpacked, half of it not the game's). Storing takes about 4 seconds. A second visit reaches the title screen in 1.2 seconds with Mojang blocked.
- **Checked against the instance:** 326 sound files are stored; the 313 that are not records are byte-identical, and a host test compares all of them, records decoded, with what the native client reads.
- **Also checked:** every refusal in item 4 except the size limits (host test only); a failed download, a wrong file from the server and from the player, and the player's own jar; full storage; leaving the page while files are being stored, after which setup starts again.
- **Where things are:** `mc-client/src/instance_zip.rs` reads the zip, `platform/opfs.rs` is the file system, `mc-app/src/web/setup.rs` and `setup.js` are the page. The files are under `game/` in OPFS; `game/version` is the marker.
- **"Replace game files"** is a link in the title screen's corner, hidden while a world is open. It leads to `?setup`, which also works typed in.
- **`persist()`:** Firefox asks the player, and reloading takes the question away. The page asks at the first click or drop, then waits for the answer for at most 15 seconds before it stores anything (until 2026-12-24: before it reloads). Headless Firefox never answers, so the prompt itself is not checked.

**Since 2026-12-24: sounds without a zip**

- "Play" replaces "Play without sound". The page takes Mojang's list of the sounds (`pre-1.6.json`, SHA-1 checked, stored as `game/sounds.json`), and the browser downloads the files from `resources.download.minecraft.net` once and keeps them. The player's own files, if stored, come first.
- **Kept but not read:** that server sends no `access-control-allow-origin`, so a page can neither read its files nor put them into OPFS. It can put them into a cache unread (`fetch` with `no-cors`), from which a service worker (`web/sounds-worker.js`) hands them to media elements, at `sounds/<SHA-1>`. The worker leaves all other requests alone, so it cannot keep an old version of the page.
- **When:** setup downloads the effects (169 files, 2 MB), the game the music and the two records (14 files, 22 MB) while it runs. What is missing is downloaded at the next start; until then it is played from Mojang's server.
- **Room:** Chromium counts about 7 MB for every file a page cannot read, 1.3 GB in all, though the disk holds 24 MB. So the effects of later versions, which share the directory, are left out (`pool::is_of_later_version`), and the download stops when less than 1 GB is left for the worlds.
- **Firefox** cannot play files of more than about 1.1 MB from the cache: for their end it asks at the file's own address, past the service worker. That is `cat` and eight of the twelve music tracks. The game tries each track once after its download, does not keep those that fail, and plays them from Mojang's server.
- **Chromium** empties media elements that have been idle for about half a minute and cannot fill them again from the cache. The effect is then played with a new element, some 40 ms later.
- **Without the cache** (a private window, a browser whose service workers cannot do this, a damaged file), sounds are played from Mojang's server. The page tries one file first, to find out. Safari is not checked: it may be such a browser.
- **No left and right:** Web Audio gives only silence for files that the page cannot read. A server in between would make us serve Mojang's files (D8). With the player's own files, sounds are panned as before.
- **Records:** the `.mus` files are scrambled and cannot be played as they are. Beta 1.7.3 has only the records `13` and `cat`, and the server has both as `.ogg`.
- **Delays** from the play to the sound, for effects loaded ahead, headless on the dev machine: about 25 ms in Chromium and 95 in Firefox the first time, 4 ms after that, sometimes 200 in Firefox.
- **Without the list** the game runs, silent.

### Phase 3: Worlds that persist

1. **`WebStorage`** implements `Storage` over memory plus an ordered write queue. Reads and writes stay synchronous; an async task drains the queue to OPFS.
2. Move the queue logic (`Op`, `queue_op`, `resolve`, coalescing) out of `storage.rs` so both backends and its tests share it.
3. Writing uses `createWritable()`: the file changes only on `close()`, which keeps today's old-or-new promise per file. Implement `rename` as write, then delete, in queue order, so `level.dat`'s backup sequence survives a crash.
4. **At start-up** load `options.txt`, `stats/`, the file index and each world's `level.dat`. **On opening a world** load all its files, including `DIM-1/`, then run the existing load.
5. Add `Game::request_open_world`: a "reading files" stage on the loading screen ahead of `start_world`. Move the callers over: `select_world.rs`, `create_world.rs`, `import_world.rs`, `lib.rs`.
6. **Leaving the page:** save and drain when it becomes hidden; warn on `beforeunload` while writes are pending. The regular autosave (every 40 ticks) limits what a killed tab can lose.
7. Hold a Web Lock so a second tab cannot open the same saves.
8. **Import and export as zips.** Import: file picker, then the existing `validate`, then `WebStorage`. Export: rewrite `export.rs` over `Storage` instead of paths, and download the result.
9. Report quota errors on screen; never drop a save silently.

**Exit:** create, play, reload and continue. Kill the tab during an autosave: the world still opens. A web-made world opens in the Prism client, and `testWorld` imports.

**Results (2026-12-22)**

- **Pass**, in headless Firefox 162 on the dev machine, with one substitution: the Prism client itself was not started. Instead the classes of the original b1.7.3 jar opened the exported worlds without a window with their own save code. All 399 chunks of a web-made world and all 522 of `testWorld` came out with the same blocks, entities and tile entities, and both worlds could be ticked and saved there.
- **Kill during an autosave:** the browser was killed five times while `level.dat_new` was on the disk, at different moments. The world opened every time, no older than the last completed save. A host test also stops the queue after every single operation.
- **Also checked:** hiding the page and leaving it save at once, also at Power saver; the browser asks before leaving an open world, and not on the title screen; a second tab is refused; a zip of `testWorld` imports, and a bad one is refused with nothing kept; an unopened world exports byte for byte as it was imported; deleting a world removes its folder; worlds in the instance zip are offered during setup.
- **Correction (Phase 4):** leaving does not always save. Firefox writes nothing while its question is open, so the last save starts when the player agrees to leave and may not finish. The world stays whole, but up to 2 seconds of play, back to the last autosave, can be lost. Hiding the page first is safe.
- **Full disk:** simulated by making the browser refuse writes. The page says that the game is not being saved, tries again every 3 seconds, and saved everything once writes worked again.
- **Where things are:** `write_queue.rs` is the shared queue, `cached_storage.rs` the storage in memory, `platform/web_storage.rs` the task that writes to `data/` in OPFS, `platform/page.js` the page's half, `world_zip.rs` the zips. The queue is per world, so a full disk does not block deleting one.
- **Frame limit:** a page that is hidden or left gets no more animation frames, so `page.js` runs the waiting one at once and the game saves in it. The Power saver limit therefore skips animation frames now; the event-loop timer of Phase 1 left no frame waiting.
- **Export:** the native client still exports folders through `export.rs`; only the browser uses zips through `Storage`. The folder export can go in Phase 7.
- **Player name:** always `Player` in the browser, because the statistics are filed under it.
- **Not checked:** Chrome and Safari, a visible window, a disk that is really full, and a world with a Nether.

### Phase 4: Input and page behaviour

1. **Mouse capture.** Track `pointerlockchange`. If the lock drops while the game wants it, open the pause menu, since the browser swallows that Esc. Request the lock again only from a click, and retry when the browser's short cooldown rejects it.
2. Skip cursor recentring; `set_cursor_position` is unsupported on web.
3. Check every bound key and F1-F11 with browser shortcuts suppressed. Ctrl+W cannot be blocked; the unsaved-changes warning covers it.
4. Fullscreen (F11) must follow a key press or click. While fullscreen, use the Keyboard Lock API where available so Esc reaches the game.
5. Normalise wheel deltas: browsers report pixels, and the code expects 120 per notch.
6. Handle asynchronous clipboard reads in text fields.
7. Set `HIDE_QUIT_BUTTON` to true on web. Vanilla did exactly this for its browser applet.
8. A hidden tab stops running; confirm it pauses and does not fast-forward on return.
9. Screenshots (F2) download as PNG.

**Exit:** a scripted and a manual pass over every screen, with no stuck keys or lost mouse capture.

**Results (2026-12-22)**

- **Pass.** Scripted, in headless Firefox 162 on the dev machine, which does grant the pointer lock and the full screen; and by hand, by the owner, who found nothing wrong.
- **Mouse:** Esc, or anything else that ends the lock, opens the pause menu, once. Closing a menu with Esc cannot take the mouse again, because browsers do not count Esc as a click: the world then runs, a line on the page says to click, and the next click takes the mouse. The same happens if the lock is refused after a world has loaded. A refusal right after a click is tried again for as long as the browser counts the click. Motion counts only while the lock is held.
- **Keys:** F1-F10, 13 Ctrl combinations, Tab, Space, Backspace, Alt, the arrows and others all reach the game and do nothing in the browser; F2 downloads a PNG. Ctrl and Tab can be bound. Keys and buttons held when the page loses the focus, or released in a menu, do not stick.
- **Full screen:** F11 works both ways, in the world and in menus, and keeps the mouse. The game follows when the browser ends or refuses it. The whole page goes full screen, not the canvas, so that its notices show. Unlike vanilla, losing the focus does not end it. The Keyboard Lock API also holds back Ctrl+W, Ctrl+N and Ctrl+T there.
- **Wheel:** taken from `wheelDeltaY`, 120 a notch in every browser; the pixel deltas that winit passes on differ. A touchpad gives a slot per 120. Shift, the sneak key, turns the wheel sideways in some browsers, which is undone.
- **Clipboard:** the text comes from the page's paste event, so the browser asks nothing. Ctrl+V is kept from winit for that, since it would suppress the event.
- **Hidden tab:** nothing ran in 6 seconds, and nothing was caught up on return. The game comes back to the pause menu.
- **Found and fixed, native too:** the Enter and Tab keys carried no character, so Enter did not confirm the Create and Rename World screens and Tab did not change the field.
- **Where things are:** `platform/input.js` and `platform/web_input.rs`; winit is not asked for the lock or the full screen, because it does not report what became of them.
- **Simulated only:** Chrome's refusal after Esc, its sideways wheel, and touchpads. **Not checked:** Chrome and Safari, and so the Keyboard Lock API; real side buttons; a real touchpad.

### Phase 5: Sound

1. **Effects:** load `sound/` and `newsound/` (about 3.6 MB) into memory at start and play them through `bevy_kira_audio` as now.
2. **Music and records:** implement `MusicOutput` with an `HTMLAudioElement` fed from an OPFS file, routed through Web Audio for volume and panning. About 40 MB of tracks then never enter wasm memory, and decoding stays off the main thread. Set `preservesPitch = false`.
3. Start audio from the "Play" click, or browsers will mute it.
4. Turn `MC_SOUND_LOG` into a URL parameter and compare the log with native.

**Exit:** the sound rows of `PARITY_CHECKLIST.md` pass. Effects do not crackle while chunks load; if they do, that feeds Phase 6, because kira mixes on the main thread here.

**Results (2026-12-22)**

- **Pass**, in headless Firefox 162 on the dev machine, by logs and recordings of the output; and by ear, by the owner (2026-12-23), who found that everything works.
- **Changed from item 1:** effects do not go through kira in the browser, but through Web Audio nodes, like the music. Kira was tried first. It stayed silent after the first click, because its audio context cannot be reached to start it. With that forced, 27 of 338 buffers (8%) came too late while walking into new terrain, by up to 229 ms: it has to deliver every 43 ms from the main thread. The browser now decodes and mixes on its own threads, so Phase 6 has nothing to do for sound. The native client still uses kira.
- **No crackling:** music recorded while new terrain was generated, with 29 of 433 frames longer than 45 ms, has no gap in it (longest silence 0.19 ms).
- **Against native:** 18 of the 33 sound stations of `PARITY_CHECKLIST.md` §6, with the same worlds and inputs, log the same sounds, volumes, ranges and pitches in both clients. The other 15 were not run; the code that decides is shared. `?sound-log` in the address logs to the browser's console.
- **Music and records:** all 26 playable files play; `where are we now.mus` fails, as in vanilla. A record is panned by kira's law (measured), starts and stops with the jukebox; music goes on in the pause menu, follows its slider, stops at OFF, and the next track comes when the game has counted down.
- **First click:** there is no "Play" button on a second visit, so the first click or key anywhere starts the sound. Until then effects are dropped and music waits.
- **Loading:** the 299 effects are read side by side in about 0.16 seconds at start. Each is decoded at its first play, which takes 10-50 ms; all of them decoded would take 76 MB. `portal.travel` is decoded when `portal.trigger` plays, so that it starts before the world change.
- **Where things are:** `sound/web_output.rs` and `web_output.js`; the native half moved to `sound/kira_output.rs` and `music.rs`, which Phase 7 can delete together with the `kira` dependencies.
- **Not checked:** Chrome and Safari (Safari must be able to play OGG Vorbis), a machine without an audio device, and music while the tab is hidden, which goes on as in a native window without the focus.

### Phase 6: Performance and size

1. **Measure first** with the scenarios in `PERF.md` §2.2, using the in-game `perf` counters.
2. **Mesh queue.** Replace the task-pool spawn with a queue that runs `build_section` for a fixed slice of each frame, nearest sections first. Native cost is about 0.34 ms per section with up to ~3,000 sections at Far, so spreading the work matters more than speeding it up.
3. Start the mesh budget at the frame's start on web (`mark_render_end`).
4. **Only if targets are missed:** move `build_section` to a Web Worker by message passing. `ChunkSnapshot` is already a self-contained copy.
5. **Download size:** replace Bevy's broad `2d`/`3d`/`ui` features with the ones used, run `wasm-opt`, serve Brotli, show a progress bar.

| Target (Phase 0 test machine; confirmed by the owner, 2026-12-23) | Value |
|---|---|
| Frame time at Normal distance, walking, p95 | 16.7 ms or less |
| Longest frame during autosave or chunk generation | 50 ms or less |
| Memory after 30 minutes of play | Under 1 GB and level |
| Compressed download | 6 MB or less with Brotli |

**Exit:** targets met, or the misses recorded in `PERF.md` with your approval.

**Results (2026-12-23)**

- **Pass:** the owner confirmed the targets and accepted the three misses below. All figures are in `PERF.md` §9, from Firefox 162 on the dev machine only.
- **Frame time:** the work per frame is 12.6 to 14.6 ms at p95. The time between frames is 18.0 to 19.1 ms, because about 1% of frames skip a refresh of the display. *Just missed, if the target means the time between frames.*
- **Longest frame:** one frame of 54.6 ms in 4 minutes of exploring; all others are under 50 ms. *Just missed.* The frame that ends the loading screen takes about 160 ms and is not counted.
- **Memory:** 408 MB of WebAssembly memory after 30 minutes, and level while the player stays in explored land. Exploring adds about 20 MB a minute, since vanilla never unloads a chunk in single player. *"Level" is missed, and can only be met by leaving vanilla's behaviour.*
- **Download:** 5.0 MB with Brotli 11, 8.7 MB with gzip (19 MB before). Met. Serving Brotli is up to the host, so it belongs to owner item 1.
- **Changed from item 2:** there is no separate queue. `updateRenderers` already picks the nearest sections first, so on the web it meshes them on the spot, until 8 ms into the frame.
- **Item 4, the Web Worker, was not needed:** meshing causes neither of the two misses in time.
- **Found on the way:** autosaves spent 94% of their time in zlib, so the browser saves chunks at level 2. The files are about a third larger, and the real client reads zlib of any level. LTO is not used: it ran the dev machine out of memory, for 0.7 MB.
- **A failed download** of the game now shows a message. Trunk would have hidden the error once the progress bar was in.
- **For Phase 7:** trunk writes absolute addresses, so the page only works at the root of a site. `public_url` in `Trunk.toml` changes that.
- **Not checked:** other browsers and machines, a frame rate above 60 Hz, 30 minutes of nothing but exploring, and exporting a world saved at level 2 to the real client.

### Phase 7: Gate W, then retire native

1. **Automated browser tests.** Let `script.rs` load a script from a URL parameter and return dumps and screenshots to the page. Drive it with Playwright, and compare with the native build on the same seeds.
2. Walk `PARITY_CHECKLIST.md` in the browser and write `docs/GATEW_REVIEW.md`. Cover Chrome, Safari 26+ and Firefox where WebGPU ships.
3. **Owner approves Gate W.** Tag the last native commit `native-final`.
4. Then remove, in one reviewable commit each:
   - `FsStorage`, the Prism lookup in `paths.rs`, the command line, the native `platform` and sound output (`kira_output.rs`, `music.rs`);
   - `tools/portable/`, `build/macos`, `build/windows`, `mc-app/build.rs`;
   - native jobs in `release.yaml`, and the Windows and macOS runners in `ci.yml`.
5. Keep `mc-client` compiling on the host so its unit tests still run, using `MemoryStorage` in place of `TempDir`.
6. `release.yaml` builds the static bundle. Rewrite `RUNNING.md` and `README.md`; mark D3, D6 and D8 amended in `PLAN_v4.md`.

**Exit:** a tagged release produces a folder that runs from any static HTTPS host.

**Results (2026-12-24)**

- **Gate W passed.** `GATEW_REVIEW.md` has the evidence. The owner tried Safari and Chrome in macOS and approved.
- **The last native commit** is `465cf1e`. `tests/web/README.md` says how to compare with it.
- **Changed from item 1:** the tests use Puppeteer, since Playwright cannot drive an installed Firefox. A script comes from a variable the test sets in the page, not from the address: a link could otherwise play with a visitor's worlds.
- **Changed from item 4:** `mc-app/build.rs` stays, for the 8 MB stack the game needs. The task-pool meshing went as well.
- **Changed from item 5:** the host build keeps Bevy's `x11` feature, because `winit` does not compile on Linux without a display backend.
- **Releases:** a `v*` tag puts the page on GitHub Pages and a zip of it on the release. Its addresses are relative, so it runs in any folder; the browser tests serve it from one.
- **Download:** Pages compresses with gzip at best, so it is about 8.7 MB there, not 5. *Missed*, against the target of 6 MB.

## 4. Order and dependencies

`0 → 1 → 2 → 3 → 7`. Phases 4, 5 and 6 can run in parallel after 1; phase 5 needs the files from 2, and the save measurements in 6 need 3. The largest risks sit in Phase 0 (WebGPU here) and Phase 3 (saves).

## 5. Verification

| Layer | How |
|---|---|
| Simulation | Golden suite on host and on WASI in CI; soaks on demand |
| Client logic | Existing `mc-client` unit tests on the host |
| Storage | Shared queue tests on both backends; browser test that kills the tab mid-write |
| Whole game | Playwright with scripted input: set up, create, play, reload, import, export |
| Look and sound | Side-by-side checklist against native, then the Prism client |

CI has no Mojang files, so browser tests that need the jar run locally; CI covers the build and the setup page's error paths.

## 6. Risks

| Risk | Response |
|---|---|
| WebGPU does not work on the dev machine | Phase 0 check A, before any porting |
| Browser deletes stored worlds (cleared data, or Safari after a period without visits) | Ask for persistent storage; prominent export; tell players plainly |
| Main thread overloads: simulation, meshing, rendering and audio share it | Phase 6 slicing, then a mesh worker |
| Large worlds use too much memory, since region files are held whole | Measure on `testWorld` and a large world; if needed, load regions near the player ahead of time |
| A crash loses recent play | Autosave limits it to seconds; the panic hook tells the player to reload |
| Mojang changes the jar URL or its cross-origin header | File picker fallback; jar is cached after the first fetch |
| Mojang takes the sounds away, or refuses them to other sites | Those who have them keep them. For others the game runs without; the player's own files still work |

## 7. Owner items

| # | Decide | By |
|---|---|---|
| 1 | **Where to host, and whether publicly.** `PLAN_v4.md` §7 relies on the repository being private, because the code is transcribed from decompiled source. A public page distributes that code in compiled form. **Decided 2026-12-23:** GitHub Pages, publicly. The repository was public already | Before any public deploy |
| 2 | Confirm the performance targets. **Confirmed 2026-12-23**, with 6 MB for the download | Start of Phase 6 |
| 3 | Approve Gate W and the removal of native. **Approved 2026-12-24** | Phase 7 |
