fn main() {
    // Build scripts legitimately read cargo's environment; the workspace-wide
    // ban in clippy.toml targets the simulation crates (PLAN_v4 D9).
    #[allow(clippy::disallowed_methods)]
    let target = std::env::var("TARGET").unwrap();
    if target.starts_with("wasm32") {
        // An 8 MB stack: the default is 1 MB, and vanilla's block-update
        // chains recurse deeply (docs/WEB_PORT_PLAN.md, Phase 1).
        println!("cargo::rustc-link-arg-bins=-zstack-size=8388608");
    }
}
