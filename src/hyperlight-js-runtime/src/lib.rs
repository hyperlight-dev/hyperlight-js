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
#![no_std]
extern crate alloc;

mod globals;
/// Hyperlight guest entry point — provides `hyperlight_main`,
/// `guest_dispatch_function`, and all guest plumbing.
/// Only compiled when building for the Hyperlight VM target.
#[cfg(hyperlight)]
mod guest;
#[cfg(all(test, not(hyperlight)))]
#[path = "guest/stubs/string.rs"]
mod guest_string_shims;
pub mod host;
mod host_fn;
/// Native module infrastructure for the JS runtime.
///
/// Contains the built-in native modules (io, crypto, console, require)
/// and the [`native_modules!`] macro for extending the runtime with
/// custom native modules in downstream crates.
pub mod modules;
pub(crate) mod utils;

use alloc::format;
use alloc::rc::Rc;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::cell::RefCell;

use anyhow::{anyhow, Context as _};
use hashbrown::HashMap;
use modules::NativeModuleLoader;
/// Re-export of the [`rquickjs`] crate that this runtime is built against.
///
/// The [`custom_globals!`] and [`native_modules!`] macros expand to code in
/// downstream extender crates that references rquickjs types through this
/// re-export (`$crate::rquickjs::...`). Extender crates should use these
/// re-exported types in their setup-function signatures so the generated glue
/// is bound to the *same* rquickjs version the runtime was compiled against —
/// turning what would otherwise be a silent ABI mismatch into a compile-time
/// error.
pub use rquickjs;
use rquickjs::loader::{ImportAttributes, Loader, Resolver};
use rquickjs::promise::MaybePromise;
use rquickjs::{Context, Ctx, Function, Module, Persistent, Result, Runtime, Value};
use serde::de::DeserializeOwned;
use serde::Serialize;
use tracing::instrument;

use crate::host::Host;
use crate::host_fn::{HostFunction, HostModuleLoader};

/// A handler is a javascript function that takes a single `event` object parameter,
/// and is registered to the static `Context` instance
#[derive(Clone)]
struct Handler<'a> {
    func: Persistent<Function<'a>>,
}

/// A module loader for user-registered modules.
///
/// Stores module source code keyed by qualified name (e.g. `user:utils`).
/// Modules are compiled lazily when first imported — this avoids ordering
/// issues between modules that depend on each other.
///
/// Implements both [`Resolver`] and [`Loader`] so it can be inserted into
/// the rquickjs module loader chain alongside the host and native loaders.
#[derive(Default, Clone)]
struct UserModuleLoader {
    modules: Rc<RefCell<HashMap<String, String>>>,
}

impl Resolver for UserModuleLoader {
    fn resolve(
        &mut self,
        _ctx: &Ctx<'_>,
        base: &str,
        name: &str,
        _attributes: Option<ImportAttributes<'_>>,
    ) -> Result<String> {
        if self.modules.borrow().contains_key(name) {
            Ok(name.to_string())
        } else {
            Err(rquickjs::Error::new_resolving(base, name))
        }
    }
}

impl Loader for UserModuleLoader {
    fn load<'js>(
        &mut self,
        ctx: &Ctx<'js>,
        name: &str,
        _attributes: Option<ImportAttributes<'js>>,
    ) -> Result<Module<'js>> {
        let source = self
            .modules
            .borrow()
            .get(name)
            .cloned()
            .ok_or_else(|| rquickjs::Error::new_loading(name))?;
        Module::declare(ctx.clone(), name, source)
    }
}

/// This is the main entry point for the library.
/// It manages the QuickJS runtime, as well as the registered handlers and host modules.
pub struct JsRuntime {
    context: Context,
    handlers: HashMap<String, Handler<'static>>,
    /// Lazily-loaded user modules, keyed by qualified name (e.g. `user:utils`).
    user_modules: UserModuleLoader,
}

// SAFETY:
// This is safe. The reason it is not automatically implemented by the compiler
// is because `rquickjs::Context` is not `Send` (it holds a raw pointer) and
// `UserModuleLoader` contains `Rc<RefCell<HashMap>>` which is `!Send`.
//
// Raw pointers in rust are not marked as `Send` as lint rather than an actual
// safety concern (see https://doc.rust-lang.org/nomicon/send-and-sync.html).
// Moreover, rquickjs DOES implement Send for Context when the "parallel" feature
// is enabled, further indicating that it is safe for this to implement `Send`.
//
// The `Rc<RefCell<>>` in `UserModuleLoader` is shared with the rquickjs loader
// chain (cloned during `set_loader`). This is safe because:
// 1. Every public method of `JsRuntime` takes `&mut self`, ensuring exclusive access.
// 2. The guest runtime is single-threaded (`#![no_std]` micro-VM).
// 3. The `Rc` clone only creates shared ownership within the same thread.
//
// If the runtime ever becomes multi-threaded, `Rc<RefCell<>>` would need to be
// replaced with `Arc<Mutex<>>` or similar.
unsafe impl Send for JsRuntime {}

impl JsRuntime {
    /// Create a new `JsRuntime` with the given host.
    ///
    /// The runtime includes all built-in native modules (io, crypto, console,
    /// require) plus any custom modules registered via
    /// [`register_native_module`](modules::register_native_module) or the
    /// [`native_modules!`] macro.
    #[instrument(skip_all, level = "info")]
    pub fn new<H: Host + 'static>(host: H) -> anyhow::Result<Self> {
        let runtime = Runtime::new().context("Unable to initialize JS_RUNTIME")?;
        let context = Context::full(&runtime).context("Unable to create JS context")?;

        // Setup the module loader.
        // We need to do this before setting up the globals as many of the globals are implemented
        // as native modules, and so they need the module loader to be able to be loaded.
        let host_loader = HostModuleLoader::default();
        let user_modules = UserModuleLoader::default();
        let native_loader = NativeModuleLoader;
        let module_loader = ModuleLoader::new(host);

        // User modules are second in the chain — after host modules but before
        // native and filesystem loaders — so `user:X` is resolved before falling
        // through to built-in or file-based resolution.
        //
        // NOTE: This means a user module with a qualified name matching a native
        // module (e.g. `"crypto"`) would shadow the built-in. In practice this
        // cannot happen accidentally because the host layer enforces the
        // `namespace:name` format (e.g. `"user:crypto"`), which never collides
        // with unqualified native module names.
        let loader = (
            host_loader.clone(),
            user_modules.clone(),
            native_loader,
            module_loader,
        );
        runtime.set_loader(loader.clone(), loader);

        let initialization = context.with(|ctx| -> anyhow::Result<()> {
            // we need to install the host loader in the context as the loader uses the context to
            // store some global state needed for module instantiation.
            host_loader.install(&ctx)?;

            let constructor = ctx.globals().get("Error").catch(&ctx)?;
            ctx.store_userdata(utils::ErrorConstructor(constructor))
                .map_err(|_| anyhow!("Failed to store Error constructor"))?;

            // Step 1: Setup the global objects in the context, so they are available to the handler scripts.
            globals::setup(&ctx).catch(&ctx)?;

            // Step 2: Setup custom globals registered by extender crates via custom_globals! macro.
            // Runs after built-in globals so custom setup can reference console, require, etc.
            // also allows custom_globals! to override some (io,console) built-in globals if needed (e.g. for testing).
            modules::setup_custom_globals(&ctx).catch(&ctx)?;

            // Step 3: Freeze built-in globals (handler code can't tamper)
            globals::freeze(&ctx).catch(&ctx)
        });
        if let Err(error) = initialization {
            context.with(|ctx| {
                let _ = ctx.remove_userdata::<utils::ErrorConstructor>();
            });
            return Err(error);
        }

        Ok(Self {
            context,
            handlers: HashMap::new(),
            user_modules,
        })
    }

    /// Register a host function in the specified module.
    /// The function takes and returns any type that can be (de)serialized by `serde`.
    pub fn register_host_function<Args, Output>(
        &mut self,
        module_name: impl Into<String>,
        function_name: impl Into<String>,
        function: impl fn_traits::Fn<Args, Output = anyhow::Result<Output>> + 'static,
    ) -> anyhow::Result<()>
    where
        Args: DeserializeOwned,
        Output: Serialize,
    {
        self.add_host_function(
            module_name,
            function_name,
            HostFunction::new_serde(function),
        )
    }

    /// Register a binary-capable host function in the specified module.
    ///
    /// This variant supports `Uint8Array` arguments and returns.
    /// Binary data is passed via a sidecar channel instead of JSON encoding,
    /// avoiding base64 overhead.
    ///
    /// The function receives:
    /// - `args_json`: JSON string with `{"__bin__": N}` placeholders for binary args
    /// - `binaries`: Packed binary sidecar (length-prefixed format)
    ///
    /// The function returns a tagged result:
    /// - `0x00` + JSON = JSON return value
    /// - `0x01` + bytes = raw binary return (becomes `Uint8Array` on JS side)
    pub fn register_binary_host_function(
        &mut self,
        module_name: impl Into<String>,
        function_name: impl Into<String>,
        function: impl Fn(String, Vec<u8>) -> anyhow::Result<Vec<u8>> + 'static,
    ) -> anyhow::Result<()> {
        self.add_host_function(module_name, function_name, HostFunction::new_bin(function))
    }

    /// Register a handler function with the runtime.
    /// The handler script is a JavaScript module that exports a function named `handler`.
    /// The handler function takes a single argument, which is the event data deserialized from a JSON string.
    pub fn register_handler(
        &mut self,
        function_name: impl Into<String>,
        handler_script: impl Into<String>,
        handler_pwd: impl Into<String>,
    ) -> anyhow::Result<()> {
        let function_name = function_name.into();
        let mut handler_script = handler_script.into();
        let handler_pwd = handler_pwd.into();

        // If the handler script doesn't already contain an ES export statement,
        // append one for the user. This is a convenience for the common case where
        // the handler script defines a handler function without explicitly exporting it.
        //
        // We check whether any line *starts* with `export` (after leading whitespace)
        // rather than using a naive `.contains("export")`, which would false-positive
        // on string literals (e.g. '<config mode="export">'), comments
        // (e.g. // TODO: export data), or identifiers (e.g. exportPath).
        if !has_export_statement(&handler_script) {
            handler_script.push_str("\nexport { handler };");
        }

        // We create a "virtual" path for the handler module based on the function name and the provided handler directory.
        let handler_path = make_handler_path(&function_name, &handler_pwd);

        let func = self.context.with(|ctx| -> anyhow::Result<_> {
            // Declare the module for the handler script, and evaluate it to get the exported handler function.
            let module =
                Module::declare(ctx.clone(), handler_path.as_str(), handler_script).catch(&ctx)?;

            let (module, promise) = module.eval().catch(&ctx)?;

            promise.finish::<()>().catch(&ctx)?;

            // Get the exported handler function from the module namespace
            let handler_func: Function = module.get("handler").catch(&ctx)?;

            // Save the handler function as a Persistent so it can be returned outside of the `enter` closure.
            Ok(Persistent::save(&ctx, handler_func))
        })?;

        // Store the handler function in the `handlers` map, so it can be called later when the handler is triggered.
        self.handlers.insert(function_name, Handler { func });

        Ok(())
    }

    /// Register a user module with the runtime.
    ///
    /// The module source is stored for lazy compilation — it will be compiled
    /// and evaluated by QuickJS the first time it is imported by a handler or
    /// another user module. This avoids ordering issues between interdependent
    /// modules.
    ///
    /// The `module_name` should be the fully qualified name (e.g. `user:utils`)
    /// that guest JavaScript will use in `import` statements.
    ///
    /// # Overwrite behaviour
    ///
    /// If a module with the same name is already registered, it is silently
    /// replaced. This is intentional — the host-side `JSSandbox` layer
    /// rejects duplicates before they reach this point, so an overwrite here
    /// only occurs during internal re-registration (e.g. after restore).
    ///
    /// # Validation
    ///
    /// The name must not be empty; an empty name returns an error.
    /// Primary validation (colons, reserved namespaces, duplicates) is
    /// enforced by the host-side `JSSandbox` layer; this check provides
    /// defense-in-depth at the guest boundary.
    pub fn register_module(
        &mut self,
        module_name: impl Into<String>,
        module_source: impl Into<String>,
    ) -> anyhow::Result<()> {
        let module_name = module_name.into();
        if module_name.trim().is_empty() {
            anyhow::bail!("Module name must not be empty");
        }
        self.user_modules
            .modules
            .borrow_mut()
            .insert(module_name, module_source.into());
        Ok(())
    }

    /// Run a registered handler function with the given event data.
    /// The event data is passed as a JSON string, and the handler function is expected to return a value that can be serialized to JSON.
    /// The result is returned as a JSON string.
    /// If `run_gc` is true, the runtime will run a garbage collection cycle after running the handler.
    pub fn run_handler(
        &mut self,
        function_name: String,
        event: String,
        run_gc: bool,
    ) -> anyhow::Result<String> {
        // Get the handler function from the `handlers` map. If there is no handler registered for the given function name, return an error.
        let handler = self
            .handlers
            .get(&function_name)
            .with_context(|| format!("No handler registered for function {function_name}"))?
            .clone();

        // Create a guard that will flush any output when dropped (i.e., after running the handler).
        // This makes sure that any output generated through libc is flushed out of the libc's stdout buffer.
        let _guard = FlushGuard;

        // Evaluate `handler(event)`, and get resulting object as String
        self.context.with(|ctx| {
            // Create a guard that will run a GC cycle when dropped if `run_gc` is true.
            let _gc_guard = MaybeRunGcGuard::new(run_gc, &ctx);

            // Restore the handler function from the Persistent reference.
            let func = handler.func.clone().restore(&ctx).catch(&ctx)?;

            // Call it with the event data parsed as a JSON value.
            let arg = ctx.json_parse(event).catch(&ctx)?;

            // If the handler returned a promise that resolves immediately, we resolve it.
            let promise: MaybePromise = func.call((arg,)).catch(&ctx)?;
            let obj: Value = promise.finish().catch(&ctx)?;

            // Serialize the result to a JSON string and return it.
            ctx.json_stringify(obj)
                .catch(&ctx)?
                .context("The handler function did not return a value")?
                .to_string()
                .catch(&ctx)
        })
    }

    /// Installs a host function in the runtime's module loader.
    fn add_host_function(
        &mut self,
        mod_name: impl Into<String>,
        fn_name: impl Into<String>,
        func: HostFunction,
    ) -> anyhow::Result<()> {
        self.context.with(|ctx| {
            ctx.userdata::<HostModuleLoader>()
                .context("HostModuleLoader not found in context")?
                .borrow_mut()
                .entry(mod_name.into())
                .or_default()
                .add_function(fn_name.into(), func);
            Ok(())
        })
    }
}

impl Drop for JsRuntime {
    fn drop(&mut self) {
        // make sure we flush any output when dropping the runtime
        modules::io::io::flush();
        // clear handlers to drop Persistent references before Context is dropped
        // otherwise the runtime will abort on drop due to the memory leak.
        self.handlers.clear();
        self.context.with(|ctx| {
            let _ = ctx.remove_userdata::<utils::ErrorConstructor>();
        });
    }
}

// A module loader that calls out to the host to resolve and load modules
#[derive(Clone)]
struct ModuleLoader {
    host: Rc<dyn Host>,
}

impl ModuleLoader {
    fn new(host: impl Host + 'static) -> Self {
        Self {
            host: Rc::new(host),
        }
    }
}

impl Resolver for ModuleLoader {
    fn resolve(
        &mut self,
        _ctx: &Ctx<'_>,
        base: &str,
        name: &str,
        _attributes: Option<ImportAttributes<'_>>,
    ) -> Result<String> {
        // quickjs uses the module path as the base for relative imports
        // but oxc_resolver expects the directory as the base
        let (dir, _) = base.rsplit_once('/').unwrap_or((".", ""));

        let path = self
            .host
            .resolve_module(dir.to_string(), name.to_string())
            .map_err(|_err| rquickjs::Error::new_resolving(base, name))?;

        // convert backslashes to forward slashes for windows compatibility
        let path = path.replace('\\', "/");
        Ok(path)
    }
}

impl Loader for ModuleLoader {
    fn load<'js>(
        &mut self,
        ctx: &Ctx<'js>,
        name: &str,
        _attributes: Option<ImportAttributes<'js>>,
    ) -> Result<Module<'js>> {
        let source = self
            .host
            .load_module(name.to_string())
            .map_err(|_err| rquickjs::Error::new_loading(name))?;

        Module::declare(ctx.clone(), name, source)
    }
}

fn make_handler_path(function_name: &str, handler_dir: &str) -> String {
    let handler_dir = if handler_dir.is_empty() {
        "."
    } else {
        handler_dir
    };

    let function_name = if function_name.is_empty() {
        "handler"
    } else {
        function_name
    };

    let function_name = function_name.replace('\\', "/");
    let mut handler_path = handler_dir.replace('\\', "/");
    if !handler_path.ends_with('/') {
        handler_path.push('/');
    }
    handler_path.push_str(&function_name);

    if !handler_path.ends_with(".js") && !handler_path.ends_with(".mjs") {
        handler_path.push_str(".js");
    }

    handler_path
}

/// Returns `true` if the script contains an actual ES `export` statement
/// (as opposed to the word "export" inside a string literal, comment, or
/// identifier like `exportPath`).
///
/// The heuristic checks whether any source line begins with `export` (after
/// optional leading whitespace). This avoids the false positives from a
/// naive `.contains("export")` while staying `no_std`-compatible.
fn has_export_statement(script: &str) -> bool {
    script.lines().any(|line| {
        let trimmed = line.trim_start();
        trimmed.starts_with("export ") || trimmed.starts_with("export{")
    })
}

// RAII guard that flushes the output buffer of libc when dropped.
// This is used to make sure we flush all output after running a handler, without needing to manually call it in every code path.
struct FlushGuard;

impl Drop for FlushGuard {
    fn drop(&mut self) {
        modules::io::io::flush();
    }
}

trait CatchJsErrorExt {
    type Ok;
    fn catch(self, ctx: &Ctx<'_>) -> anyhow::Result<Self::Ok>;
}

impl<T> CatchJsErrorExt for rquickjs::Result<T> {
    type Ok = T;
    fn catch(self, ctx: &Ctx<'_>) -> anyhow::Result<T> {
        match rquickjs::CatchResultExt::catch(self, ctx) {
            Ok(s) => Ok(s),
            Err(e) => Err(anyhow!("Runtime error: {e:#?}")),
        }
    }
}

// RAII guard that runs a GC cycle when dropped if `run_gc` is true.
// This is used to make sure we run a GC cycle after running a handler if requested, without needing to manually call it in every code path.
struct MaybeRunGcGuard<'a> {
    run_gc: bool,
    ctx: Ctx<'a>,
}

impl<'a> MaybeRunGcGuard<'a> {
    fn new(run_gc: bool, ctx: &Ctx<'a>) -> Self {
        Self {
            run_gc,
            ctx: ctx.clone(),
        }
    }
}

impl Drop for MaybeRunGcGuard<'_> {
    fn drop(&mut self) {
        if self.run_gc {
            // safety: we are in the same context
            self.ctx.run_gc();
        }
    }
}
