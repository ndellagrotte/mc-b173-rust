# mc_b1.7.3-rust-rewrite

A Rust + [Bevy](https://bevyengine.org) rewrite of Minecraft Beta 1.7.3 that
aims at vanilla singleplayer parity. The simulation (world, blocks, entities,
generation, saves) is plain Rust transcribed from the deobfuscated vanilla
source; Bevy is only the shell (window, input, rendering, UI, audio). Parity is
proven by golden fixtures generated from the vanilla Java code running under a
JVM oracle. Worlds use the vanilla McRegion format and open unchanged.

**Play it: https://ndellagrotte.github.io/mc_b1.7.3-rust-rewrite/** It needs a
browser with WebGPU and the files of your own copy of the game;
[`docs/RUNNING.md`](docs/RUNNING.md) says how.

## Status

Singleplayer is complete, from the title screen to the Nether: create, play,
save, import and export worlds. Every block, screen, mob and sound has been
compared side by side with the original game (`docs/PARITY_CHECKLIST.md`,
`docs/GATE4_REVIEW.md`), and the browser version with the native one that came
before it (`docs/GATEW_REVIEW.md`). Multiplayer and texture packs are missing.

Since version 2.0 the game runs in the browser only. The last native version is
[v0.1.1](https://github.com/ndellagrotte/mc_b1.7.3-rust-rewrite/releases/tag/v0.1.1);
its worlds can be [moved over](docs/RUNNING.md#worlds-from-version-01).

## Build and run

Rust comes through [`rustup`](https://rustup.rs), which reads the version and the
targets from `rust-toolchain.toml`. `~/.cargo/bin` has to come before a `cargo` of
your system on PATH. The page is built by [trunk](https://trunkrs.dev).

```
trunk serve                                    # http://localhost:8080
trunk build --release                          # the page to publish, in dist/web
cargo test --workspace
cargo clippy --workspace --all-targets --all-features -- -Dwarnings
```

- **This project ships no Mojang assets.** On the first visit the page asks for a
  zipped Prism Launcher `b1.7.3` instance, for the sounds, and downloads the client
  jar from Mojang.
- The Java oracle that generates the golden fixtures needs a JDK, 21 or newer, and
  the read-only reference tree under `.reference/` (`docs/REFERENCES.md`). It is
  git-ignored and never committed. The tests do not need it.
- The browser tests are in [`tests/web`](tests/web/README.md); performance is in
  [`docs/PERF.md`](docs/PERF.md).

## Layout

```
Cargo.toml                 workspace: members = ["crates/*"], shared [workspace.dependencies], lints
rust-toolchain.toml  clippy.toml
crates/
  mc-core/                 Java RNG, math, AABB, Java-order collections (no deps)
  mc-nbt/                  NBT tags 0-10 (flate2)
  mc-sim/                  the simulation: block, item, world, worldgen, entity, inventory, save
  mc-golden/               golden-fixture harness (serde, serde_json)
  mc-client/               Bevy shell: ClientPlugin
  mc-app/                  the program in the page: setup, then the game
web/  Trunk.toml           the page and its build
tools/oracle/              Java harness sources; build.sh, regen.sh
tools/parity/              opens worlds in the original game and takes pictures
b1.7.3-mmc-instance/       Prism Launcher instance export to import (b1.7.3.zip: instance.cfg, mmc-pack.json)
tests/golden/<area>/<name>/{scenario.json, expected.jsonl}
tests/web/                 browser tests, and the comparison with the native version
docs/                      PLAN_v*.md, ADRs, mappings.md, REFERENCES.md; handoff/ (Phase 4 orchestration records)
credits/                   CREDITS.md, licenses/
assets/                    project-owned files only
.github/workflows/         ci.yml (+ golden-regen, soak), release.yaml
.reference/                git-ignored inputs (docs/REFERENCES.md)
```

## Plan

The master plan is [`docs/PLAN_v4.md`](docs/PLAN_v4.md). Earlier versions and
the blueprint are kept in `docs/` as history.
The move to the browser is [`docs/WEB_PORT_PLAN.md`](docs/WEB_PORT_PLAN.md).

## Credits

> Parts of this project are adapted from
> [MinecraftOSS](https://github.com/chasmlol/2010-rust-rewrite-mashup) by
> **chasmlol**, from the `2010-rust-rewrite-mashup` repository (commit
> `4013a68`), used under the Apache License 2.0. Adapted files are marked in
> their headers; see `NOTICE` and `credits/licenses/MinecraftOSS_Apache-2.0.md`.

`crates/mc-core/src/strict_math.rs` transcribes fdlibm 5.3 (Sun Microsystems; freely
redistributable provided its notice is preserved, which the file does) so that
`mc_core::jmath` reproduces Java's `StrictMath` bit for bit.

The page's icon is the Bevy icon, used under its
[MIT licence](credits/licenses/Bevy_MIT_License.md).

## Licence

This project's own code is released under [CC0 1.0 Universal](LICENSE), as
inherited from the Bevy game template it was generated from. Code adapted from
MinecraftOSS is under the Apache License 2.0, as noted above and in `NOTICE`.
Nothing of Mojang's is included.
