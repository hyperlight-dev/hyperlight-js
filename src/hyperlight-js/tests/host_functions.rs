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
//! Test for host modules / functions.

#![allow(clippy::disallowed_macros)]

use std::cell::RefCell;
use std::sync::Once;

use hyperlight_js::{
    HostFunctionModule, JSSandbox, LoadedJSSandbox, SandboxBuilder, Script, Snapshot,
};
use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id};
use tracing::{Metadata, Subscriber};
use tracing_subscriber::layer::{Context, Layer, SubscriberExt};

#[test]
fn can_call_host_functions() {
    let handler = Script::from_content(
        r#"
        import * as host from "host";
        import * as utils from "utils";
        function handler(event) {
            let a = host.print("Hello, World!!");
            let b = 24;
            let c = utils.add(a, b);
            return { c };
        }
        "#,
    );

    let event = r#"{}"#;

    let mut host = HostFunctionModule::new("host");
    host.register("print", |msg: String| {
        assert_eq!(msg, "Hello, World!!");
        42
    });
    let mut utils = HostFunctionModule::new("utils");
    utils.register("add", |a: i32, b: i32| {
        assert_eq!(a, 42);
        assert_eq!(b, 24);
        66
    });
    let proto_js_sandbox = SandboxBuilder::new()
        .with_host_function_modules([host, utils])
        .build()
        .unwrap();

    let mut sandbox = proto_js_sandbox.load_runtime().unwrap();

    sandbox.add_handler("handler", handler).unwrap();

    let mut loaded_sandbox = sandbox.get_loaded_sandbox().unwrap();

    let res = loaded_sandbox
        .handle_event("handler", event.to_string(), None)
        .unwrap();

    assert_eq!(res, r#"{"c":66}"#);
}

#[test]
fn should_fail_for_invalid_host_function() {
    let handler = Script::from_content(
        r#"
        import * as host from "host";
        function handler(event) {
            host.print2("Hello, World!!");
            return { };
        }
        "#,
    );

    let event = r#"{}"#;

    let mut host = HostFunctionModule::new("host");
    host.register("print", |msg: String| {
        assert_eq!(msg, "Hello, World!!");
        42
    });
    let mut utils = HostFunctionModule::new("utils");
    utils.register("add", |a: i32, b: i32| {
        assert_eq!(a, 42);
        assert_eq!(b, 24);
        66
    });
    let proto_js_sandbox = SandboxBuilder::new()
        .with_host_function_modules([host, utils])
        .build()
        .unwrap();

    let mut sandbox = proto_js_sandbox.load_runtime().unwrap();

    sandbox.add_handler("handler", handler).unwrap();

    let mut loaded_sandbox = sandbox.get_loaded_sandbox().unwrap();

    let res = loaded_sandbox
        .handle_event("handler", event.to_string(), None)
        .unwrap_err();

    println!("Error: {:?}", res);
}

#[test]
fn host_modules_should_contain_all_host_functions() {
    let handler = Script::from_content(
        r#"
        import * as host from "host";
        function handler(event) {;
            return Object.keys(host);
        }
        "#,
    );

    let event = r#"{}"#;

    let mut host = HostFunctionModule::new("host");
    host.register("life", || 42);
    host.register("add", |a: i32, b: i32| a + b);
    host.register("hello", || String::from("Hello, World!"));
    host.register("no-op", || String::from("Hello, World!"));
    let proto_js_sandbox = SandboxBuilder::new()
        .with_host_function_modules([host])
        .build()
        .unwrap();

    let mut sandbox = proto_js_sandbox.load_runtime().unwrap();

    sandbox.add_handler("handler", handler).unwrap();

    let mut loaded_sandbox = sandbox.get_loaded_sandbox().unwrap();

    let res = loaded_sandbox
        .handle_event("handler", event.to_string(), None)
        .unwrap();

    let mut res: Vec<String> = serde_json::from_str(&res).unwrap();
    res.sort();

    assert_eq!(res, &["add", "hello", "life", "no-op"]);
}

#[test]
fn host_fn_call_should_fail_if_wrong_arg_types() {
    let handler = Script::from_content(
        r#"
        import * as host from "host";
        function handler(event) {;
            return host.add("10", "32");
        }
        "#,
    );

    let event = r#"{}"#;

    let mut host = HostFunctionModule::new("host");
    host.register("add", |a: i32, b: i32| a + b);
    let proto_js_sandbox = SandboxBuilder::new()
        .with_host_function_modules([host])
        .build()
        .unwrap();

    let mut sandbox = proto_js_sandbox.load_runtime().unwrap();

    sandbox.add_handler("handler", handler).unwrap();

    let mut loaded_sandbox = sandbox.get_loaded_sandbox().unwrap();

    let err = loaded_sandbox
        .handle_event("handler", event.to_string(), None)
        .unwrap_err();

    assert!(err.to_string().contains("HostFunctionError"));
}

#[test]
fn host_fn_with_unusual_names() {
    let handler = Script::from_content(
        r#"
        import * as host from "host";
        function handler(event) {;
            return host["scoped/add/😊"](10, 32);
        }
        "#,
    );

    let event = r#"{}"#;

    let mut host = HostFunctionModule::new("host");
    host.register("scoped/add/😊", |a: i32, b: i32| a + b);
    let proto_js_sandbox = SandboxBuilder::new()
        .with_host_function_modules([host])
        .build()
        .unwrap();

    let mut sandbox = proto_js_sandbox.load_runtime().unwrap();

    sandbox.add_handler("handler", handler).unwrap();

    let mut loaded_sandbox = sandbox.get_loaded_sandbox().unwrap();

    let res = loaded_sandbox
        .handle_event("handler", event.to_string(), None)
        .unwrap();

    assert!(res == "42");
}

/// Minimum pools allow external event data and a callback larger than a small slot.
#[test]
fn minimum_pool_pages_support_host_callbacks() {
    let event = serde_json::to_string(&"x".repeat(1024)).unwrap();

    for (size, input_pages, output_pages) in [
        (256, 1, 2),
        (3001, 2, 3),
        (16 * 1024, 8, 9),
        (32 * 1024, 16, 17),
    ] {
        let builder = SandboxBuilder::new()
            .with_input_transport_pool_pages(1)
            .with_output_transport_pool_pages(1)
            .with_input_transport_buffer_size(size)
            .with_output_transport_buffer_size(size);

        assert_eq!(builder.input_transport().pool_pages, input_pages);
        assert_eq!(builder.output_transport().pool_pages, output_pages);

        let mut host = HostFunctionModule::new("host");
        host.register("echo", |value: String| value);
        let proto = builder.with_host_function_modules([host]).build().unwrap();

        let mut sandbox = proto.load_runtime().unwrap();
        sandbox
            .add_handler(
                "handler",
                Script::from_content(
                    "import { echo } from 'host'; function handler(event) { return echo(event); }",
                ),
            )
            .unwrap();

        let mut loaded = sandbox.get_loaded_sandbox().unwrap();
        assert_eq!(
            loaded.handle_event("handler", event.clone(), None).unwrap(),
            event
        );
    }
}

// ── Binary data (register_js) tests ──────────────────────────────────
//
// These test the binary sidecar round-trip through the hypervisor using
// register_js directly. register_js is #[doc(hidden)] but still pub —
// it's the foundation of the NAPI bridge and needs integration coverage.

/// Binary framing survives transport segmentation, queue reuse, and snapshots.
#[test]
fn register_js_chunked_sidecar_round_trip() {
    let handler = Script::from_content(
        r#"
        import * as host from "host";
        function handler(event) {
            const source = new Uint8Array(event.size + 2);

            for (let i = 0; i < source.length; i++) {
                source[i] = i % 251;
            }

            const result = host.echo(
                { payload: source.subarray(1, event.size + 1), empty: new Uint8Array(0) },
                new Uint8Array([9, 8, 7]),
            );
            const valid = result instanceof Uint8Array
                && result.length === event.size
                && result.every((value, index) => value === (index + 1) % 251);
            return { valid, length: result.length };
        }
        "#,
    );

    let mut host = HostFunctionModule::new("host");
    host.register_js("echo", |args, mut blobs| {
        assert_eq!(
            args,
            serde_json::json!([
                { "payload": { "__bin__": 0 }, "empty": { "__bin__": 1 } },
                { "__bin__": 2 },
            ])
        );
        assert_eq!(blobs.len(), 3);
        assert!(blobs[1].is_empty());
        assert_eq!(blobs[2], [9, 8, 7]);

        for (index, byte) in blobs[0].iter().enumerate() {
            assert_eq!(*byte as usize, (index + 1) % 251);
        }

        Ok(hyperlight_js::FnReturn::Binary(blobs.remove(0)))
    });

    let proto = SandboxBuilder::new()
        .with_input_transport_pool_pages(64)
        .with_output_transport_pool_pages(128)
        .with_host_function_modules([host])
        .build()
        .unwrap();
    let mut sandbox = proto.load_runtime().unwrap();
    sandbox.add_handler("handler", handler).unwrap();
    let mut loaded = sandbox.get_loaded_sandbox().unwrap();
    let snapshot = loaded.snapshot().unwrap();

    for _ in 0..8 {
        for size in [
            0,
            1,
            4095,
            4096,
            4097,
            12 * 1024 + 13,
            16383,
            16384,
            16385,
            128 * 1024 + 13,
        ] {
            let result = loaded
                .handle_event("handler", format!(r#"{{"size":{size}}}"#), None)
                .unwrap();

            assert_eq!(result, format!(r#"{{"valid":true,"length":{size}}}"#));
        }

        loaded.restore(snapshot.clone()).unwrap();
    }
}

#[test]
fn register_js_binary_arg_round_trip() {
    // Guest sends Uint8Array → host receives blobs → returns length as JSON
    let handler = Script::from_content(
        r#"
        import * as host from "host";
        function handler(event) {
            const data = new Uint8Array([72, 101, 108, 108, 111]);
            return { len: host.byte_length(data) };
        }
        "#,
    );

    let event = r#"{}"#;

    let mut host = HostFunctionModule::new("host");
    host.register_js(
        "byte_length",
        |_args: serde_json::Value, blobs: Vec<Vec<u8>>| {
            // The first arg should be a placeholder {"__bin__": 0}
            // and blobs should contain the Uint8Array bytes
            let len = if let Some(blob) = blobs.first() {
                blob.len()
            } else {
                // Fallback: try to read from the JSON args
                0
            };
            let result = serde_json::to_string(&len)
                .map_err(|e| hyperlight_js::HyperlightError::Error(format!("JSON error: {e}")))?;
            Ok(hyperlight_js::FnReturn::Json(result))
        },
    );

    let mut sandbox = SandboxBuilder::new()
        .with_host_function_modules([host])
        .build()
        .unwrap()
        .load_runtime()
        .unwrap();
    sandbox.add_handler("handler", handler).unwrap();
    let mut loaded_sandbox = sandbox.get_loaded_sandbox().unwrap();

    let res = loaded_sandbox
        .handle_event("handler", event.to_string(), None)
        .unwrap();

    assert_eq!(res, r#"{"len":5}"#);
}

#[test]
fn register_js_binary_return() {
    // Host returns FnReturn::Binary → guest sees Uint8Array
    let handler = Script::from_content(
        r#"
        import * as host from "host";
        function handler(event) {
            const data = host.get_bytes();
            return { len: data.length, first: data[0], last: data[4] };
        }
        "#,
    );

    let event = r#"{}"#;

    let mut host = HostFunctionModule::new("host");
    host.register_js(
        "get_bytes",
        |_args: serde_json::Value, _blobs: Vec<Vec<u8>>| {
            Ok(hyperlight_js::FnReturn::Binary(vec![10, 20, 30, 40, 50]))
        },
    );

    let mut sandbox = SandboxBuilder::new()
        .with_host_function_modules([host])
        .build()
        .unwrap()
        .load_runtime()
        .unwrap();
    sandbox.add_handler("handler", handler).unwrap();
    let mut loaded_sandbox = sandbox.get_loaded_sandbox().unwrap();

    let res = loaded_sandbox
        .handle_event("handler", event.to_string(), None)
        .unwrap();

    assert_eq!(res, r#"{"len":5,"first":10,"last":50}"#);
}

#[test]
fn register_js_mixed_args() {
    // Guest sends string + Uint8Array + number → host receives all correctly
    let handler = Script::from_content(
        r#"
        import * as host from "host";
        function handler(event) {
            const data = new Uint8Array([1, 2, 3]);
            return { result: host.describe("pfx", data, 42) };
        }
        "#,
    );

    let event = r#"{}"#;

    let mut host = HostFunctionModule::new("host");
    host.register_js(
        "describe",
        |args: serde_json::Value, blobs: Vec<Vec<u8>>| {
            // args is [{"__bin__": 0}, "pfx", 42] or ["pfx", {"__bin__": 0}, 42]
            // depending on arg order. Extract what we need.
            let arr = args.as_array().unwrap();
            let mut prefix = String::new();
            let mut num = 0i64;
            let blob_len = blobs.first().map(|b| b.len()).unwrap_or(0);

            for val in arr {
                if let Some(s) = val.as_str() {
                    prefix = s.to_string();
                } else if let Some(n) = val.as_i64() {
                    num = n;
                }
            }

            let result = format!("{prefix}-{blob_len}-{num}");
            let json = serde_json::to_string(&result)
                .map_err(|e| hyperlight_js::HyperlightError::Error(format!("JSON error: {e}")))?;
            Ok(hyperlight_js::FnReturn::Json(json))
        },
    );

    let mut sandbox = SandboxBuilder::new()
        .with_host_function_modules([host])
        .build()
        .unwrap()
        .load_runtime()
        .unwrap();
    sandbox.add_handler("handler", handler).unwrap();
    let mut loaded_sandbox = sandbox.get_loaded_sandbox().unwrap();

    let res = loaded_sandbox
        .handle_event("handler", event.to_string(), None)
        .unwrap();

    assert_eq!(res, r#"{"result":"pfx-3-42"}"#);
}

#[test]
fn register_typed_rejects_binary_args_e2e() {
    // Guest sends Uint8Array to a typed register() function — should error
    let handler = Script::from_content(
        r#"
        import * as host from "host";
        function handler(event) {
            Object.freeze(Error.prototype);
            Error.prepareStackTrace = error => {
                const message = error.message;
                Object.freeze(error);
                return message;
            };
            globalThis.Error = null;
            try {
                host.add(new Uint8Array([1, 2]), 3);
                return { error: "should have thrown" };
            } catch (e) {
                return { caught: e.name === "Error" && Object.hasOwn(e, "message") &&
                    e.message.includes("received 1 binary") && e.stack === e.message &&
                    Object.isFrozen(e) };
            }
        }
        "#,
    );

    let event = r#"{}"#;

    let mut host = HostFunctionModule::new("host");
    host.register("add", |a: i32, b: i32| a + b);
    let mut sandbox = SandboxBuilder::new()
        .with_host_function_modules([host])
        .build()
        .unwrap()
        .load_runtime()
        .unwrap();
    sandbox.add_handler("handler", handler).unwrap();
    let mut loaded_sandbox = sandbox.get_loaded_sandbox().unwrap();

    let res = loaded_sandbox
        .handle_event("handler", event.to_string(), None)
        .unwrap();

    // The guest should catch the error from the typed function rejecting binary
    assert_eq!(res, r#"{"caught":true}"#);
}

#[test]
fn register_js_empty_uint8array() {
    // Guest sends empty Uint8Array — should work, blobs[0] is empty vec
    let handler = Script::from_content(
        r#"
        import * as host from "host";
        function handler(event) {
            const data = new Uint8Array(0);
            return { len: host.byte_length(data) };
        }
        "#,
    );

    let event = r#"{}"#;

    let mut host = HostFunctionModule::new("host");
    host.register_js(
        "byte_length",
        |_args: serde_json::Value, blobs: Vec<Vec<u8>>| {
            let len = blobs.first().map(|b| b.len()).unwrap_or(0);
            let result = serde_json::to_string(&len)
                .map_err(|e| hyperlight_js::HyperlightError::Error(format!("{e}")))?;
            Ok(hyperlight_js::FnReturn::Json(result))
        },
    );

    let mut sandbox = SandboxBuilder::new()
        .with_host_function_modules([host])
        .build()
        .unwrap()
        .load_runtime()
        .unwrap();
    sandbox.add_handler("handler", handler).unwrap();
    let mut loaded_sandbox = sandbox.get_loaded_sandbox().unwrap();

    let res = loaded_sandbox
        .handle_event("handler", event.to_string(), None)
        .unwrap();

    assert_eq!(res, r#"{"len":0}"#);
}

#[test]
fn register_js_multiple_binary_args() {
    // Guest sends two separate Uint8Arrays as args
    let handler = Script::from_content(
        r#"
        import * as host from "host";
        function handler(event) {
            const a = new Uint8Array([1, 2, 3]);
            const b = new Uint8Array([4, 5]);
            return { total: host.total_length(a, b) };
        }
        "#,
    );

    let event = r#"{}"#;

    let mut host = HostFunctionModule::new("host");
    host.register_js(
        "total_length",
        |_args: serde_json::Value, blobs: Vec<Vec<u8>>| {
            let total: usize = blobs.iter().map(|b| b.len()).sum();
            let result = serde_json::to_string(&total)
                .map_err(|e| hyperlight_js::HyperlightError::Error(format!("{e}")))?;
            Ok(hyperlight_js::FnReturn::Json(result))
        },
    );

    let mut sandbox = SandboxBuilder::new()
        .with_host_function_modules([host])
        .build()
        .unwrap()
        .load_runtime()
        .unwrap();
    sandbox.add_handler("handler", handler).unwrap();
    let mut loaded_sandbox = sandbox.get_loaded_sandbox().unwrap();

    let res = loaded_sandbox
        .handle_event("handler", event.to_string(), None)
        .unwrap();

    assert_eq!(res, r#"{"total":5}"#);
}

#[test]
fn register_js_binary_in_nested_object() {
    // Guest sends an object containing a Uint8Array as a property
    let handler = Script::from_content(
        r#"
        import * as host from "host";
        function handler(event) {
            const payload = {
                name: "test",
                data: new Uint8Array([10, 20, 30]),
                count: 3,
            };
            return { result: host.process(payload) };
        }
        "#,
    );

    let event = r#"{}"#;

    let mut host = HostFunctionModule::new("host");
    host.register_js("process", |args: serde_json::Value, blobs: Vec<Vec<u8>>| {
        // The object should have {"name": "test", "data": {"__bin__": 0}, "count": 3}
        // with blobs containing [10, 20, 30]
        let arr = args.as_array().unwrap();
        let obj = arr[0].as_object().unwrap();
        let name = obj.get("name").unwrap().as_str().unwrap();
        let blob_len = blobs.first().map(|b| b.len()).unwrap_or(0);
        let result = format!("{name}-{blob_len}");
        let json = serde_json::to_string(&result)
            .map_err(|e| hyperlight_js::HyperlightError::Error(format!("{e}")))?;
        Ok(hyperlight_js::FnReturn::Json(json))
    });

    let mut sandbox = SandboxBuilder::new()
        .with_host_function_modules([host])
        .build()
        .unwrap()
        .load_runtime()
        .unwrap();
    sandbox.add_handler("handler", handler).unwrap();
    let mut loaded_sandbox = sandbox.get_loaded_sandbox().unwrap();

    let res = loaded_sandbox
        .handle_event("handler", event.to_string(), None)
        .unwrap();

    assert_eq!(res, r#"{"result":"test-3"}"#);
}

// ── Numeric type tests ───────────────────────────────────────────────
// QuickJS stores JSON-parsed numbers as doubles internally. The binary
// host function path (extract_binaries → value_to_json_with_binaries)
// must serialize whole-number floats as integers to preserve serde
// deserialization on the host side.

#[test]
fn host_fn_with_i32_arg_from_event_data() {
    // event.x is parsed from JSON → stored as f64 in QuickJS → must
    // arrive at the host as an integer, not 42.0
    let handler = Script::from_content(
        r#"
        import * as math from "math";
        function handler(event) {
            return { result: math.double(event.x) };
        }
        "#,
    );

    let mut math = HostFunctionModule::new("math");
    math.register("double", |x: i32| x * 2);
    let mut sandbox = SandboxBuilder::new()
        .with_host_function_modules([math])
        .build()
        .unwrap()
        .load_runtime()
        .unwrap();
    sandbox.add_handler("handler", handler).unwrap();
    let mut loaded = sandbox.get_loaded_sandbox().unwrap();

    let res = loaded
        .handle_event("handler", r#"{"x": 42}"#.to_string(), None)
        .unwrap();
    assert_eq!(res, r#"{"result":84}"#);
}

#[test]
fn host_fn_with_i64_arg_from_event_data() {
    let handler = Script::from_content(
        r#"
        import * as math from "math";
        function handler(event) {
            return { result: math.negate(event.x) };
        }
        "#,
    );

    let mut math = HostFunctionModule::new("math");
    math.register("negate", |x: i64| -x);
    let mut sandbox = SandboxBuilder::new()
        .with_host_function_modules([math])
        .build()
        .unwrap()
        .load_runtime()
        .unwrap();
    sandbox.add_handler("handler", handler).unwrap();
    let mut loaded = sandbox.get_loaded_sandbox().unwrap();

    let res = loaded
        .handle_event("handler", r#"{"x": 100}"#.to_string(), None)
        .unwrap();
    assert_eq!(res, r#"{"result":-100}"#);
}

#[test]
fn host_fn_with_f64_arg_preserves_fractional() {
    // Actual floats (3.14) must remain as floats, not be truncated
    let handler = Script::from_content(
        r#"
        import * as math from "math";
        function handler(event) {
            return { result: math.half(event.x) };
        }
        "#,
    );

    let mut math = HostFunctionModule::new("math");
    math.register("half", |x: f64| x / 2.0);
    let mut sandbox = SandboxBuilder::new()
        .with_host_function_modules([math])
        .build()
        .unwrap()
        .load_runtime()
        .unwrap();
    sandbox.add_handler("handler", handler).unwrap();
    let mut loaded = sandbox.get_loaded_sandbox().unwrap();

    let res = loaded
        .handle_event("handler", r#"{"x": 3.14}"#.to_string(), None)
        .unwrap();

    let json: serde_json::Value = serde_json::from_str(&res).unwrap();
    let result = json["result"].as_f64().unwrap();
    assert!(
        (result - 1.57).abs() < 0.001,
        "Expected ~1.57, got {result}"
    );
}

#[test]
fn host_fn_with_bool_arg() {
    let handler = Script::from_content(
        r#"
        import * as logic from "logic";
        function handler(event) {
            return { result: logic.flip(event.flag) };
        }
        "#,
    );

    let mut logic = HostFunctionModule::new("logic");
    logic.register("flip", |flag: bool| !flag);
    let mut sandbox = SandboxBuilder::new()
        .with_host_function_modules([logic])
        .build()
        .unwrap()
        .load_runtime()
        .unwrap();
    sandbox.add_handler("handler", handler).unwrap();
    let mut loaded = sandbox.get_loaded_sandbox().unwrap();

    let res = loaded
        .handle_event("handler", r#"{"flag": true}"#.to_string(), None)
        .unwrap();
    assert_eq!(res, r#"{"result":false}"#);
}

#[test]
fn host_fn_with_mixed_numeric_types() {
    // i32 + f64 mix in the same call
    let handler = Script::from_content(
        r#"
        import * as math from "math";
        function handler(event) {
            return { result: math.weighted_add(event.a, event.b, event.weight) };
        }
        "#,
    );

    let mut math = HostFunctionModule::new("math");
    math.register("weighted_add", |a: i32, b: i32, w: f64| {
        (a as f64 * w + b as f64 * (1.0 - w)) as i32
    });
    let mut sandbox = SandboxBuilder::new()
        .with_host_function_modules([math])
        .build()
        .unwrap()
        .load_runtime()
        .unwrap();
    sandbox.add_handler("handler", handler).unwrap();
    let mut loaded = sandbox.get_loaded_sandbox().unwrap();

    let res = loaded
        .handle_event(
            "handler",
            r#"{"a": 100, "b": 200, "weight": 0.75}"#.to_string(),
            None,
        )
        .unwrap();
    assert_eq!(res, r#"{"result":125}"#);
}

#[test]
fn host_fn_with_negative_integer() {
    let handler = Script::from_content(
        r#"
        import * as math from "math";
        function handler(event) {
            return { result: math.abs(event.x) };
        }
        "#,
    );

    let mut math = HostFunctionModule::new("math");
    math.register("abs", |x: i32| x.abs());
    let mut sandbox = SandboxBuilder::new()
        .with_host_function_modules([math])
        .build()
        .unwrap()
        .load_runtime()
        .unwrap();
    sandbox.add_handler("handler", handler).unwrap();
    let mut loaded = sandbox.get_loaded_sandbox().unwrap();

    let res = loaded
        .handle_event("handler", r#"{"x": -42}"#.to_string(), None)
        .unwrap();
    assert_eq!(res, r#"{"result":42}"#);
}

#[test]
fn host_fn_with_zero() {
    let handler = Script::from_content(
        r#"
        import * as math from "math";
        function handler(event) {
            return { result: math.inc(event.x) };
        }
        "#,
    );

    let mut math = HostFunctionModule::new("math");
    math.register("inc", |x: i32| x + 1);
    let mut sandbox = SandboxBuilder::new()
        .with_host_function_modules([math])
        .build()
        .unwrap()
        .load_runtime()
        .unwrap();
    sandbox.add_handler("handler", handler).unwrap();
    let mut loaded = sandbox.get_loaded_sandbox().unwrap();

    let res = loaded
        .handle_event("handler", r#"{"x": 0}"#.to_string(), None)
        .unwrap();
    assert_eq!(res, r#"{"result":1}"#);
}

// ── Nested binary return tests (JsonWithBinaries) ────────────────────
// These test the sidecar path for host functions that return objects or
// arrays containing binary data alongside JSON fields.

/// Borrowed return decoding still produces independently owned, mutable arrays.
#[test]
fn register_js_repeated_binary_returns_are_independent() {
    let mut host = HostFunctionModule::new("host");
    host.register_js("get_payload", |_, _| {
        let sidecar = hyperlight_js_common::encode_binaries(&[b"ABC".as_slice(), b""])
            .map_err(|error| hyperlight_js::HyperlightError::Error(error.to_string()))?;

        Ok(hyperlight_js::FnReturn::JsonWithBinaries(
            r#"{"first":{"__bin__":0},"again":{"__bin__":0},"empty":{"__bin__":1}}"#.into(),
            sidecar,
        ))
    });

    let mut sandbox = SandboxBuilder::new()
        .with_host_function_modules([host])
        .build()
        .unwrap()
        .load_runtime()
        .unwrap();
    sandbox
        .add_handler(
            "handler",
            Script::from_content(
                r#"
                import * as host from "host";
                let retained;
                function handler() {
                    const result = host.get_payload();
                    result.first[0] = 99;
                    result.again[0] = 77;
                    host.get_payload();
                    const previousValid = !retained || retained[0] === 77;
                    retained = result.again;
                    return {
                        independent: result.first[0] === 99 && result.again[0] === 77,
                        previousValid,
                        length: result.again.length,
                        empty: result.empty.length,
                    };
                }
                "#,
            ),
        )
        .unwrap();
    let mut loaded = sandbox.get_loaded_sandbox().unwrap();

    for _ in 0..3 {
        let result = loaded.handle_event("handler", "{}".into(), None).unwrap();

        assert_eq!(
            result,
            r#"{"independent":true,"previousValid":true,"length":3,"empty":0}"#
        );
    }
}

#[test]
fn register_js_nested_binary_return_in_object() {
    // Host returns an object with a nested buffer → guest sees Uint8Array
    let handler = Script::from_content(
        r#"
        import * as host from "host";
        function handler(event) {
            const result = host.get_payload();
            return {
                name: result.name,
                data_len: result.data.length,
                first: result.data[0],
                last: result.data[2],
            };
        }
        "#,
    );

    let event = r#"{}"#;

    let mut host = HostFunctionModule::new("host");
    host.register_js(
        "get_payload",
        |_args: serde_json::Value, _blobs: Vec<Vec<u8>>| {
            // Return JSON + sidecar: {"name": "test", "data": {"__bin__": 0}}
            let sidecar = hyperlight_js_common::encode_binaries(&[&[10u8, 20, 30][..]])
                .map_err(|e| hyperlight_js::HyperlightError::Error(format!("{e}")))?;
            let json = serde_json::json!({
                "name": "test",
                "data": { "__bin__": 0 },
            });
            let json_str = serde_json::to_string(&json)
                .map_err(|e| hyperlight_js::HyperlightError::Error(format!("{e}")))?;
            Ok(hyperlight_js::FnReturn::JsonWithBinaries(json_str, sidecar))
        },
    );

    let mut sandbox = SandboxBuilder::new()
        .with_host_function_modules([host])
        .build()
        .unwrap()
        .load_runtime()
        .unwrap();
    sandbox.add_handler("handler", handler).unwrap();
    let mut loaded = sandbox.get_loaded_sandbox().unwrap();

    let res = loaded
        .handle_event("handler", event.to_string(), None)
        .unwrap();

    assert_eq!(res, r#"{"name":"test","data_len":3,"first":10,"last":30}"#);
}

#[test]
fn register_js_nested_binary_return_in_array() {
    // Host returns an array containing buffers → guest sees Uint8Arrays
    let handler = Script::from_content(
        r#"
        import * as host from "host";
        function handler(event) {
            const items = host.get_items();
            return {
                count: items.length,
                first_len: items[0].length,
                second_len: items[1].length,
                first_byte: items[0][0],
            };
        }
        "#,
    );

    let event = r#"{}"#;

    let mut host = HostFunctionModule::new("host");
    host.register_js(
        "get_items",
        |_args: serde_json::Value, _blobs: Vec<Vec<u8>>| {
            // Return an array of two binary blobs
            let sidecar = hyperlight_js_common::encode_binaries(&[&[1u8, 2, 3][..], &[4u8, 5][..]])
                .map_err(|e| hyperlight_js::HyperlightError::Error(format!("{e}")))?;
            let json = serde_json::json!([{"__bin__": 0}, {"__bin__": 1}]);
            let json_str = serde_json::to_string(&json)
                .map_err(|e| hyperlight_js::HyperlightError::Error(format!("{e}")))?;
            Ok(hyperlight_js::FnReturn::JsonWithBinaries(json_str, sidecar))
        },
    );

    let mut sandbox = SandboxBuilder::new()
        .with_host_function_modules([host])
        .build()
        .unwrap()
        .load_runtime()
        .unwrap();
    sandbox.add_handler("handler", handler).unwrap();
    let mut loaded = sandbox.get_loaded_sandbox().unwrap();

    let res = loaded
        .handle_event("handler", event.to_string(), None)
        .unwrap();

    assert_eq!(
        res,
        r#"{"count":2,"first_len":3,"second_len":2,"first_byte":1}"#
    );
}

#[test]
fn register_js_deeply_nested_binary_return() {
    // Host returns a deeply nested structure with binary data
    let handler = Script::from_content(
        r#"
        import * as host from "host";
        function handler(event) {
            const result = host.get_nested();
            return {
                inner_len: result.outer.inner.data.length,
                first_byte: result.outer.inner.data[0],
                label: result.outer.inner.label,
            };
        }
        "#,
    );

    let event = r#"{}"#;

    let mut host = HostFunctionModule::new("host");
    host.register_js(
        "get_nested",
        |_args: serde_json::Value, _blobs: Vec<Vec<u8>>| {
            let sidecar = hyperlight_js_common::encode_binaries(&[&[0xABu8, 0xCD][..]])
                .map_err(|e| hyperlight_js::HyperlightError::Error(format!("{e}")))?;
            let json = serde_json::json!({
                "outer": {
                    "inner": {
                        "label": "deep",
                        "data": { "__bin__": 0 },
                    }
                }
            });
            let json_str = serde_json::to_string(&json)
                .map_err(|e| hyperlight_js::HyperlightError::Error(format!("{e}")))?;
            Ok(hyperlight_js::FnReturn::JsonWithBinaries(json_str, sidecar))
        },
    );

    let mut sandbox = SandboxBuilder::new()
        .with_host_function_modules([host])
        .build()
        .unwrap()
        .load_runtime()
        .unwrap();
    sandbox.add_handler("handler", handler).unwrap();
    let mut loaded = sandbox.get_loaded_sandbox().unwrap();

    let res = loaded
        .handle_event("handler", event.to_string(), None)
        .unwrap();

    assert_eq!(res, r#"{"inner_len":2,"first_byte":171,"label":"deep"}"#);
}

#[test]
fn js_restore_rejects_missing_host_function_before_mutation() {
    let source_proto = SandboxBuilder::new()
        .with_host_function_modules([required_host_function_module()])
        .build()
        .unwrap();
    let mut source = source_proto.load_runtime().unwrap();
    source
        .add_handler(
            "source",
            Script::from_content(
                r#"
                import * as required from "required";
                function handler(event) { return { value: required.value(0) }; }
                "#,
            ),
        )
        .unwrap();
    let snapshot = source.snapshot().unwrap();

    let mut destination = SandboxBuilder::new()
        .build()
        .unwrap()
        .load_runtime()
        .unwrap();
    destination
        .add_handler(
            "destination",
            Script::from_content("function handler(event) { return { intact: true }; }"),
        )
        .unwrap();

    let error = destination.restore(snapshot).unwrap_err();
    assert!(error.to_string().contains("required"));

    let mut loaded = destination.get_loaded_sandbox().unwrap();
    let result = loaded
        .handle_event("destination", "{}".to_owned(), None)
        .unwrap();
    assert_eq!(result, r#"{"intact":true}"#);
}

#[test]
fn loaded_restore_rejects_missing_host_function_before_mutation() {
    let source_proto = SandboxBuilder::new()
        .with_host_function_modules([required_host_function_module()])
        .build()
        .unwrap();
    let mut source = source_proto.load_runtime().unwrap();
    source
        .add_handler(
            "source",
            Script::from_content(
                r#"
                import * as required from "required";
                function handler(event) { return { value: required.value(0) }; }
                "#,
            ),
        )
        .unwrap();
    let snapshot = source.get_loaded_sandbox().unwrap().snapshot().unwrap();

    let mut destination = SandboxBuilder::new()
        .build()
        .unwrap()
        .load_runtime()
        .unwrap();
    destination
        .add_handler(
            "destination",
            Script::from_content("function handler(event) { return { intact: true }; }"),
        )
        .unwrap();
    let mut destination = destination.get_loaded_sandbox().unwrap();

    let error = destination.restore(snapshot).unwrap_err();
    assert!(error.to_string().contains("required"));

    let result = destination
        .handle_event("destination", "{}".to_owned(), None)
        .unwrap();
    assert_eq!(result, r#"{"intact":true}"#);
}

fn required_host_function_module() -> HostFunctionModule {
    let mut required = HostFunctionModule::new("required");
    required.register("value", |_: i32| 1);
    required
}

fn extra_host_function_module() -> HostFunctionModule {
    let mut extra = HostFunctionModule::new("extra");
    extra.register("value", |_: i32| 2);
    extra
}

fn loaded_snapshot_requiring_host_function() -> Snapshot<LoadedJSSandbox> {
    let mut source = SandboxBuilder::new()
        .with_host_function_modules([required_host_function_module()])
        .build()
        .unwrap()
        .load_runtime()
        .unwrap();
    source
        .add_handler(
            "source",
            Script::from_content(
                r#"
                import * as required from "required";
                function handler(event) { return { value: required.value(0) }; }
                "#,
            ),
        )
        .unwrap();
    source.get_loaded_sandbox().unwrap().snapshot().unwrap()
}

#[test]
fn loaded_restore_keeps_captured_requirements_until_unload() {
    let snapshot = loaded_snapshot_requiring_host_function();
    let mut restored = SandboxBuilder::from_snapshot(snapshot)
        .with_host_function_modules([
            required_host_function_module(),
            extra_host_function_module(),
        ])
        .build()
        .unwrap();

    let loaded_snapshot = restored.snapshot().unwrap();
    SandboxBuilder::from_snapshot(loaded_snapshot)
        .with_host_function_modules([required_host_function_module()])
        .build()
        .unwrap();

    let mut unloaded = restored.unload().unwrap();
    let unloaded_snapshot = unloaded.snapshot().unwrap();
    let error = match SandboxBuilder::from_snapshot(unloaded_snapshot)
        .with_host_function_modules([required_host_function_module()])
        .build()
    {
        Ok(_) => panic!("restore without the extra module unexpectedly succeeded"),
        Err(error) => error,
    };
    assert!(error.to_string().contains("extra"));

    unloaded
        .add_handler(
            "extra",
            Script::from_content(
                r#"
                import * as extra from "extra";
                function handler(event) { return { value: extra.value(0) }; }
                "#,
            ),
        )
        .unwrap();
    let mut reloaded = unloaded.get_loaded_sandbox().unwrap();
    let result = reloaded
        .handle_event("extra", "{}".to_owned(), None)
        .unwrap();
    assert_eq!(result, r#"{"value":2}"#);
}

#[test]
fn restored_js_sandbox_records_supplied_host_functions() {
    let source_proto = SandboxBuilder::new()
        .with_host_function_modules([required_host_function_module()])
        .build()
        .unwrap();
    let mut source = source_proto.load_runtime().unwrap();
    source
        .add_handler(
            "source",
            Script::from_content(
                r#"
                import * as required from "required";
                function handler(event) { return { value: required.value(0) }; }
                "#,
            ),
        )
        .unwrap();
    let snapshot = source.snapshot().unwrap();

    let mut restored = SandboxBuilder::from_snapshot(snapshot)
        .with_host_function_modules([
            required_host_function_module(),
            extra_host_function_module(),
        ])
        .build()
        .unwrap();
    let complete_snapshot = restored.snapshot().unwrap();

    let mut insufficient = SandboxBuilder::new()
        .with_host_function_modules([required_host_function_module()])
        .build()
        .unwrap()
        .load_runtime()
        .unwrap();
    let error = insufficient.restore(complete_snapshot).unwrap_err();
    assert!(error.to_string().contains("extra"));
}

fn extra_handler() -> Script {
    Script::from_content(
        r#"
        import * as extra from "extra";
        function handler(event) { return { value: extra.value(0) }; }
        "#,
    )
}

fn assert_extra_handler_runs(mut sandbox: JSSandbox) -> JSSandbox {
    sandbox.add_handler("extra", extra_handler()).unwrap();
    let mut loaded = sandbox.get_loaded_sandbox().unwrap();
    let result = loaded.handle_event("extra", "{}".to_owned(), None).unwrap();
    assert_eq!(result, r#"{"value":2}"#);
    loaded.unload().unwrap()
}

fn both_host_function_modules() -> [HostFunctionModule; 2] {
    [
        required_host_function_module(),
        extra_host_function_module(),
    ]
}

#[test]
fn handlers_call_host_functions_across_reload_cycles() {
    let mut sandbox = SandboxBuilder::new()
        .with_host_function_modules(both_host_function_modules())
        .build()
        .unwrap()
        .load_runtime()
        .unwrap();
    for _ in 0..5 {
        sandbox = assert_extra_handler_runs(sandbox);
    }
}

#[test]
fn restored_js_sandbox_can_call_supplied_host_functions() {
    let mut source = SandboxBuilder::new()
        .with_host_function_modules([required_host_function_module()])
        .build()
        .unwrap()
        .load_runtime()
        .unwrap();
    let snapshot = source.snapshot().unwrap();

    let mut restored = SandboxBuilder::from_snapshot(snapshot)
        .with_host_function_modules(both_host_function_modules())
        .build()
        .unwrap();
    for _ in 0..3 {
        restored = assert_extra_handler_runs(restored);
    }

    let snapshot = restored.snapshot().unwrap();
    let restored = SandboxBuilder::from_snapshot(snapshot)
        .with_host_function_modules(both_host_function_modules())
        .build()
        .unwrap();
    assert_extra_handler_runs(restored);
}

#[test]
fn restore_into_sandbox_with_more_host_functions_can_call_them() {
    let snapshot = SandboxBuilder::new()
        .with_host_function_modules([required_host_function_module()])
        .build()
        .unwrap()
        .load_runtime()
        .unwrap()
        .snapshot()
        .unwrap();

    let mut destination = SandboxBuilder::new()
        .with_host_function_modules(both_host_function_modules())
        .build()
        .unwrap()
        .load_runtime()
        .unwrap();
    destination.restore(snapshot).unwrap();
    for _ in 0..3 {
        destination = assert_extra_handler_runs(destination);
    }
}

#[test]
fn loaded_restore_into_sandbox_with_more_host_functions_can_call_them_after_unload() {
    let mut destination = SandboxBuilder::new()
        .with_host_function_modules(both_host_function_modules())
        .build()
        .unwrap()
        .load_runtime()
        .unwrap();
    destination
        .add_handler(
            "destination",
            Script::from_content("function handler(event) { return event; }"),
        )
        .unwrap();
    let mut loaded = destination.get_loaded_sandbox().unwrap();
    loaded
        .restore(loaded_snapshot_requiring_host_function())
        .unwrap();
    let result = loaded
        .handle_event("source", "{}".to_owned(), None)
        .unwrap();
    assert_eq!(result, r#"{"value":1}"#);

    let mut unloaded = loaded.unload().unwrap();
    for _ in 0..2 {
        unloaded = assert_extra_handler_runs(unloaded);
    }
}

#[test]
fn restored_loaded_sandbox_snapshot_after_unload_can_call_supplied_host_functions() {
    let snapshot = loaded_snapshot_requiring_host_function();
    let restored = SandboxBuilder::from_snapshot(snapshot)
        .with_host_function_modules(both_host_function_modules())
        .build()
        .unwrap();
    let mut unloaded = assert_extra_handler_runs(restored.unload().unwrap());

    let snapshot = unloaded.snapshot().unwrap();
    let restored = SandboxBuilder::from_snapshot(snapshot)
        .with_host_function_modules(both_host_function_modules())
        .build()
        .unwrap();
    assert_extra_handler_runs(restored);
}

thread_local! {
    static GUEST_CALLS: RefCell<Option<Vec<String>>> = const { RefCell::new(None) };
}

// Records the `func_name` of hyperlight-host's instrumented `Sandbox::call` spans
// on threads inside `guest_calls`. It is a global subscriber because tracing caches
// callsite interest per process, so thread-scoped subscribers can miss spans.
struct GuestCalls;

impl<S: Subscriber> Layer<S> for GuestCalls {
    fn enabled(&self, metadata: &Metadata<'_>, _: Context<'_, S>) -> bool {
        metadata.name() == "call" && metadata.target().starts_with("hyperlight_host")
    }

    fn on_new_span(&self, attrs: &Attributes<'_>, _: &Id, _: Context<'_, S>) {
        struct FuncName(Option<String>);
        impl Visit for FuncName {
            fn record_str(&mut self, field: &Field, value: &str) {
                if field.name() == "func_name" {
                    self.0 = Some(value.to_owned());
                }
            }
            fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
                if field.name() == "func_name" {
                    self.0 = Some(format!("{value:?}").trim_matches('"').to_owned());
                }
            }
        }
        let mut name = FuncName(None);
        attrs.record(&mut name);
        GUEST_CALLS.with_borrow_mut(|calls| {
            if let Some(calls) = calls {
                calls.extend(name.0);
            }
        });
    }
}

fn guest_calls<R>(f: impl FnOnce() -> R) -> (R, Vec<String>) {
    static INIT: Once = Once::new();
    INIT.call_once(|| {
        tracing::subscriber::set_global_default(tracing_subscriber::registry().with(GuestCalls))
            .unwrap();
    });
    // Replace interest a callsite may have cached before the subscriber was installed.
    tracing::callsite::rebuild_interest_cache();
    GUEST_CALLS.set(Some(Vec::new()));
    let result = f();
    (result, GUEST_CALLS.take().unwrap())
}

#[test]
fn reload_cycle_makes_two_guest_calls() {
    let mut sandbox = SandboxBuilder::new()
        .with_host_function_modules(both_host_function_modules())
        .build()
        .unwrap()
        .load_runtime()
        .unwrap();

    let (_, calls) = guest_calls(|| {
        for _ in 0..3 {
            sandbox = assert_extra_handler_runs(sandbox);
        }
    });

    assert_eq!(calls.len(), 6, "guest calls: {calls:?}");
    assert!(calls
        .chunks(2)
        .all(|cycle| cycle == ["register_handler", "RunHandler"]));
}

#[test]
fn restore_registers_host_functions_only_when_they_differ() {
    let snapshot = SandboxBuilder::new()
        .with_host_function_modules([required_host_function_module()])
        .build()
        .unwrap()
        .load_runtime()
        .unwrap()
        .snapshot()
        .unwrap();
    let restore = |modules: Vec<HostFunctionModule>| {
        guest_calls(|| {
            SandboxBuilder::from_snapshot(snapshot.clone())
                .with_host_function_modules(modules)
                .build()
                .unwrap()
        })
    };

    let (_, calls) = restore(vec![
        required_host_function_module(),
        HostFunctionModule::new("empty"),
    ]);
    assert!(calls.is_empty(), "guest calls: {calls:?}");

    let (mut sandbox, calls) = restore(both_host_function_modules().into());
    assert_eq!(calls, ["RegisterHostModules"]);

    let (_, calls) = guest_calls(|| {
        for _ in 0..2 {
            sandbox = assert_extra_handler_runs(sandbox);
        }
    });
    assert_eq!(calls.len(), 4, "guest calls: {calls:?}");
}
