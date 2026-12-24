// disable console on windows for release builds
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

//! The binary: the window and [`mc_client::ClientPlugin`] (vanilla's
//! `Minecraft.main` / `startMainThread`, Minecraft.java:1478-1529: an
//! 854×480 window). `native` is the desktop program with its command line;
//! `web` starts the same game in a browser page (docs/WEB_PORT_PLAN.md).

#[cfg(not(target_arch = "wasm32"))]
mod native;
#[cfg(not(target_arch = "wasm32"))]
use native as target;

#[cfg(target_arch = "wasm32")]
mod web;
#[cfg(target_arch = "wasm32")]
use web as target;

use bevy::app::PluginGroupBuilder;
use bevy::asset::AssetMetaCheck;
use bevy::pbr::PbrPlugin;
use bevy::prelude::*;
use bevy::render::RenderPlugin;
use mc_client::{ClientConfig, ClientPlugin};

fn main() {
    target::main();
}

/// The game's window, before the target's own settings.
fn window() -> Window {
    Window {
        title: "Minecraft Beta 1.7.3 (Rust)".to_string(),
        // src: Minecraft.java:1488 (the canvas's 854×480)
        resolution: (854u32, 480u32).into(),
        ..default()
    }
}

/// The game in `window`, on Bevy's default `plugins`.
fn app(config: ClientConfig, window: Window, plugins: PluginGroupBuilder) -> App {
    let mut app = App::new();
    app.insert_resource(ClearColor(Color::linear_rgb(0.4, 0.4, 0.4)))
        .add_plugins(
            plugins
                .set(WindowPlugin {
                    primary_window: Some(window),
                    // The close button is `Display.isCloseRequested()`: the game
                    // saves and quits itself (Minecraft.java:521-523).
                    close_when_requested: false,
                    ..default()
                })
                .set(AssetPlugin {
                    meta_check: AssetMetaCheck::Never,
                    ..default()
                })
                // The client's materials have no prepass and are not deferred.
                .set(PbrPlugin {
                    prepass_enabled: false,
                    add_default_deferred_lighting_plugin: false,
                    ..default()
                })
                // GL compiles what a frame draws inside that frame: no
                // draw is skipped while its pipeline compiles on another
                // thread (the world's first frames after a load,
                // PARITY_CHECKLIST P8), and no compilation task is left
                // running when the process exits (PERF.md §7's segfault).
                .set(RenderPlugin {
                    synchronous_pipeline_compilation: true,
                    ..default()
                }),
        )
        .add_plugins(ClientPlugin { config });
    app
}
