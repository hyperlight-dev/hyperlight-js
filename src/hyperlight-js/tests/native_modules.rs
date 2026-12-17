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

//! Integration tests for custom native modules in the Hyperlight VM.
//!
//! These tests require a custom runtime (the `extended_runtime` fixture)
//! built and embedded in `hyperlight-js` via
//! `HYPERLIGHT_JS_RUNTIME_MANIFEST_PATH`. They are marked `#[ignore]` because they
//! cannot run with a normal `cargo test`.
//!
//! To run them, use:
//! ```bash
//! just test-native-modules
//! ```
//!
//! This recipe builds the custom runtime automatically during the host build.

use hyperlight_js::{OciTag, SandboxBuilder, Script, Snapshot};

#[test]
#[ignore]
fn custom_native_module_host_entropy_works_before_and_after_snapshot_restore() {
    let mut sandbox = SandboxBuilder::new()
        .build()
        .unwrap()
        .load_runtime()
        .unwrap();
    sandbox
        .add_handler(
            "entropy",
            Script::from_content("function handler() { return TEST_HOST_ENTROPY(); }"),
        )
        .unwrap();
    let mut loaded = sandbox.get_loaded_sandbox().unwrap();
    let original: Vec<u8> =
        serde_json::from_str(&loaded.handle_event("entropy", "{}".into(), None).unwrap()).unwrap();
    assert_eq!(original.len(), 32);
    assert_ne!(original, [0xa5; 32]);

    let directory = tempfile::tempdir().unwrap();
    let tag = OciTag::new("entropy-ready").unwrap();
    loaded
        .snapshot()
        .unwrap()
        .save(directory.path(), &tag)
        .unwrap();
    let snapshot =
        Snapshot::<hyperlight_js::LoadedJSSandbox>::checked_load(directory.path(), tag).unwrap();
    let mut restored = SandboxBuilder::from_snapshot(snapshot).build().unwrap();
    let restored_bytes: Vec<u8> =
        serde_json::from_str(&restored.handle_event("entropy", "{}".into(), None).unwrap())
            .unwrap();
    assert_eq!(restored_bytes.len(), 32);
    assert_ne!(restored_bytes, [0xa5; 32]);
    assert_ne!(original, restored_bytes);
}

/// Test that a custom native module ("math") can be imported and used
/// from a handler running inside the Hyperlight VM.
#[test]
#[ignore]
fn custom_native_module_works_in_vm() {
    let handler = Script::from_content(
        r#"
        import { add, multiply } from "math";
        export function handler(event) {
            return {
                sum: add(event.a, event.b),
                product: multiply(event.a, event.b),
            };
        }
        "#,
    );

    let mut sandbox = SandboxBuilder::new()
        .build()
        .unwrap()
        .load_runtime()
        .unwrap();

    sandbox.add_handler("compute", handler).unwrap();

    let mut loaded = sandbox.get_loaded_sandbox().unwrap();
    let result = loaded
        .handle_event("compute", r#"{"a":6,"b":7}"#.to_string(), None)
        .unwrap();

    let parsed: serde_json::Value = serde_json::from_str(&result).unwrap();
    assert_eq!(parsed["sum"], 13.0);
    assert_eq!(parsed["product"], 42.0);
}

/// Test that built-in modules still work alongside custom native modules.
#[test]
#[ignore]
fn builtin_modules_work_with_custom_native_module() {
    let handler = Script::from_content(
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
    );

    let mut sandbox = SandboxBuilder::new()
        .build()
        .unwrap()
        .load_runtime()
        .unwrap();

    sandbox.add_handler("combo", handler).unwrap();

    let mut loaded = sandbox.get_loaded_sandbox().unwrap();
    let result = loaded
        .handle_event("combo", r#"{"a":10,"b":32}"#.to_string(), None)
        .unwrap();

    let parsed: serde_json::Value = serde_json::from_str(&result).unwrap();
    assert_eq!(parsed["sum"], 42.0);
    assert_eq!(parsed["digestLength"], 64);
}

/// Test that console.log works alongside custom native modules.
#[test]
#[ignore]
fn console_log_works_with_custom_native_module() {
    let handler = Script::from_content(
        r#"
        import { multiply } from "math";
        export function handler(event) {
            const result = multiply(event.x, event.y);
            console.log("computed: " + result);
            return result;
        }
        "#,
    );

    let mut sandbox = SandboxBuilder::new()
        .build()
        .unwrap()
        .load_runtime()
        .unwrap();

    sandbox.add_handler("log_test", handler).unwrap();

    let mut loaded = sandbox.get_loaded_sandbox().unwrap();
    let result = loaded
        .handle_event("log_test", r#"{"x":6,"y":9}"#.to_string(), None)
        .unwrap();

    assert_eq!(result, "54");
}

/// Test that a persisted, disk-backed snapshot of a `LoadedJSSandbox` using a
/// custom native module ("math") restores correctly and keeps the custom
/// module callable afterwards.
///
/// Custom native modules are compiled directly into the guest binary, unlike
/// host functions, which execute in the host process. Persistent restoration
/// builds directly from the Hyperlight snapshot, so the captured guest runtime
/// already contains the native module and requires no capability reattachment.
#[test]
#[ignore]
fn persistent_snapshot_restores_custom_native_module() {
    let handler = Script::from_content(
        r#"
        import { add, multiply } from "math";
        let calls = 0;
        function handler(event) {
            calls += 1;
            return {
                sum: add(event.a, event.b),
                product: multiply(event.a, event.b),
                calls,
            };
        }
        "#,
    );
    let mut sandbox = SandboxBuilder::new()
        .build()
        .unwrap()
        .load_runtime()
        .unwrap();
    let directory = tempfile::tempdir().unwrap();
    sandbox.add_handler("compute", handler).unwrap();
    let mut loaded = sandbox.get_loaded_sandbox().unwrap();

    // Exercise the custom module once before snapshotting so the restored
    // state's `calls` counter proves guest state (not just the module) came
    // back correctly.
    let result = loaded
        .handle_event("compute", r#"{"a":6,"b":7}"#.to_string(), None)
        .unwrap();
    let result: serde_json::Value = serde_json::from_str(&result).unwrap();
    assert_eq!(result["sum"], 13.0);
    assert_eq!(result["product"], 42.0);
    assert_eq!(result["calls"], 1);

    let snapshot = loaded.snapshot().unwrap();
    snapshot
        .save(
            directory.path(),
            &OciTag::new("custom-module-ready").unwrap(),
        )
        .unwrap();

    let snapshot = Snapshot::<hyperlight_js::LoadedJSSandbox>::checked_load(
        directory.path(),
        OciTag::new("custom-module-ready").unwrap(),
    )
    .unwrap();
    let mut restored = SandboxBuilder::from_snapshot(snapshot).build().unwrap();

    let result = restored
        .handle_event("compute", r#"{"a":10,"b":32}"#.to_string(), None)
        .unwrap();
    let result: serde_json::Value = serde_json::from_str(&result).unwrap();
    assert_eq!(result["sum"], 42.0);
    assert_eq!(result["product"], 320.0);
    assert_eq!(result["calls"], 2);
}
#[test]
#[ignore]
fn custom_globals_and_host_clock_work_in_vm() {
    let mut sandbox = SandboxBuilder::new()
        .build()
        .unwrap()
        .load_runtime()
        .unwrap();
    sandbox
        .add_handler(
            "globals",
            Script::from_content(
                "export function handler() { return { custom: CUSTOM_GLOBAL_TEST, now: Date.now() }; }",
            ),
        )
        .unwrap();
    let before = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis();
    let result = sandbox
        .get_loaded_sandbox()
        .unwrap()
        .handle_event("globals", "{}".to_owned(), None)
        .unwrap();
    let after = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis();
    let parsed: serde_json::Value = serde_json::from_str(&result).unwrap();
    assert_eq!(parsed["custom"], 42);
    let now = parsed["now"].as_u64().unwrap() as u128;
    assert!((before..=after).contains(&now));
}
