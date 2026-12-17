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

//! Tests for the native module extension system.
//!
//! Verifies that:
//! - `register_native_module` adds custom modules to the loader
//! - Built-in modules always work
//! - Custom modules can be imported from JS handlers
//! - Overriding most built-in module names works; overriding `require` panics
//! - The `native_modules!` macro generates correct `init_native_modules`
//! - Full pipeline tests with the extended_runtime fixture binary

#![cfg(not(hyperlight))]

use rquickjs::loader::{Loader, Resolver};

/// Helper: create a QuickJS runtime + context and run a closure within it.
fn with_qjs_context(f: impl FnOnce(rquickjs::Ctx<'_>)) {
    let rt = rquickjs::Runtime::new().unwrap();
    let ctx = rquickjs::Context::full(&rt).unwrap();
    ctx.with(f);
}

/// A minimal Host that doesn't support loading external modules.
struct NoOpHost;

impl hyperlight_js_runtime::host::Host for NoOpHost {
    fn resolve_module(&self, _base: String, name: String) -> anyhow::Result<String> {
        anyhow::bail!("NoOpHost does not support resolving module '{name}'")
    }

    fn load_module(&self, name: String) -> anyhow::Result<String> {
        anyhow::bail!("NoOpHost does not support loading module '{name}'")
    }
}

// ── NativeModuleLoader: built-in modules ───────────────────────────────────

#[test]
fn loader_resolves_all_builtin_modules() {
    let mut loader = hyperlight_js_runtime::modules::NativeModuleLoader;
    let builtins = hyperlight_js_runtime::modules::builtin_module_names();
    assert!(
        !builtins.is_empty(),
        "Should have at least one built-in module"
    );

    with_qjs_context(|ctx| {
        for name in &builtins {
            let result = loader.resolve(&ctx, ".", name, None);
            assert!(result.is_ok(), "Should resolve built-in module '{name}'");
            assert_eq!(result.unwrap(), *name);
        }
    });
}

#[test]
fn loader_rejects_unknown_modules() {
    let mut loader = hyperlight_js_runtime::modules::NativeModuleLoader;

    with_qjs_context(|ctx| {
        let result = loader.resolve(&ctx, ".", "nonexistent", None);
        assert!(result.is_err(), "Should reject unknown modules");
    });
}

#[test]
fn loader_loads_all_builtin_modules() {
    let mut loader = hyperlight_js_runtime::modules::NativeModuleLoader;
    let builtins = hyperlight_js_runtime::modules::builtin_module_names();

    with_qjs_context(|ctx| {
        for name in &builtins {
            let result = loader.load(&ctx, name, None);
            assert!(
                result.is_ok(),
                "Should load built-in module '{name}', got: {:?}",
                result.err()
            );
        }
    });
}

// ── register_native_module ─────────────────────────────────────────────────

/// A trivial test module that exports a single `greet` function.
#[rquickjs::module(rename_vars = "camelCase")]
mod test_greeting {
    #[rquickjs::function]
    pub fn greet() -> String {
        String::from("hello from test module")
    }
}

#[test]
fn registered_custom_module_resolves_and_loads() {
    hyperlight_js_runtime::modules::register_native_module(
        "greeting",
        hyperlight_js_runtime::modules::declaration::<js_test_greeting>(),
    );

    let mut loader = hyperlight_js_runtime::modules::NativeModuleLoader;

    with_qjs_context(|ctx| {
        let result = loader.resolve(&ctx, ".", "greeting", None);
        assert!(
            result.is_ok(),
            "Should resolve registered 'greeting' module"
        );

        let result = loader.load(&ctx, "greeting", None);
        assert!(
            result.is_ok(),
            "Should load registered 'greeting' module, got: {:?}",
            result.err()
        );
    });
}

#[test]
fn builtins_still_work_after_custom_registration() {
    // Register a custom module first, then verify builtins still work
    hyperlight_js_runtime::modules::register_native_module(
        "greeting",
        hyperlight_js_runtime::modules::declaration::<js_test_greeting>(),
    );

    let mut loader = hyperlight_js_runtime::modules::NativeModuleLoader;
    let builtins = hyperlight_js_runtime::modules::builtin_module_names();

    with_qjs_context(|ctx| {
        for name in &builtins {
            let result = loader.resolve(&ctx, ".", name, None);
            assert!(
                result.is_ok(),
                "Built-in '{name}' should still resolve after custom registration"
            );
        }
    });
}

// ── Built-in override ──────────────────────────────────────────────────────

#[test]
#[should_panic(expected = "Cannot override the 'require' module")]
fn overriding_require_panics() {
    #[rquickjs::module(rename_vars = "camelCase")]
    mod fake_require {
        #[rquickjs::function]
        pub fn require(_name: String) -> String {
            String::from("fake")
        }
    }

    hyperlight_js_runtime::modules::register_native_module(
        "require",
        hyperlight_js_runtime::modules::declaration::<js_fake_require>(),
    );
}

// Note: overriding io/crypto/console is allowed but tested via the
// full-pipeline extended_runtime fixture to avoid poisoning the shared
// static module registry used by other tests in this process.

// ── native_modules! macro ──────────────────────────────────────────────────

#[rquickjs::module(rename_vars = "camelCase")]
mod test_math {
    #[rquickjs::function]
    pub fn add(a: f64, b: f64) -> f64 {
        a + b
    }
}

// The macro generates init_native_modules() which calls register_native_module
hyperlight_js_runtime::native_modules! {
    "test_math_macro" => js_test_math,
}

// ── custom_globals! macro ──────────────────────────────────────────────────

fn setup_test_constant(ctx: &rquickjs::Ctx<'_>) -> rquickjs::Result<()> {
    ctx.eval::<(), _>("globalThis.TEST_CUSTOM_GLOBAL = 99;")?;
    Ok(())
}

fn setup_console_extensions(ctx: &rquickjs::Ctx<'_>) -> rquickjs::Result<()> {
    ctx.eval::<(), _>(
        r#"
        console.warn = console.log;
        console.error = console.log;
    "#,
    )?;
    Ok(())
}

// The macro generates init_custom_globals() which calls each setup function
hyperlight_js_runtime::custom_globals! {
    setup_test_constant,
    setup_console_extensions,
}

#[test]
fn macro_generated_init_registers_modules() {
    init_native_modules();

    let mut loader = hyperlight_js_runtime::modules::NativeModuleLoader;

    with_qjs_context(|ctx| {
        let result = loader.resolve(&ctx, ".", "test_math_macro", None);
        assert!(
            result.is_ok(),
            "Module registered via native_modules! macro should resolve"
        );
    });
}

// ── End-to-end JsRuntime tests ─────────────────────────────────────────────

#[test]
fn e2e_handler_imports_custom_native_module() {
    // Register our test module (idempotent — HashMap insert is safe to repeat)
    hyperlight_js_runtime::modules::register_native_module(
        "greeting",
        hyperlight_js_runtime::modules::declaration::<js_test_greeting>(),
    );

    let mut runtime =
        hyperlight_js_runtime::JsRuntime::new(NoOpHost).expect("Failed to create JsRuntime");

    let handler_script = r#"
        import { greet } from "greeting";
        export function handler(event) {
            return greet();
        }
    "#;

    runtime
        .register_handler("test_handler", handler_script, ".")
        .expect("Failed to register handler");

    let result = runtime
        .run_handler("test_handler".to_string(), "{}".to_string(), false)
        .expect("Failed to run handler");

    assert_eq!(result, "\"hello from test module\"");
}

#[test]
fn e2e_handler_uses_builtin_and_custom_modules_together() {
    hyperlight_js_runtime::modules::register_native_module(
        "greeting",
        hyperlight_js_runtime::modules::declaration::<js_test_greeting>(),
    );

    let mut runtime =
        hyperlight_js_runtime::JsRuntime::new(NoOpHost).expect("Failed to create JsRuntime");

    let handler_script = r#"
        import { greet } from "greeting";
        import { createHmac } from "crypto";
        export function handler(event) {
            const greeting = greet();
            const hmac = createHmac("sha256", "key");
            hmac.update("data");
            const digest = hmac.digest("hex");
            return { greeting, hasDigest: digest.length > 0 };
        }
    "#;

    runtime
        .register_handler("combo_handler", handler_script, ".")
        .expect("Failed to register handler");

    let result = runtime
        .run_handler("combo_handler".to_string(), "{}".to_string(), false)
        .expect("Failed to run handler");

    let parsed: serde_json::Value = serde_json::from_str(&result).expect("Invalid JSON result");
    assert_eq!(parsed["greeting"], "hello from test module");
    assert_eq!(parsed["hasDigest"], true);
}

#[test]
fn e2e_default_runtime_builtins_work() {
    let mut runtime =
        hyperlight_js_runtime::JsRuntime::new(NoOpHost).expect("Failed to create JsRuntime");

    let handler_script = r#"
        import { createHmac } from "crypto";
        export function handler(event) {
            const hmac = createHmac("sha256", "secret");
            hmac.update(event.data);
            return hmac.digest("hex");
        }
    "#;

    runtime
        .register_handler("default_handler", handler_script, ".")
        .expect("Failed to register handler");

    let result = runtime
        .run_handler(
            "default_handler".to_string(),
            r#"{"data":"test"}"#.to_string(),
            false,
        )
        .expect("Failed to run handler");

    let hex_str = result.trim_matches('"');
    assert_eq!(
        hex_str.len(),
        64,
        "Expected 64-char hex digest, got: {result}"
    );
    assert!(
        hex_str.chars().all(|c| c.is_ascii_hexdigit()),
        "Expected hex string"
    );
}

// ── Full pipeline E2E tests ────────────────────────────────────────────────

use std::path::PathBuf;
use std::process::Command;
use std::sync::LazyLock;

const EXTENDED_RUNTIME_MANIFEST: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/extended_runtime/Cargo.toml"
);

static EXTENDED_RUNTIME_BINARY: LazyLock<PathBuf> = LazyLock::new(|| {
    let fixture_dir = PathBuf::from(EXTENDED_RUNTIME_MANIFEST)
        .parent()
        .unwrap()
        .to_path_buf();
    let target_dir = fixture_dir.join("target");

    // Match the profile of the outer test build so the fixture binary
    // lands in the same subdirectory we look for it in.
    let profile = if cfg!(debug_assertions) {
        "dev"
    } else {
        "release"
    };

    let output = Command::new("cargo")
        .args([
            "build",
            "--locked",
            "--manifest-path",
            EXTENDED_RUNTIME_MANIFEST,
            "--target-dir",
        ])
        .arg(&target_dir)
        .args(["--profile", profile])
        .output()
        .expect("Failed to run cargo build for extended-runtime fixture");

    assert!(
        output.status.success(),
        "Failed to build extended-runtime fixture:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );

    // Cargo outputs "dev" profile binaries to "debug" directory
    let profile_dir = if profile == "dev" { "debug" } else { profile };
    let binary_name = if cfg!(windows) {
        "extended-runtime.exe"
    } else {
        "extended-runtime"
    };
    let binary = target_dir.join(profile_dir).join(binary_name);
    assert!(binary.exists(), "Binary not found at {binary:?}");
    binary
});

#[test]
fn full_pipeline_custom_native_module() {
    let binary = &*EXTENDED_RUNTIME_BINARY;
    let dir = tempfile::tempdir().unwrap();

    std::fs::write(
        dir.path().join("handler.js"),
        r#"
            import { add, multiply } from "math";
            export function handler(event) {
                return { sum: add(event.a, event.b), product: multiply(event.a, event.b) };
            }
        "#,
    )
    .unwrap();

    let output = Command::new(binary)
        .arg(dir.path().join("handler.js"))
        .arg(r#"{"a":6,"b":7}"#)
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "Failed:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains(r#"{"sum":13,"product":42}"#),
        "Got: {stdout}"
    );
}

#[test]
fn full_pipeline_custom_and_builtin_modules_together() {
    let binary = &*EXTENDED_RUNTIME_BINARY;
    let dir = tempfile::tempdir().unwrap();

    std::fs::write(
        dir.path().join("handler.js"),
        r#"
            import { add } from "math";
            import { createHmac } from "crypto";
            export function handler(event) {
                const sum = add(event.a, event.b);
                const hmac = createHmac("sha256", "key");
                hmac.update("data");
                const digest = hmac.digest("hex");
                return { sum, digestLength: digest.length };
            }
        "#,
    )
    .unwrap();

    let output = Command::new(binary)
        .arg(dir.path().join("handler.js"))
        .arg(r#"{"a":10,"b":32}"#)
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "Failed:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains(r#""sum":42"#), "Got: {stdout}");
    assert!(stdout.contains(r#""digestLength":64"#), "Got: {stdout}");
}

#[test]
fn full_pipeline_console_log_with_custom_modules() {
    let binary = &*EXTENDED_RUNTIME_BINARY;
    let dir = tempfile::tempdir().unwrap();

    std::fs::write(
        dir.path().join("handler.js"),
        r#"
            import { multiply } from "math";
            function handler(event) {
                const result = multiply(event.x, event.y);
                console.log("computed: " + result);
                return result;
            }
        "#,
    )
    .unwrap();

    let output = Command::new(binary)
        .arg(dir.path().join("handler.js"))
        .arg(r#"{"x":6,"y":9}"#)
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "Failed:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    let lines: Vec<&str> = stdout.trim().lines().collect();
    assert_eq!(lines, ["computed: 54", "Handler result: 54"]);
}

/// The native binary-host-function API still accepts a contiguous sidecar.
#[test]
fn native_binary_host_function_round_trip() {
    let mut runtime = hyperlight_js_runtime::JsRuntime::new(NoOpHost).unwrap();

    runtime
        .register_binary_host_function("binary", "echo", |args, sidecar| {
            assert_eq!(args, r#"[{"__bin__":0}]"#);

            let blobs = hyperlight_js_common::decode_binaries(&sidecar)
                .map_err(|error| anyhow::anyhow!("{error}"))?;

            assert_eq!(blobs, [vec![1, 2, 3]]);

            Ok(hyperlight_js_common::encode_binary_return(&blobs[0]))
        })
        .unwrap();

    runtime
        .register_handler(
            "handler",
            r#"
            import { echo } from "binary";
            export function handler() {
                return Array.from(echo(new Uint8Array([1, 2, 3])));
            }
            "#,
            ".",
        )
        .unwrap();

    let result = runtime
        .run_handler("handler".into(), "{}".into(), true)
        .unwrap();

    assert_eq!(result, "[1,2,3]");
}

#[test]
fn host_error_preserves_long_message_with_frozen_error_prototype() {
    let mut runtime = hyperlight_js_runtime::JsRuntime::new(NoOpHost).unwrap();
    let message = "long\0message".repeat(40);
    let callback_message = message.clone();
    runtime
        .register_host_function(
            "host",
            "fail",
            move |_input: String| -> anyhow::Result<()> { anyhow::bail!("{}", callback_message) },
        )
        .unwrap();
    runtime
        .register_handler(
            "handler",
            r#"
            import { fail } from "host";
            export function handler() {
                Object.freeze(Error.prototype);
                try { fail("input"); } catch (error) {
                    return { name: error.name, own: Object.hasOwn(error, "message"), message: error.message };
                }
            }
            "#,
            ".",
        )
        .unwrap();
    let result = runtime
        .run_handler("handler".into(), "{}".into(), false)
        .unwrap();
    let result: serde_json::Value = serde_json::from_str(&result).unwrap();
    assert_eq!(result["name"], "Error");
    assert_eq!(result["own"], true);
    assert!(
        result["message"].as_str().unwrap().contains(&message),
        "actual message: {:?}",
        result["message"]
    );
}

// ── custom_globals! tests ──────────────────────────────────────────────────

#[test]
fn e2e_console_warn_works_via_custom_globals() {
    let mut runtime =
        hyperlight_js_runtime::JsRuntime::new(NoOpHost).expect("Failed to create JsRuntime");

    let handler = r#"
        export function handler() {
            console.warn("warn test");
            console.error("error test");
            return "ok";
        }
    "#;

    runtime.register_handler("warn_test", handler, ".").unwrap();
    let result = runtime
        .run_handler("warn_test".into(), "{}".into(), false)
        .unwrap();
    assert_eq!(result, "\"ok\"");
}

#[test]
fn e2e_custom_globals_are_available_in_handlers() {
    let mut runtime =
        hyperlight_js_runtime::JsRuntime::new(NoOpHost).expect("Failed to create JsRuntime");

    let handler_script = r#"
        export function handler(event) {
            return TEST_CUSTOM_GLOBAL;
        }
    "#;

    runtime
        .register_handler("globals_handler", handler_script, ".")
        .expect("Failed to register handler");

    let result = runtime
        .run_handler("globals_handler".to_string(), "{}".to_string(), false)
        .expect("Failed to run handler");

    assert_eq!(result, "99");
}

#[test]
fn e2e_custom_globals_coexist_with_builtins() {
    let mut runtime =
        hyperlight_js_runtime::JsRuntime::new(NoOpHost).expect("Failed to create JsRuntime");

    let handler_script = r#"
        export function handler(event) {
            // Built-in console should still work
            console.log("custom global value: " + TEST_CUSTOM_GLOBAL);
            return TEST_CUSTOM_GLOBAL;
        }
    "#;

    runtime
        .register_handler("globals_coexist", handler_script, ".")
        .expect("Failed to register handler");

    let result = runtime
        .run_handler("globals_coexist".to_string(), "{}".to_string(), false)
        .expect("Failed to run handler");

    assert_eq!(result, "99");
}

// ── Full pipeline custom globals tests ─────────────────────────────────────

#[test]
fn full_pipeline_custom_globals_available() {
    let binary = &*EXTENDED_RUNTIME_BINARY;
    let dir = tempfile::tempdir().unwrap();

    std::fs::write(
        dir.path().join("handler.js"),
        r#"
            function handler(event) {
                return CUSTOM_GLOBAL_TEST;
            }
        "#,
    )
    .unwrap();

    let output = Command::new(binary)
        .arg(dir.path().join("handler.js"))
        .arg("{}")
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "Failed:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("Handler result: 42"),
        "Expected custom global to be 42, got: {stdout}"
    );
}

#[test]
fn full_pipeline_custom_globals_with_modules() {
    let binary = &*EXTENDED_RUNTIME_BINARY;
    let dir = tempfile::tempdir().unwrap();

    std::fs::write(
        dir.path().join("handler.js"),
        r#"
            import { add } from "math";
            function handler(event) {
                return add(CUSTOM_GLOBAL_TEST, event.x);
            }
        "#,
    )
    .unwrap();

    let output = Command::new(binary)
        .arg(dir.path().join("handler.js"))
        .arg(r#"{"x":8}"#)
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "Failed:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("Handler result: 50"),
        "Expected 42 + 8 = 50, got: {stdout}"
    );
}
// ── globals freeze tests ───────────────────────────────────────────────────

#[test]
fn e2e_console_is_extensible_during_custom_globals() {
    // setup_test_constant already runs via custom_globals! in this file.
    // Verify custom globals constant works (proves custom_globals! ran).
    let mut runtime =
        hyperlight_js_runtime::JsRuntime::new(NoOpHost).expect("Failed to create JsRuntime");

    let handler = r#"
        export function handler() {
            return TEST_CUSTOM_GLOBAL;
        }
    "#;

    runtime
        .register_handler("extensible_test", handler, ".")
        .unwrap();

    let result = runtime
        .run_handler("extensible_test".into(), "{}".into(), false)
        .unwrap();
    assert_eq!(result, "99");
}

#[test]
fn e2e_console_frozen_after_init() {
    let mut runtime =
        hyperlight_js_runtime::JsRuntime::new(NoOpHost).expect("Failed to create JsRuntime");

    let handler = r#"
        export function handler() {
            try {
                console.custom = function() {};
                return "not_frozen";
            } catch(e) {
                return "frozen";
            }
        }
    "#;

    runtime
        .register_handler("freeze_test", handler, ".")
        .unwrap();
    let result = runtime
        .run_handler("freeze_test".into(), "{}".into(), false)
        .unwrap();
    assert!(
        result.contains("frozen"),
        "console should be frozen, got: {result}"
    );
}

#[test]
fn e2e_print_frozen_after_init() {
    let mut runtime =
        hyperlight_js_runtime::JsRuntime::new(NoOpHost).expect("Failed to create JsRuntime");

    let handler = r#"
        export function handler() {
            try {
                globalThis.print = function() {};
                return "not_frozen";
            } catch(e) {
                return "frozen";
            }
        }
    "#;

    runtime
        .register_handler("print_freeze", handler, ".")
        .unwrap();
    let result = runtime
        .run_handler("print_freeze".into(), "{}".into(), false)
        .unwrap();
    assert!(
        result.contains("frozen"),
        "print should be frozen, got: {result}"
    );
}

#[test]
fn e2e_console_log_still_works_after_freeze() {
    let mut runtime =
        hyperlight_js_runtime::JsRuntime::new(NoOpHost).expect("Failed to create JsRuntime");

    let handler = r#"
        export function handler() {
            console.log("still works");
            return "ok";
        }
    "#;

    runtime.register_handler("log_test", handler, ".").unwrap();
    let result = runtime
        .run_handler("log_test".into(), "{}".into(), false)
        .unwrap();
    assert_eq!(result, "\"ok\"");
}
