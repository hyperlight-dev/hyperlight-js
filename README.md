# Hyperlight-js

Provides a capability to run JavaScript inside of Hyperlight using quickjs as the JavaScript engine.

## Documentation

- [Changelog](CHANGELOG.md) - Significant changes and breaking-change migrations
- [Release checklist](docs/release.md) - Preparing and publishing releases

- [Custom guest runtimes](docs/extending-runtime.md) - Extend with native modules and build and embed a custom guest using cargo-hyperlight

- [Execution Monitors](docs/execution-monitors.md) - Timeout and resource limit enforcement for handler execution
- [Persistent snapshots](docs/persistent-snapshots.md) - Save and restore sandbox state across processes
- [Observability](docs/observability.md) - Metrics and tracing
- [Crashdumps](docs/create-and-analyse-guest-crashdumps.md) - Creating and analyzing guest crash dumps
- [Debugging the guest runtime](docs/guest-runtime-debugging.md) - Debugging the guest runtime using GDB or LLDB
- [JS Host API](src/js-host-api/README.md) - Node.js bindings (includes user modules and host functions)

## Build prerequisites  

1. Install [Rust](https://www.rust-lang.org/tools/install)
1. Install [just](https://github.com/casey/just). -  `cargo install just`.
1. Install clang:

For Windows [see here](https://learn.microsoft.com/en-us/cpp/build/clang-support-msbuild?view=msvc-170#install-1).

For Ubuntu:

```bash
    wget https://apt.llvm.org/llvm.sh 
    chmod +x ./llvm.sh
    sudo ./llvm.sh 23 all
    sudo ln -s /usr/lib/llvm-23/bin/clang-cl /usr/bin/clang-cl
    sudo ln -s /usr/lib/llvm-23/bin/llvm-lib /usr/bin/llvm-lib
```

For Azure Linux:

```bash  
    LLVM_VERSION="23.1.7"  
    # x86_64 
    LLVM_SHA256="18d3b71c62d87d2593e10fb8043b2c7484f3467fd2628c0055ff4629bfe48d78"
    # aarch64
    LLVM_SHA256="66cef051e42dd9b131130495079886549a51c6c03766636a7ec3d505c04ff153"
    case "$(uname -m)" in
        x86_64) LLVM_ARCH=X64 ;;
        aarch64) LLVM_ARCH=ARM64 ;;
    esac
    
    LLVM_PREFIX=/opt/llvm
    export LIBCLANG_PATH="$LLVM_PREFIX/lib"
    LLVM_TEMP=$(mktemp -d)
    LLVM_ARCHIVE="LLVM-${LLVM_VERSION}-Linux-${LLVM_ARCH}.tar.xz"
    LLVM_URL="https://github.com/llvm/llvm-project/releases/download/llvmorg-${LLVM_VERSION}/${LLVM_ARCHIVE}"
    curl --proto '=https' --tlsv1.2 --retry 10 --retry-connrefused --location --silent --show-error --fail \
        "$LLVM_URL" -o "$LLVM_TEMP/llvm.tar.xz"
    echo "$LLVM_SHA256  $LLVM_TEMP/llvm.tar.xz" | sha256sum --check --strict
    mkdir -p "$LLVM_PREFIX"
    tar -xJf "$LLVM_TEMP/llvm.tar.xz" -C "$LLVM_PREFIX" --strip-components=1
    
    for tool in clang clang++ clang-format clang-tidy clangd ld.lld lld llvm-ar llvm-config llvm-objcopy llvm-objdump llvm-readelf; do
        ln -sfn "$LLVM_PREFIX/bin/$tool" "/usr/local/bin/$tool"
        if [[ "$tool" != lld ]]; then
            "$LLVM_PREFIX/bin/$tool" --version
        fi
    done  
    rm -rf "$LLVM_TEMP"
```

For macOS:

```bash
    xcode-select --install
```

`cargo-hyperlight` searches `PATH` for `llvm-ar`; otherwise it may find
Apple's incompatible archiver. Add a provisioned compatible LLVM installation (v 23)
to `PATH`, or add the active Rust toolchain's LLVM directory:

```bash
    export PATH="$(rustc --print sysroot)/lib/rustlib/$(rustc -vV | sed -n 's/^host: //p')/bin:$PATH"
```

```powershell
    $hostTriple = (rustc -vV | Select-String '^host: ').Line.Substring(6)
    $env:Path = "$(rustc --print sysroot)\lib\rustlib\$hostTriple\bin;$env:Path"
```

## Supported platforms

| Host OS | Architecture | Hypervisor |
| ------- | ------------ | ---------- |
| Linux   | x86_64       | KVM or MSHV |
| Linux   | aarch64      | KVM or MSHV |
| Windows | x86_64       | Windows Hypervisor Platform (WHP) |
| Windows | aarch64      | Windows Hypervisor Platform (WHP) |
| macOS   | aarch64      | Hypervisor.framework |

The guest runs on the same architecture as the host, so an aarch64 host builds
and runs an `aarch64-hyperlight-none` guest.

Note that MSHV is x86_64-only in practice: `hyperlight-host` compiles an aarch64
MSHV backend, but it is a stub whose hypervisor detection always reports absent.

## Building

To build the project, run:

```console
# Build the project
just build
```

## Testing

To run the tests, run:

```console
just test
```

Use `just test-all` to also run monitor and Node.js binding tests.

## Guest Memory

`SandboxBuilder::with_guest_scratch_size(bytes)` controls the shared
writable-memory budget for the guest heap, stack, transport pools, page tables,
and copy-on-write pages. The default and minimum are 5 MiB; smaller requests
are clamped to that minimum.
Increase scratch for allocation-heavy handlers or larger transport pools. This
budget is not a JavaScript-only heap limit or a total host-process memory limit.

Exhaustion aborts the guest with `GuestAborted(MallocFailed, ...)` and poisons the
sandbox. Restore a snapshot or build a replacement before executing again.
Node.js uses `SandboxBuilder.setScratchSize(bytes)` and reports `ERR_GUEST_ABORT`.

## Running the examples

### run_handler example

The run_handler example demonstrates how to process a json formatted event using a JavaScript handler function. 

```console
cargo run --example run_handler 
```

Once you see ```Enter the name of the example to run or 'exit' to quit:``` you can enter the name of the example you want to run, valid names are the names of directories in `src/hyperlight-js/examples/data` (e.g., `echo`, `fibonacci`, `regex`) or `exit` to quit.

Alternatively you can pass the name of the sample that you want to run on the command line:

```console
cargo run --example run_handler <name_of_sample>
```

### Metrics example

The metrics example demonstrates how to use the prometheus to collect metrics from the guest.

```console
cargo run --example metrics 
```

### Tracing examples

The tracing example demonstrates how to use to configure tracing subscribers

- tracing_forest subscriber

    ```console
    cargo run --example tracing forest
    ```

    The forest renderer omits wall-clock timestamps and ANSI colors.

- fmt subscriber

    ```console
    cargo run --example tracing fmt
    ```

## Debugging the guest runtime `hyperlight-js-runtime`

Hyperlight-js supports debugging the guest runtime using GDB or LLDB through the `gdb` feature.
For instructions on how to set up debugging, see the [Debugging the guest runtime](docs/guest-runtime-debugging.md) guide.

## Verifying releases

Use the GitHub CLI to verify a release's attestation, replacing `<tag>` with the
release tag:

```console
gh release verify <tag> --repo hyperlight-dev/hyperlight-js
```

See [immutable releases and provenance](docs/release.md#immutable-releases-and-provenance)
for what the release attestations cover. Cargo does not automatically verify build
provenance.
