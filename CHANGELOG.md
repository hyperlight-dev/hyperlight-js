# Changelog

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/).
This file records significant changes since [v0.5.0](https://github.com/hyperlight-dev/hyperlight-js/releases/tag/v0.5.0).
Release notes also include GitHub's automatically generated list of merged pull requests.

## [Prerelease] - Unreleased

### Changed

- **Breaking:** Rust Hyperlight parameter and return value types are now
  unified: `ParameterValue` and `ReturnValue` both alias `Value`, and
  `ReturnType` aliases `ValueType`. The `Void` variants no longer exist; use
  `()` for calls with no return values. Update code that distinguishes the old
  enum types. The Node.js API is unchanged.
  ([#521](https://github.com/hyperlight-dev/hyperlight-js/pull/521))
- **Breaking:** Custom native runtimes use `rquickjs` 0.15. Update
  custom runtime dependencies to `rquickjs = "0.15"` and rebuild custom guests.
  Recreate persisted snapshots to use the upgraded guest runtime.
  ([#521](https://github.com/hyperlight-dev/hyperlight-js/pull/521))
- Guest `getentropy` uses hardware entropy when available and otherwise calls
  a host OS entropy fallback.
  ([#521](https://github.com/hyperlight-dev/hyperlight-js/pull/521))
- **Breaking:** Host callback failures and invalid base64 input now throw
  `Error` instead of `InternalError`. Update handlers that match the old
  error name or constructor. These errors are catchable even when
  `Error.prototype` is frozen.
  ([#521](https://github.com/hyperlight-dev/hyperlight-js/pull/521))

### Fixed

- Preserve host callback and base64 error messages when `Error.prepareStackTrace`
  reads or freezes the error, fixing a regression introduced in
  [#521](https://github.com/hyperlight-dev/hyperlight-js/pull/521). Recreate
  persisted snapshots to include the fix.
- Back `Math.random` with libc `rand()` so it is reseeded on snapshot
  restore. Previously every restore replayed the sequence captured in the
  snapshot. Snapshots saved by earlier versions keep the old behavior and must
  be recreated. ([#516](https://github.com/hyperlight-dev/hyperlight-js/pull/516))

## [v0.7.0] - 2026-12-09

### Changed

- **Breaking:** Upgrade Hyperlight from 0.19 to
  [0.20.0](https://github.com/hyperlight-dev/hyperlight/releases/tag/v0.20.0)
  (snapshot ABI 12). Recreate persisted snapshots with the new runtime and
  rebuild custom guests, including native modules.
- **Breaking (Rust):** Remove `SandboxBuilder::get_config()` and the
  `SandboxConfiguration` re-export. Use `input_transport()` and `output_transport()`
  to read effective queue settings. Existing per-field setters are unchanged.
- **Breaking:** Remove the `print_debug` Cargo feature, which Hyperlight no longer
  supports. Use a tracing subscriber to collect debug logs instead.

### Fixed

- Provide temporary ARM64 guest shims for `memchr` and `strchr` while Hyperlight
  libc is missing its strict-alignment fallbacks.

## [v0.6.1] - 2026-12-03

### Fixed

- Fix crate provenance preparation when Cargo leaves publish archives in
  temporary paths. Download published archives with retries and verify
  byte-for-byte matches against packages from the tagged source before creating
  missing provenance. Preserve verification of existing provenance on retries.
- Make release branch creation retry-safe and require it to succeed before
  publishing. Existing release branches must point to the tagged commit.

## [v0.6.0] - 2026-11-25

### Changed

- **Breaking:** Upgrade Hyperlight from 0.18 to 0.19 and remove the separate guest
  heap setting: Rust `SandboxBuilder::with_guest_heap_size` and Node.js
  `SandboxBuilder.setHeapSize` no longer exist. Use `with_guest_scratch_size` /
  `setScratchSize` instead. Scratch now shares one budget across the heap, stack,
  transport pools, page tables, and copy-on-write pages, with a default and minimum
  of 5 MiB. It is not a JavaScript-only heap allowance; re-evaluate memory budgets
  when migrating. Exhaustion aborts and poisons the sandbox; restore a snapshot
  before reuse. ([#429](https://github.com/hyperlight-dev/hyperlight-js/pull/429))
- **Breaking:** Snapshot metadata now uses schema version 2. Snapshots produced by
  v0.5.0 are rejected because their base may not have registered the host functions
  recorded in metadata. Recreate persisted snapshots with the new runtime rather
  than editing their metadata. The Hyperlight 0.19 upgrade also changes the
  underlying snapshot ABI.
  ([#422](https://github.com/hyperlight-dev/hyperlight-js/pull/422),
  [#429](https://github.com/hyperlight-dev/hyperlight-js/pull/429))
- **Breaking for custom native runtimes:** Upgrade `rquickjs` from 0.12 to 0.14,
  including its QuickJS engine update. Update custom runtime dependencies to
  `rquickjs = "0.14"` and rebuild guests. Upstream buffer/typed-array byte accessors
  are now unsafe, their safe `AsRef` implementations are removed, and raw buffer
  accessors return slice pointers. Review custom modules against the
  [upstream migration notes](https://github.com/DelSkayn/rquickjs/blob/v0.14.0/CHANGELOG.md).
  ([#326](https://github.com/hyperlight-dev/hyperlight-js/pull/326))
- Host and guest builds now use separate pinned Rust toolchains. The standard
  `just` build recipes install both, allowing host dependencies to advance without
  changing the guest compiler. Update the module resolver to `oxc_resolver`
  11.24.3.
  ([#389](https://github.com/hyperlight-dev/hyperlight-js/pull/389),
  [#390](https://github.com/hyperlight-dev/hyperlight-js/pull/390))
- Update observability dependencies to `tracing-opentelemetry` 0.34 and
  `tracing-tracy` 0.12.
  ([#356](https://github.com/hyperlight-dev/hyperlight-js/pull/356),
  [#413](https://github.com/hyperlight-dev/hyperlight-js/pull/413))
- Update the MCP server example to `@modelcontextprotocol/sdk` 1.32.2 and Hono
  4.13.18.
  ([#387](https://github.com/hyperlight-dev/hyperlight-js/pull/387),
  [#439](https://github.com/hyperlight-dev/hyperlight-js/pull/439))
- CI now separates code checks from builds, restores primed Rust and guest sysroot
  caches, uses shorter benchmarks, and skips expensive jobs for documentation-only
  PRs. Group Hyperlight dependency updates so host and guest versions stay aligned.
  ([#399](https://github.com/hyperlight-dev/hyperlight-js/pull/399),
  [#438](https://github.com/hyperlight-dev/hyperlight-js/pull/438))

### Removed

- **Breaking (Rust):** Remove `ProtoJSSandbox::set_module_loader`, `host_module`,
  and `register`. Configure resources before `build()` using
  `SandboxBuilder::with_module_loader` and `with_host_function_modules`, supplying
  `HostFunctionModule` values. `HostModule` is now internal.
  ([#448](https://github.com/hyperlight-dev/hyperlight-js/pull/448))
- **Breaking (Node.js):** Remove `ProtoJSSandbox.hostModule`, `register`, and the
  `HostModule` export. Create `HostFunctionModule` instances and pass them to
  `SandboxBuilder.setHostFunctionModules` before `build()`.
  ([#448](https://github.com/hyperlight-dev/hyperlight-js/pull/448))
- **Breaking:** Remove deprecated Rust `with_guest_input_buffer_size` /
  `with_guest_output_buffer_size` and Node.js `setInputBufferSize` /
  `setOutputBufferSize`. Use `with_input_transport_pool_pages` /
  `with_output_transport_pool_pages` or `setInputTransportPoolPages` /
  `setOutputTransportPoolPages` for explicit pool budgets, and the corresponding
  transport-buffer-size setters for individual buffers. Pool budgets are in pages,
  not bytes; this is not a direct rename.
  ([#448](https://github.com/hyperlight-dev/hyperlight-js/pull/448))
- **Breaking:** Remove `JSSandbox::poisoned()` and `LoadedJSSandbox::poisoned()`;
  use `status().is_poisoned()`. In Node.js, replace the removed `poisoned` getter
  with `status === 'poisoned'`.
  ([#448](https://github.com/hyperlight-dev/hyperlight-js/pull/448))

### Fixed

- Update Node.js binding dependencies: `arc-swap` 1.9.5 includes fixes for
  use-after-free and cross-instance type confusion, and `napi` 3.16.2 fixes
  per-environment teardown for multi-load addons and leaking `AsyncTask` promises.
  ([#443](https://github.com/hyperlight-dev/hyperlight-js/pull/443),
  [#450](https://github.com/hyperlight-dev/hyperlight-js/pull/450))
- Avoid redundant host-function registration during load/unload cycles. Restoring
  a snapshot with different host functions registers them once and updates the
  base snapshot, so subsequent cycles avoid unnecessary guest calls.
  ([#422](https://github.com/hyperlight-dev/hyperlight-js/pull/422))
- Fix Windows rebuild failures caused by losing the Hyperlight surrogate
  executable from the build output directory.
  ([#404](https://github.com/hyperlight-dev/hyperlight-js/pull/404),
  [#429](https://github.com/hyperlight-dev/hyperlight-js/pull/429))
- Publish all existing npm platform packages, including ARM64, using trusted
  publishing. Reruns after a partial release skip already-published versions,
  and successful publishes no longer fail a premature registry visibility check.
  ([#401](https://github.com/hyperlight-dev/hyperlight-js/pull/401))
- Remove an unsupported toolchain input from CI setup.
  ([#405](https://github.com/hyperlight-dev/hyperlight-js/pull/405))

[Prerelease]: https://github.com/hyperlight-dev/hyperlight-js/compare/v0.7.0...HEAD
[v0.7.0]: https://github.com/hyperlight-dev/hyperlight-js/compare/v0.6.1...v0.7.0
[v0.6.1]: https://github.com/hyperlight-dev/hyperlight-js/compare/v0.6.0...v0.6.1
[v0.6.0]: https://github.com/hyperlight-dev/hyperlight-js/compare/v0.5.0...v0.6.0
