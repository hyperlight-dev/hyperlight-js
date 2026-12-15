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

use hyperlight_js::{LoadedJSSandbox, SandboxBuilder, Script};

#[test]
fn builtin_globals_should_be_defined() {
    let handler = Script::from_content(
        r#"
        function assert(condition, message) {
            if (!condition) {
                throw new Error(message);
            }
        }

        function handler(event) {
            assert(typeof console.log === "function", "console.log should be defined");
            assert(typeof print === "function", "print should be defined");
            assert(typeof require === "function", "require should be defined");
            assert(typeof String.bytesFrom === "function", "String.bytesFrom should be defined");

            return 0;
        }
        "#,
    );

    let event = r#"{}"#;

    let mut sandbox = SandboxBuilder::new()
        .build()
        .unwrap()
        .load_runtime()
        .unwrap();

    sandbox.add_handler("handler", handler).unwrap();

    let mut loaded_sandbox = sandbox.get_loaded_sandbox().unwrap();

    let res = loaded_sandbox
        .handle_event("handler", event.to_string(), None)
        .unwrap();

    assert_eq!(res, "0");
}

fn loaded_sandbox(handler: &str) -> LoadedJSSandbox {
    let mut sandbox = SandboxBuilder::new()
        .build()
        .unwrap()
        .load_runtime()
        .unwrap();
    sandbox
        .add_handler("handler", Script::from_content(handler))
        .unwrap();
    sandbox.get_loaded_sandbox().unwrap()
}

fn math_random_sandbox() -> LoadedJSSandbox {
    loaded_sandbox(
        r#"
        function handler(event) {
            return Array.from({ length: 8 }, () => Math.random());
        }
        "#,
    )
}

fn math_random_values(sandbox: &mut LoadedJSSandbox) -> Vec<f64> {
    let res = sandbox
        .handle_event("handler", "{}".to_string(), None)
        .unwrap();
    serde_json::from_str(&res).unwrap()
}

#[test]
fn math_random_returns_values_in_unit_interval() {
    let mut sandbox = math_random_sandbox();

    let values = math_random_values(&mut sandbox);

    assert!(values.iter().all(|v| (0.0..1.0).contains(v)));
}

#[test]
fn math_random_keeps_builtin_function_shape() {
    let mut sandbox = loaded_sandbox(
        r#"
        function handler(event) {
            const { writable, enumerable, configurable } =
                Object.getOwnPropertyDescriptor(Math, "random");
            return [Math.random.name, Math.random.length, writable, enumerable, configurable];
        }
        "#,
    );

    let res = sandbox
        .handle_event("handler", "{}".to_string(), None)
        .unwrap();
    let res: serde_json::Value = serde_json::from_str(&res).unwrap();

    assert_eq!(res, serde_json::json!(["random", 0, true, false, true]));
}

#[test]
fn math_random_differs_after_snapshot_restore() {
    let mut sandbox = math_random_sandbox();
    let snapshot = sandbox.snapshot().unwrap();

    let first = math_random_values(&mut sandbox);
    sandbox.restore(snapshot.clone()).unwrap();
    let second = math_random_values(&mut sandbox);
    sandbox.restore(snapshot).unwrap();
    let third = math_random_values(&mut sandbox);

    assert_ne!(first, second);
    assert_ne!(second, third);
}

#[test]
fn math_random_differs_across_sandboxes_built_from_same_snapshot() {
    let snapshot = math_random_sandbox().snapshot().unwrap();

    let mut first = SandboxBuilder::from_snapshot(snapshot.clone())
        .build()
        .unwrap();
    let mut second = SandboxBuilder::from_snapshot(snapshot).build().unwrap();

    assert_ne!(
        math_random_values(&mut first),
        math_random_values(&mut second)
    );
}
