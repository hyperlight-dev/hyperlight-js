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
//! Test manual termination of the sandbox (i.e., without using a monitor)

use std::sync::{Arc, Barrier};
use std::thread;
use std::time::{Duration, Instant};

use hyperlight_js::{HyperlightError, Result, SandboxBuilder, Script};

#[ignore]
#[test]
fn handle_termination() -> Result<()> {
    let handler = Script::from_content(
        r#"
    function handler(event) {
        const start = Date.now();
        let now = start;
        while (now - start < 4000) {
            now = Date.now();
        }
        return event
    }
    "#,
    );

    let empty_event = "{}";

    let proto_js_sandbox = SandboxBuilder::new().build()?;

    let mut sandbox = proto_js_sandbox.load_runtime()?;

    sandbox.add_handler("handler", handler)?;

    let mut loaded_sandbox = sandbox.get_loaded_sandbox()?;

    // Verify sandbox is not poisoned before we start
    assert!(
        !loaded_sandbox.status().is_poisoned(),
        "Sandbox should not be poisoned initially"
    );

    // Take a snapshot
    let snapshot = loaded_sandbox.snapshot()?;

    let interrupt_handle = loaded_sandbox.interrupt_handle();
    let barrier1 = Arc::new(Barrier::new(2));
    let barrier2 = barrier1.clone();
    let start = Instant::now();

    let thread = std::thread::spawn(move || {
        barrier1.wait();
        println!(
            "{:.6?} - Waiting for 1 sec before sending interrupts...",
            start.elapsed()
        );
        thread::sleep(Duration::from_secs(1));
        println!("{:.6?} - Sending interrupts...", start.elapsed());
        interrupt_handle.kill();
        println!("{:.6?} - Interrupts sent", start.elapsed());
    });

    let res = {
        barrier2.wait();
        println!("{:.6?} - Starting to handle event", start.elapsed());
        let res = loaded_sandbox
            .handle_event("handler", empty_event.to_string(), None)
            .unwrap_err();
        println!("{:.6?} - Finished handling event", start.elapsed());
        res
    };

    thread.join().expect("kill thread panicked");

    assert!(matches!(res, HyperlightError::ExecutionCanceledByHost()));

    // Verify sandbox is poisoned after interruption
    assert!(
        loaded_sandbox.status().is_poisoned(),
        "Sandbox should be poisoned after interruption"
    );

    // Restore the sandbox from snapshot
    loaded_sandbox.restore(snapshot)?;

    // Verify sandbox is no longer poisoned after restore
    assert!(
        !loaded_sandbox.status().is_poisoned(),
        "Sandbox should not be poisoned after restore"
    );

    Ok(())
}
