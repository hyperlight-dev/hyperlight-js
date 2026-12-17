/*
Copyright 2026  The Hyperlight Authors.

Licensed under the Apache License, Version 2.0 (the "License");
you may not use this file except in compliance with the License.
You may obtain a copy of the License at

    http://www.apache.org/licenses/LICENSE-2.0

Unless required by applicable law or agreed to in writing, software
distributed under the License is distributed on an "AS IS" BASIS,
WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
See the License for the specific language governing permissions and
limitations under the License.
*/

//! An extended runtime binary that demonstrates adding custom native modules
//! to hyperlight-js-runtime using the `native_modules!` macro.
//!
//! This binary works for both native (CLI) testing and as a Hyperlight guest.
//! The lib provides all hyperlight guest infrastructure — no copying needed.

#![cfg_attr(hyperlight, no_std)]
#![cfg_attr(hyperlight, no_main)]

// Use the shared math module
use native_math::js_math;

// Register "math" into the global native module registry.
// Built-in modules (io, crypto, console, require) are inherited automatically.
hyperlight_js_runtime::native_modules! {
    "math" => js_math,
}

// Register custom globals for the extended runtime.
fn setup_test_global(ctx: &rquickjs::Ctx<'_>) -> rquickjs::Result<()> {
    ctx.eval::<(), _>("globalThis.CUSTOM_GLOBAL_TEST = 42;")?;
    #[cfg(hyperlight)]
    ctx.globals().set(
        "TEST_HOST_ENTROPY",
        rquickjs::function::Func::from(|| {
            let mut bytes = [0xa5u8; 32];
            let result = unsafe { hyperlight_getentropy(bytes.as_mut_ptr(), bytes.len()) };
            (result == 0).then(|| bytes.to_vec())
        }),
    )?;
    Ok(())
}

hyperlight_js_runtime::custom_globals! {
    setup_test_global,
}

// ── Native CLI entry point (for dev/testing) ───────────────────────────────

#[cfg(not(hyperlight))]
fn main() -> anyhow::Result<()> {
    use std::path::Path;
    use std::{env, fs};

    let args: Vec<String> = env::args().collect();
    if args.len() < 3 {
        let program = args.first().map(|s| s.as_str()).unwrap_or("extended_runtime");
        eprintln!("Usage: {program} <handler_file> <event_json>");
        return Err(anyhow::anyhow!(
            "missing required arguments: <handler_file> and <event_json>"
        ));
    }
    let file = std::path::PathBuf::from(&args[1]);
    let event = &args[2];

    let handler_script = fs::read_to_string(&file)?;
    let handler_pwd = file.parent().unwrap_or_else(|| Path::new("."));
    env::set_current_dir(handler_pwd)?;

    struct NoOpHost;
    impl hyperlight_js_runtime::host::Host for NoOpHost {
        fn resolve_module(&self, _base: String, name: String) -> anyhow::Result<String> {
            anyhow::bail!("Module '{name}' not found")
        }
        fn load_module(&self, name: String) -> anyhow::Result<String> {
            anyhow::bail!("Module '{name}' not found")
        }
    }

    let mut runtime = hyperlight_js_runtime::JsRuntime::new(NoOpHost)?;
    runtime.register_handler("handler", handler_script, ".")?;

    let result = runtime.run_handler("handler".into(), event.clone(), false)?;
    println!("Handler result: {result}");
    Ok(())
}

// For hyperlight builds: the lib's `guest` module provides hyperlight_main,
// guest_dispatch_function, and all plumbing. Nothing else needed here.

// Force the guest module to be linked for hyperlight builds.
#[cfg(hyperlight)]
unsafe extern "C" {
    fn hyperlight_main();
    fn hyperlight_getentropy(buf: *mut u8, len: usize) -> u32;
}

#[cfg(hyperlight)]
#[used]
static _FORCE_GUEST_LINK: unsafe extern "C" fn() = hyperlight_main;
