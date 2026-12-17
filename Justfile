set windows-shell := ["pwsh.exe", "-NoLogo", "-Command"]
default-target:= "debug"
set-env-command := if os() == "windows" { "$env:" } else { "export " }
latest-release:= if os() == "windows" {"$(git tag -l --sort=v:refname | select -last 2 | select -first 1)"} else {`git tag -l --sort=v:refname | tail -n 2 | head -n 1`}

# in windows we need to replace the backslashes with forward slashes
# otherwise clang will misinterpret the paths
PWD := replace(justfile_dir(), "\\", "/")

# Set the HYPERLIGHT_CFLAGS so cargo-hyperlight applies them when building the runtimes:
# * include the headers required by hyperlight-js-runtime (notably the <math.h>
#   shim that keeps newlib's classification macros off the long double path,
#   which would otherwise need soft-float builtins the guest does not link)
# * define __wasi__ as this disables threading support in quickjs
export HYPERLIGHT_CFLAGS := \
    "-I" + PWD + "/src/hyperlight-js-runtime/include " + \
    "-D__wasi__=1 " + \
    "-D_POSIX_MONOTONIC_CLOCK "

# On Windows, use Ninja generator for CMake to avoid aws-lc-sys build issues with Visual Studio generator
export CMAKE_GENERATOR := if os() == "windows" { "Ninja" } else { "" }

# The hyperlight guest target. The guest runs on the same architecture as the
# host, so derive it rather than hardcoding x86_64.
guest-target := arch() + "-hyperlight-none"

# Install the host and guest toolchains and components from their pin files.
ensure-toolchains:
    rustup toolchain install
    cd src/hyperlight-js-runtime && rustup toolchain install

ensure-tools: ensure-toolchains
    cargo install cargo-hyperlight --locked

# Check if npm is installed, install automatically if missing (Linux)
[private]
[unix]
check-npm:
    @bash dev/check-npm.sh

# Check if npm is installed, install automatically if missing (Windows)
[private]
[windows]
check-npm:
    @pwsh.exe -NoLogo -File dev/check-npm.ps1

check:
    cargo check

check-license-headers:
    ./dev/check-license-headers.sh

# Use dev-latest for the Prerelease section, or a release tag such as v0.6.0.
@create-release-notes tag:
    echo "## What's Changed"
    bash dev/extract-changelog.sh {{ if tag == "dev-latest" { "Prerelease" } else { tag } }}
    gh api repos/{owner}/{repo}/releases/generate-notes -f tag_name={{ tag }} | jq -r '.body' | sed '1,/## What'"'"'s Changed/d'

clippy target=default-target features="": (ensure-tools)
    cd src/hyperlight-js-runtime && cargo hyperlight clippy -p hyperlight-js-runtime \
            --target={{ guest-target }} \
            --profile={{ if target == "debug" {"dev"} else { target } }} \
            -- -D warnings
    cargo clippy --all-targets \
        --profile={{ if target == "debug" {"dev"} else { target } }} \
        {{ if features =="" {''} else if features=="no-default-features" {"--no-default-features" } else {"--no-default-features -F " + features } }} \
        -- -D warnings
    cargo clippy --manifest-path src/js-host-api/Cargo.toml \
        --profile={{ if target == "debug" {"dev"} else { target } }} \
        {{ if features =="" {''} else if features=="no-default-features" {"--no-default-features" } else {"--no-default-features -F " + features } }} \
        -- -D warnings

clippy-apply-fix-unix:
    cd src/hyperlight-js-runtime && \
        cargo clippy --fix --all
    cargo clippy --fix --all

clippy-apply-fix-windows:
    cargo clippy --target x86_64-pc-windows-msvc --fix --all

fmt-check: fmt-check-rust fmt-check-js
    @echo "✅ All format checks passed!"

fmt-check-rust:
    -rustup component add --toolchain nightly rustfmt
    cargo +nightly fmt --all -- --check
    cargo +nightly fmt --manifest-path src/hyperlight-js-runtime/Cargo.toml -- --check
    cargo +nightly fmt --manifest-path src/js-host-api/Cargo.toml -- --check

fmt-check-js: check-npm
    cd src/js-host-api && npm install
    cd src/js-host-api && npm run fmt:check

fmt-apply: fmt-apply-rust fmt-apply-js
    @echo "✅ All formatting applied!"

fmt-apply-rust:
    -rustup component add --toolchain nightly rustfmt
    cargo +nightly fmt --all
    cargo +nightly fmt --manifest-path src/hyperlight-js-runtime/Cargo.toml
    cargo +nightly fmt --manifest-path src/js-host-api/Cargo.toml

fmt-apply-js: check-npm
    cd src/js-host-api && npm install
    cd src/js-host-api && npm run fmt

# Lint everything (Rust + JS)
lint target=default-target features="": (clippy target features) (lint-js)
    @echo "✅ All linting passed!"

# Lint JS only (eslint)
lint-js: check-npm
    cd src/js-host-api && npm install
    cd src/js-host-api && npm run lint

# Fix JS lint errors
lint-js-fix: check-npm
    cd src/js-host-api && npm install
    cd src/js-host-api && npm run lint:fix

build target=default-target features="": (build-rust target features) (build-js-host-api target features) (build-native-runtime target)
build-trace target=default-target features="": (build-rust-trace target features)

build-native-runtime target=default-target:
    cargo build --manifest-path=./src/hyperlight-js-runtime/Cargo.toml --profile={{ if target == "debug" {"dev"} else { target } }}

build-rust target=default-target features="": ensure-toolchains
    cd src/hyperlight-js && \
      cargo build {{ if features =="" {''} else if features=="no-default-features" {"--no-default-features" } else {"--no-default-features -F " + features } }} --profile={{ if target == "debug" {"dev"} else { target } }}

build-rust-trace target=default-target features="": ensure-toolchains
    cd src/hyperlight-js && \
      cargo build {{ if features =="" {'-F trace_guest'} else if features=="no-default-features" {"--no-default-features -F trace_guest" } else {"--no-default-features -F trace_guest," + features } }} --profile={{ if target == "debug" {"dev"} else { target } }}

build-js-host-api target=default-target features="": check-npm (build-rust target features)
    cd src/js-host-api && npm install
    cd src/js-host-api && npx napi build --platform {{ if target == "release" { "--release" } else { "" } }} {{ if features == "" { "" } else { "--features=" + features } }}
    cd src/js-host-api && npm run normalize:types

build-all: (build "debug") (build "release")
    @echo "✅ All builds complete!"

run-examples target=default-target features="": (build target)
    cargo run --profile={{ if target == "debug" {"dev"} else { target } }} {{ if features =="" {''} else if features=="no-default-features" {"--no-default-features" } else {"--no-default-features -F " + features } }} --example run_handler echo
    cargo run --profile={{ if target == "debug" {"dev"} else { target } }} {{ if features =="" {''} else if features=="no-default-features" {"--no-default-features" } else {"--no-default-features -F " + features } }} --example run_handler fibonacci
    cargo run --profile={{ if target == "debug" {"dev"} else { target } }} {{ if features =="" {''} else if features=="no-default-features" {"--no-default-features" } else {"--no-default-features -F " + features } }} --example run_handler regex
    cargo run --profile={{ if target == "debug" {"dev"} else { target } }} {{ if features =="" {''} else if features=="no-default-features" {"--no-default-features" } else {"--no-default-features -F " + features } }} --example user_modules
    cargo run --profile={{ if target == "debug" {"dev"} else { target } }} {{ if features =="" {''} else if features=="no-default-features" {"--no-default-features" } else {"--no-default-features -F function_call_metrics," + features } }} --example metrics
    cargo run --profile={{ if target == "debug" {"dev"} else { target } }} {{ if features =="" {''} else if features=="no-default-features" {"--no-default-features" } else {"--no-default-features -F " + features } }} --example metrics
    cargo run --profile={{ if target == "debug" {"dev"} else { target } }} {{ if features =="" {'--features guest-call-stats,monitor-wall-clock,monitor-cpu-time'} else if features=="no-default-features" {"--no-default-features -F guest-call-stats,monitor-wall-clock,monitor-cpu-time" } else {"--no-default-features -F guest-call-stats,monitor-wall-clock,monitor-cpu-time," + features } }} --example execution_stats
    cargo run --profile={{ if target == "debug" {"dev"} else { target } }} {{ if features =="" {''} else if features=="no-default-features" {"--no-default-features" } else {"--no-default-features -F " + features } }} --example persistent_snapshot -- write target/persistent-rust-snapshot
    cargo run --profile={{ if target == "debug" {"dev"} else { target } }} {{ if features =="" {''} else if features=="no-default-features" {"--no-default-features" } else {"--no-default-features -F " + features } }} --example persistent_snapshot -- read target/persistent-rust-snapshot

run-examples-tracing target=default-target features="": (build target)
    cargo run --profile={{ if target == "debug" {"dev"} else { target } }} {{ if features =="" {'--features function_call_metrics'} else if features=="no-default-features" {"--no-default-features" } else {"--no-default-features -F " + features } }} --example tracing fmt
    cargo run --profile={{ if target == "debug" {"dev"} else { target } }} {{ if features =="" {'--features function_call_metrics'} else if features=="no-default-features" {"--no-default-features" } else {"--no-default-features -F " + features } }} --example tracing forest

clean:
    cargo clean
    cd src/hyperlight-js-runtime && cargo clean
    cd src/js-host-api && cargo clean
    -rm -rf src/hyperlight-js-runtime/tests/fixtures/extended_runtime/target
    -rm -rf src/hyperlight-js-runtime/tests/fixtures/native_math/target
    -rm -rf src/js-host-api/node_modules
    -rm -f src/js-host-api/*.node
    -rm -f src/js-host-api/index.js
    -rm -f src/js-host-api/index.d.ts

# TESTING
test-auto-approve-dependabot:
    bash -n dev/auto-approve-dependabot.sh
    bash -n dev/test-auto-approve-dependabot.sh
    bash dev/test-auto-approve-dependabot.sh

lint-auto-approve-dependabot:
    shellcheck --exclude=SC2001 dev/auto-approve-dependabot.sh dev/test-auto-approve-dependabot.sh

# On Windows, create surrogates on demand rather than pre-creating the pool in
# every test process. This leaves the maximum surrogate pool size unchanged.
test-env-command := if os() == "windows" { "$env:HYPERLIGHT_INITIAL_SURROGATES='0'; " } else { "" }

# Metrics tests cannot run with other tests they are marked as ignored so that cargo test works
# There may be tests that we really want to ignore so we cant just use --ignored and run then we have to
# specify the test name of the ignored tests that we want to run
# NOTE: If features is non-empty, the test will be ran with no-default-features + the given features
test target=default-target features="": (build target)
    {{ test-env-command }}cd src/hyperlight-js && cargo test {{ if features =="" {''} else if features=="no-default-features" {"--no-default-features" } else {"--no-default-features -F " + features } }} --profile={{ if target == "debug" {"dev"} else { target } }}
    {{ test-env-command }}cd src/hyperlight-js && cargo test {{ if features =="" {''} else if features=="no-default-features" {"--no-default-features" } else {"--no-default-features -F " + features } }} handle_termination --profile={{ if target == "debug" {"dev"} else { target } }} -- --ignored --nocapture
    {{ test-env-command }}cd src/hyperlight-js && cargo test {{ if features =="" {''} else if features=="no-default-features" {"--no-default-features" } else {"--no-default-features -F " + features } }} test_metrics --profile={{ if target == "debug" {"dev"} else { target } }} -- --ignored --nocapture
    {{ test-env-command }}cargo test --manifest-path=./src/hyperlight-js-runtime/Cargo.toml --test=native_cli --profile={{ if target == "debug" {"dev"} else { target } }}
    just test-native-modules {{ target }}

# Test with monitor features enabled (wall-clock and CPU time monitors)
# Note: We exclude test_metrics (requires process isolation, already run by `test`)
# and native_modules (requires custom guest runtime, run by `test-native-modules`)
test-monitors target=default-target:
    {{ test-env-command }}cd src/hyperlight-js && cargo test --features monitor-wall-clock,monitor-cpu-time --profile={{ if target == "debug" {"dev"} else { target } }} -- --include-ignored --skip test_metrics --skip custom_native_module --skip builtin_modules_work_with_custom --skip console_log_works_with_custom --skip custom_globals_and_host_clock

test-js-host-api target=default-target features="": (build-js-host-api target features)
    {{ test-env-command }}cargo test --manifest-path src/js-host-api/Cargo.toml --profile={{ if target == "debug" {"dev"} else { target } }}
    {{ test-env-command }}cd src/js-host-api && npm test

# Test custom native modules:
# 1. Runs the runtime crate's native_modules unit/pipeline tests (native binary)
# 2. Builds and embeds the fixture from its manifest and runs the VM tests
# 3. Rebuilds hyperlight-js with the default guest

test-native-modules target=default-target: (check-fixture-lock) (_test-native-modules-unit target) (_test-native-modules-manifest target) (_test-native-modules-restore target)

[private]
_test-native-modules-unit target=default-target:
    {{ test-env-command }}cargo test --manifest-path=./src/hyperlight-js-runtime/Cargo.toml --test=native_modules --profile={{ if target == "debug" {"dev"} else { target } }}

[private]
_test-native-modules-manifest target=default-target:
    {{ test-env-command }}{{ set-env-command }}HYPERLIGHT_JS_RUNTIME_MANIFEST_PATH="{{PWD}}/src/hyperlight-js-runtime/tests/fixtures/extended_runtime/Cargo.toml" {{ if os() == "windows" { ";" } else { "&&" } }} cargo test -p hyperlight-js --test native_modules --test runtime_build --profile={{ if target == "debug" {"dev"} else { target } }} -- --include-ignored --nocapture

[private]
_test-native-modules-restore target=default-target:
    @echo "Rebuilding hyperlight-js with default guest runtime..."
    cd src/hyperlight-js && cargo build --profile={{ if target == "debug" {"dev"} else { target } }}

# Compiles what the CI build job compiles, without running it, so the Prime
# Caches workflow can save it.
prime-caches target=default-target: (build target)
    cd src/hyperlight-js && cargo test --no-run --profile={{ if target == "debug" {"dev"} else { target } }}
    cd src/hyperlight-js && cargo test --no-run --features monitor-wall-clock,monitor-cpu-time --profile={{ if target == "debug" {"dev"} else { target } }}
    cargo test --no-run --manifest-path=./src/hyperlight-js-runtime/Cargo.toml --test=native_cli --test=native_modules --profile={{ if target == "debug" {"dev"} else { target } }}
    cargo test --no-run --manifest-path src/js-host-api/Cargo.toml --profile={{ if target == "debug" {"dev"} else { target } }}
    cargo build --example run_handler --example metrics --example persistent_snapshot --example tracing --profile={{ if target == "debug" {"dev"} else { target } }}
    cargo build --example execution_stats --features guest-call-stats,monitor-wall-clock,monitor-cpu-time --profile={{ if target == "debug" {"dev"} else { target } }}

# ── Version bumping & fixture-lock consistency ──────────────────────────────
# The extended_runtime test fixture is a separate `[workspace]` that is excluded
# from the root workspace (see the root Cargo.toml `exclude`), so it keeps its
# OWN committed Cargo.lock. `cargo set-version` bumps the workspace crates + the
# root lock but cannot reach the excluded fixture, leaving its lock pinning the
# old version — which then fails the native_modules `--locked` build. These two
# recipes keep them in lockstep.

# Bump all crate and npm package versions together.
# The publish workflow updates optionalDependencies to the release version.
# Requires cargo-edit (`cargo install cargo-edit`). ALWAYS use this instead of a
# bare `cargo set-version` / `npm version` when preparing a release.
set-version version:
    # Rust: workspace crates + root lock, then the excluded fixture lock
    cargo set-version {{ version }}
    cargo update \
        --manifest-path src/hyperlight-js-runtime/tests/fixtures/extended_runtime/Cargo.toml \
        -p hyperlight-js-runtime -p hyperlight-js-common
    # npm: main + the 6 platform package.json versions (--ignore-scripts avoids needing node_modules)
    cd src/js-host-api && npm version {{ version }} --no-git-tag-version --allow-same-version --ignore-scripts
    cd src/js-host-api/npm/linux-x64-gnu && npm version {{ version }} --no-git-tag-version --allow-same-version --ignore-scripts
    cd src/js-host-api/npm/linux-x64-musl && npm version {{ version }} --no-git-tag-version --allow-same-version --ignore-scripts
    cd src/js-host-api/npm/win32-x64-msvc && npm version {{ version }} --no-git-tag-version --allow-same-version --ignore-scripts
    cd src/js-host-api/npm/win32-arm64-msvc && npm version {{ version }} --no-git-tag-version --allow-same-version --ignore-scripts
    cd src/js-host-api/npm/darwin-arm64 && npm version {{ version }} --no-git-tag-version --allow-same-version --ignore-scripts
    cd src/js-host-api/npm/linux-arm64-gnu && npm version {{ version }} --no-git-tag-version --allow-same-version --ignore-scripts
    # Verify the npm lockfile
    cd src/js-host-api && npm ci --dry-run --omit=optional --ignore-scripts

# Fail fast if the excluded fixture lock has drifted from the workspace version.
# Without this, drift only surfaces as a cryptic poisoned-LazyLock panic inside
# the native_modules unit tests. Fix drift with `just set-version <version>`.
# Wired into `test-native-modules` so CI catches it before the confusing failure.
check-fixture-lock:
    cargo metadata --locked --format-version 1 \
        --manifest-path src/hyperlight-js-runtime/tests/fixtures/extended_runtime/Cargo.toml \
        {{ if os() == "windows" { "> $null" } else { "> /dev/null" } }}

# Run js-host-api examples (simple.js, calculator.js, unload.js, interrupt.js, cpu-timeout.js, host-functions.js)
run-js-host-api-examples target=default-target features="": (build-js-host-api target features)
    @echo "Running js-host-api examples..."
    @echo ""
    cd src/js-host-api && node examples/simple.js
    @echo ""
    cd src/js-host-api && node examples/calculator.js
    @echo ""
    cd src/js-host-api && node examples/unload.js
    @echo ""
    cd src/js-host-api && node examples/interrupt.js
    @echo ""
    cd src/js-host-api && node examples/cpu-timeout.js
    @echo ""
    cd src/js-host-api && node examples/host-functions.js
    @echo ""
    cd src/js-host-api && node examples/user-modules.js
    @echo ""
    cd src/js-host-api && node examples/persistent-snapshot.js write ../../target/persistent-node-snapshot
    cd src/js-host-api && node examples/persistent-snapshot.js read ../../target/persistent-node-snapshot
    @echo ""
    @echo "✅ All examples completed successfully!"

test-all target=default-target features="": (test target features) (test-monitors target) (test-js-host-api target features)
    @echo "✅ All tests passed!"

# warning, compares to and then OVERWRITES the given baseline
bench-ci baseline target=default-target features="":
    cd src/hyperlight-js && cargo bench --bench benchmarks --features monitor-wall-clock,monitor-cpu-time {{ if features =="" {''} else if features=="no-default-features" {"--no-default-features" } else {"--no-default-features -F " + features } }} --profile={{ if target == "debug" {"dev"} else { target } }} -- --verbose --save-baseline {{baseline}}
bench target=default-target features="":
    cd src/hyperlight-js && cargo bench --bench benchmarks --features monitor-wall-clock,monitor-cpu-time {{ if features =="" {''} else if features=="no-default-features" {"--no-default-features" } else {"--no-default-features -F " + features } }} --profile={{ if target == "debug" {"dev"} else { target } }} -- --verbose
bench-download os hypervisor:
    gh release download -D target/ -p benchmarks_{{ os }}_{{ hypervisor }}.tar.gz
    mkdir -p target/criterion {{ if os() == "windows" { "-Force" } else { "" } }}
    tar -zxvf target/benchmarks_{{ os }}_{{ hypervisor }}.tar.gz -C target/criterion/ --strip-components=1
