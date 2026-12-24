//! The binary: the game in a browser page (docs/WEB_PORT_PLAN.md), started by
//! `web`. On the host it only says how to run it.

#[cfg(target_arch = "wasm32")]
mod web;

#[cfg(target_arch = "wasm32")]
fn main() {
    web::main();
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    eprintln!("The game runs in a browser: `trunk serve`, then http://localhost:8080 (README.md).");
    std::process::exit(1);
}
