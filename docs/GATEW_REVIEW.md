# Gate W review (web port, Phase 7)

Written 2026-12-23 for the owner's decision. Gate W is the point after which the
native client is removed (`WEB_PORT_PLAN.md`, W1 and Phase 7). Nothing native has
been deleted.

**Result: everything that can be tested on the dev machine passes. Safari and
Chrome in macOS have not been tried; §5 is the list for that.**

All of it ran on the dev machine: Apple M2, Fedora Asahi, Firefox 162 and Chrome
for Testing 161, both without a window, at 854×480. `tests/web/README.md` says how
to repeat it. Pictures, logs and `compare/report.txt` are in `build/screens/gatew/`
(git-ignored).

## 1. Criteria

| # | Criterion | Result | Evidence |
|---|---|---|---|
| GW-1 | Set up, create, play with mouse and keyboard, F2, save, reload, continue | **pass** in both | `tests/web/test/game.test.mjs` |
| GW-2 | Export; import that export | **pass** in both | the same |
| GW-3 | A browser killed while it saves leaves a whole world | **pass** in both | the same |
| GW-4 | Bad zip, wrong or missing jar, second tab, no WebGPU: each says what is wrong | **pass** in both | `tests/web/test/page.test.mjs` |
| GW-5 | Every block (checklist §3) | **pass** | §2 |
| GW-6 | Every mob (§4) | **pass** | §2 |
| GW-7 | Every screen (§5) | **pass**, one intended difference: no "Quit Game" | §2 |
| GW-8 | Every sound station (§6) | **pass**, by logs | §3 |
| GW-9 | A world with a Nether, and walking through a portal | **pass** in both | views `nether`, `snd_portal_walk` |
| GW-10 | The original game opens a world exported by the browser, saved at zlib level 2 | **pass** from both | §4 |
| GW-11 | Twelve views against the original game | **pass** | §4 |
| GW-12 | Performance and size | **three misses, accepted by the owner** in Phase 6 | `PERF.md` §9 |
| GW-13 | Safari 26+ and Chrome in macOS | **not done** | §5 |
| GW-14 | Workspace: 1,241 tests, clippy for host and wasm32, `cargo fmt --check` | **pass** | run on this tree |
| GW-15 | The new CI job (`web-page`) | **never run**: the branch is not pushed | the same tests pass here |

## 2. Pictures against native

58 runs of the same scripts and worlds in native, native again, Firefox and
Chromium: all 103 views of `parity_world`, the screens, four fog distances, and
`testWorld`. The number is the mean of the largest channel difference of each
pixel, from 0 to 255.

- **Native against itself** gives 0 to 2 for most views, and up to 16 where mobs
  move.
- **Chromium** is about as far from native as native is from itself.
- **Firefox** is up to 9 higher early in a run. It is the vignette: the original
  changes it by 1% a *frame* (`GuiIngame.java:293`), and Firefox drew about 32
  frames a second with two games side by side. The difference is 0 in the middle,
  grows to the corners, and is gone by the 14th view.

The report marks 58 pictures as further apart than native is from itself. All were
looked at, side by side with native. What was seen:

- mobs elsewhere, or attacking (a ghast, cows, a spider), fire and particles;
- distant land that one client had drawn and another had not yet;
- the locked chest in `g25`, which removes itself (`BlockLockedChest.java:56`);
- water that had run further, and pushed the player, in `snd_lavamix`;
- the title's splash text, the missing "Quit Game", and a highlighted button
  under the pointer in `m_options`;
- the vignette.

None of these is a fault of the browser client.

## 3. Sounds

All stations ran, including the 15 that Phase 5 left out. The generator makes 32
`snd_*` views; the checklist counts 33. Of 212 pairs of station and sound, the
volume or range differs in 5, all `fire.fire` or `liquid.water`, whose volumes are
random. Which random sounds occur at all (ghasts, portals, mobs) differs between
two native runs as well.

These are logs of what the game asked for. Phase 5 checked by recording and by ear
that Firefox plays them; nobody has listened to Chromium.

## 4. The original game

`tools/parity/run.sh` starts the original client on this machine, opens worlds and
takes its own screenshots.

- **Twelve views** (`g01`, `g05`, `g14`, `g22`, `g25`, `paint1`, `zoo1`, `zoo2`,
  `things`, `nether`, `death`, `testWorld`) were compared by eye with native and
  Chromium. They agree, apart from mobs, distant land that had not been drawn yet,
  and the arm.
- **The arm** has dark triangles in the original here. With software OpenGL
  (`LIBGL_ALWAYS_SOFTWARE=1`) the original draws it as we do, so it is this
  machine's OpenGL driver.
- **Exports:** a world made in each browser, with a gold wall, a torch and a chest
  set into it, was exported and opened in the original. It shows the same scene.
  The files' zlib header is `78 5e`, a fast level.

## 5. For the owner: Safari 26+ and Chrome in macOS

Needs the built page, and a web server on the Mac: in the page's folder,
`python3 -m http.server 8080`, then `http://localhost:8080`.

In each browser:

1. **Setup:** follow the page with a zipped instance, to the title screen.
2. **Sound:** a button clicks, music plays, a record plays in a jukebox. Safari
   has to be able to play OGG Vorbis; this is the largest unknown.
3. **Mouse:** creating a world takes the mouse; Esc opens the pause menu once; a
   click on "Back to game" takes it again.
4. **Full screen** (F11, or fn+F11): Esc opens the pause menu and does not leave
   the full screen in Chrome. Safari may leave it.
5. **Touchpad:** two fingers move the hotbar one slot at a time, not wildly.
6. **Reload:** play a minute, save and quit, reload, continue: same place.
7. **Export** the world, delete it, **import** the zip, open it.
8. **Speed:** F3 while walking into new land; note the frames a second.

## 6. Misses and limits

- **From Phase 6, accepted:** 18 to 19 ms between frames at p95; one frame of
  54.6 ms in four minutes; memory grows while exploring, as in the original.
- **Download on GitHub Pages:** about 8.7 MB with gzip, over the target of 6 MB,
  which counted on Brotli.
- **Short key presses on a busy machine:** F2 is seen only if it is down when a
  frame looks, as in the original. Under heavy load frames of 350 ms swallowed
  presses of 300 ms. A double click in the world list has 250 ms, also as in the
  original. Two tests failed because of this, and now hold the key and use the
  button.
- **Not checked:** Windows; a real touchpad and side buttons; more than 60 Hz; a
  disk that is really full.

## 7. After approval

The last native commit gets the tag `native-final`, and the removal follows in the
steps of `WEB_PORT_PLAN.md`, Phase 7. After that, comparing with native means
building that tag in a worktree and naming the binary with `MC_NATIVE`.
