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
//! Test the built-in crypto module

use hyperlight_js::{SandboxBuilder, Script};

#[test]
fn invalid_base64_error_is_catchable() {
    let handler = Script::from_content(
        r#"
        function handler() {
            Object.freeze(Error.prototype);
            Error.prepareStackTrace = error => {
                const message = error.message;
                Object.freeze(error);
                return message;
            };
            globalThis.Error = null;
            try {
                String.bytesFrom("!", "base64url");
            } catch (error) {
                return error.name === "Error" &&
                    Object.hasOwn(error, "message") &&
                    error.message.includes("Invalid") &&
                    error.stack === error.message && Object.isFrozen(error);
            }
            return false;
        }
        "#,
    );
    let mut sandbox = SandboxBuilder::new()
        .build()
        .unwrap()
        .load_runtime()
        .unwrap();
    sandbox.add_handler("handler", handler).unwrap();
    let mut loaded = sandbox.get_loaded_sandbox().unwrap();
    let snapshot = loaded.snapshot().unwrap();
    assert_eq!(
        loaded.handle_event("handler", "{}".into(), None).unwrap(),
        "true"
    );
    loaded.restore(snapshot.clone()).unwrap();
    assert_eq!(
        loaded.handle_event("handler", "{}".into(), None).unwrap(),
        "true"
    );
    let mut restored = SandboxBuilder::from_snapshot(snapshot).build().unwrap();
    assert_eq!(
        restored.handle_event("handler", "{}".into(), None).unwrap(),
        "true"
    );
}

#[test]
fn crypto_create_hmac() {
    let handler = Script::from_content(
        r#"
        function handler(event) {
            var crypto = require('crypto');
            var key = "TULWi2fOzLr9GcJeArpS4o135bEGmFhdUjpBSxUeJxXtIlx6qh";
            var data = "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJzdWIiOiJUZXN0U3ViamVjdCIsIm5hbWUiOiJUZXN0IFVzZXIiLCJpYXQiOjE3MTg4OTE5MTksIm5iZiI6MTcxODg5MTkxOSwiZXhwIjoxODc2NjU4MzQ2fQ";
            var hmac = crypto.createHmac('sha256', key).update(data);
            event.signature_b64_url = hmac.digest('base64url');
            event.signature_b64 = hmac.digest('base64');
            event.signature_hex = hmac.digest('hex');
            String.bytesFrom("SGVsbG8gV29ybGQhIQo=", "base64url");
            String.bytesFrom("eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9", "base64url");
            String.bytesFrom("eyJzdWIiOiIxMjM0NTY3ODkwIiwibmFtZSI6IkpvaG4gRG9lIiwiaWF0IjoxNTE2MjM5MDIyLCJuYmYiOjE1MTYyMzkwMjIsImV4cCI6MTcxNjIzOTAyMn0=","base64url");
            String.bytesFrom("eyJzdWIiOiIxMjM0NTY3ODkwIiwibmFtZSI6IkpvaG4gRG9lIiwiaWF0IjoxNTE2MjM5MDIyLCJuYmYiOjE1MTYyMzkwMjIsImV4cCI6MTcxNjIzOTAyMn0","base64url");
            return event;
        }
        "#,
    );

    let event = r#"
    {
        "signature_b64_url": "",
        "signature_b64": "",
        "signature_hex": ""
    }
    "#;

    let proto_js_sandbox = SandboxBuilder::new().build().unwrap();
    let mut sandbox = proto_js_sandbox.load_runtime().unwrap();

    sandbox.add_handler("handler", handler).unwrap();

    let mut loaded_sandbox = sandbox.get_loaded_sandbox().unwrap();

    let res = loaded_sandbox.handle_event("handler", event.to_string(), None);
    assert!(res.is_ok());

    let res = res.unwrap();

    assert_eq!(
        res,
        r#"{"signature_b64_url":"uRMcKIrmGTb0LDN0IxDF0kyS8zy2E5RZwV_L66XGHg8","signature_b64":"uRMcKIrmGTb0LDN0IxDF0kyS8zy2E5RZwV/L66XGHg8=","signature_hex":"b9131c288ae61936f42c33742310c5d24c92f33cb6139459c15fcbeba5c61e0f"}"#
    );
}
