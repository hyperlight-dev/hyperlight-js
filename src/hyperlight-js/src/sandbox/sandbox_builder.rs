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
#[cfg(any(kvm, mshv3, hvf))]
use std::time::Duration;

use hyperlight_common::virtq::{G2H_LOWER_SLOT_COUNT, G2H_LOWER_SLOT_SIZE};
use hyperlight_common::vmem::PAGE_SIZE;
use hyperlight_host::{
    is_hypervisor_present, new_error, HyperlightError, QueueConfig, Result,
    SandboxBuilder as HyperlightSandboxBuilder,
};
use rand::rngs::SysRng;
use rand::TryRng;

use super::host_fn::{
    host_function_dispatch, host_function_manifest, host_modules_by_name, HostFunctionModule,
};
use super::module_loader::{
    ExternalModuleLoader, LOAD_MODULE_HOST_FUNCTION, RESOLVE_MODULE_HOST_FUNCTION,
};
use super::proto_js_sandbox::{current_time_micros, ProtoJSSandbox};
use super::snapshot::{restore_target, Snapshot, SnapshotTarget};
use crate::HostPrintFn;

/// Builder source for a sandbox that starts the bundled JavaScript runtime.
#[derive(Debug, Default)]
pub struct NewSandbox;

/// Requested transport settings for one direction of a fresh sandbox.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TransportConfig {
    /// Full-size buffer capacity in bytes (default 16 KiB, clamped to `256..=u32::MAX`).
    pub buffer_size: usize,
    /// Total 4 KiB pages. `None` sizes the pool for the default message capacity;
    /// an explicit budget is raised if needed for callbacks and control traffic.
    pub pool_pages: Option<usize>,
}

impl Default for TransportConfig {
    fn default() -> Self {
        Self {
            buffer_size: DEFAULT_TRANSPORT_BUFFER_SIZE,
            pool_pages: None,
        }
    }
}

impl TransportConfig {
    fn effective_buffer_size(self) -> usize {
        self.buffer_size
            .clamp(G2H_LOWER_SLOT_SIZE, u32::MAX as usize)
    }
}

/// Configures a new JavaScript sandbox, or one restored from a [`Snapshot`].
///
/// [`SandboxBuilder::new`] builds a [`ProtoJSSandbox`].
/// [`SandboxBuilder::from_snapshot`] builds the sandbox type the snapshot captured.
/// A snapshot's memory layout overrides scratch and transport settings.
///
/// Transport getters report the effective sizes for a new sandbox, regardless
/// of the order in which the buffer sizes and pool budgets were set.
pub struct SandboxBuilder<S = NewSandbox> {
    source: S,
    #[cfg(target_os = "linux")]
    interrupt_offset: u8,
    #[cfg(any(kvm, mshv3, hvf))]
    interrupt_retry_delay: Duration,
    guest_scratch_size: usize,
    #[cfg(crashdump)]
    guest_core_dump: Option<bool>,
    #[cfg(gdb)]
    guest_debug_info: Option<hyperlight_host::sandbox::config::DebugInfo>,
    host_print_fn: Option<HostPrintFn>,
    input_transport: TransportConfig,
    output_transport: TransportConfig,
    host_function_modules: Vec<HostFunctionModule>,
    module_loader: Option<ExternalModuleLoader>,
}

/// The minimum scratch size for the JS runtime sandbox.
///
/// Scratch backs the guest heap and stack, transport queues and buffer pools,
/// page tables, exception handling, and copy-on-write pages. These allocations
/// share one budget; the configured size is not a JavaScript heap allowance.
/// Increase it for allocation-heavy handlers or larger transport pools.
const MIN_SCRATCH_SIZE: usize = 5 * 1024 * 1024;

/// Message capacity reserved in each direction when no pool budget is supplied.
const DEFAULT_TRANSPORT_MESSAGE_CAPACITY: usize = 16 * 1024;

/// Default capacity of each full-size transport buffer.
const DEFAULT_TRANSPORT_BUFFER_SIZE: usize = 16 * 1024;

const MAX_ENTROPY_BYTES: usize = 256;

fn host_get_entropy(length: i32) -> Result<Vec<u8>> {
    let length = usize::try_from(length)
        .ok()
        .filter(|&length| length <= MAX_ENTROPY_BYTES)
        .ok_or_else(|| new_error!("Invalid entropy length: {}", length))?;
    let mut bytes = vec![0; length];
    SysRng
        .try_fill_bytes(&mut bytes)
        .map_err(|error| new_error!("Host entropy failed: {}", error))?;
    Ok(bytes)
}

impl<S> SandboxBuilder<S> {
    fn with_source(source: S) -> Self {
        Self {
            source,
            #[cfg(target_os = "linux")]
            interrupt_offset: HyperlightSandboxBuilder::INTERRUPT_VCPU_SIGRTMIN_OFFSET,
            #[cfg(any(kvm, mshv3, hvf))]
            interrupt_retry_delay: HyperlightSandboxBuilder::DEFAULT_INTERRUPT_RETRY_DELAY,
            guest_scratch_size: MIN_SCRATCH_SIZE,
            #[cfg(crashdump)]
            guest_core_dump: None,
            #[cfg(gdb)]
            guest_debug_info: None,
            host_print_fn: None,
            input_transport: TransportConfig::default(),
            output_transport: TransportConfig::default(),
            host_function_modules: Vec::new(),
            module_loader: None,
        }
    }

    /// Supply the host-function modules for this sandbox.
    ///
    /// Each module moves into the builder, so one module cannot be supplied to
    /// two builders. Build fresh modules for each sandbox, for example with a
    /// function that returns them. Capturing an [`std::sync::Arc`] or static
    /// mutable state in a callback shares that state between sandboxes.
    ///
    /// ```compile_fail
    /// use hyperlight_js::{HostFunctionModule, SandboxBuilder};
    ///
    /// let module = HostFunctionModule::new("host:example");
    /// let _first = SandboxBuilder::new().with_host_function_modules([module]);
    /// let _second = SandboxBuilder::new().with_host_function_modules([module]);
    /// ```
    pub fn with_host_function_modules(
        mut self,
        modules: impl IntoIterator<Item = HostFunctionModule>,
    ) -> Self {
        self.host_function_modules.extend(modules);
        self
    }

    /// Install an external JavaScript module loader for fresh or restored sandboxes.
    pub fn with_module_loader<Fs: crate::resolver::FileSystem + Clone + 'static>(
        mut self,
        file_system: Fs,
    ) -> Self {
        self.module_loader = Some(ExternalModuleLoader::new(file_system));
        self
    }

    /// Set the host print function
    pub fn with_host_print_fn(mut self, host_print_fn: HostPrintFn) -> Self {
        self.host_print_fn = Some(host_print_fn);
        self
    }

    /// Sets the offset from `SIGRTMIN` to determine the real-time signal used for
    /// interrupting the VCPU thread.
    ///
    /// The final signal number is computed as `SIGRTMIN + offset`, and it must fall within
    /// the valid range of real-time signals supported by the host system.
    ///
    /// Returns Ok(()) if the offset is valid, or an error if it exceeds the maximum real-time signal number.
    #[cfg(target_os = "linux")]
    pub fn set_interrupt_vcpu_sigrtmin_offset(&mut self, offset: u8) -> Result<()> {
        if libc::SIGRTMIN() + i32::from(offset) > libc::SIGRTMAX() {
            return Err(new_error!(
                "Invalid SIGRTMIN offset: {}. It exceeds the maximum real-time signal number.",
                offset
            ));
        }
        self.interrupt_offset = offset;
        Ok(())
    }

    /// Sets the interrupt retry delay
    /// This controls the delay between sending signals to the VCPU thread to interrupt it.
    ///
    /// Only available for the hypervisor backends that use retrying interrupts
    /// (KVM and MSHV on Linux, Hypervisor.framework on macOS).
    #[cfg(any(kvm, mshv3, hvf))]
    pub fn with_interrupt_retry_delay(mut self, delay: Duration) -> Self {
        self.interrupt_retry_delay = delay;
        self
    }

    /// Replace the requested host-to-guest settings. See [`Self::input_transport`]
    /// for the effective values.
    pub fn with_input_transport(mut self, config: TransportConfig) -> Self {
        self.input_transport = config;
        self
    }

    /// Replace the requested guest-to-host settings. See [`Self::output_transport`]
    /// for the effective values.
    pub fn with_output_transport(mut self, config: TransportConfig) -> Self {
        self.output_transport = config;
        self
    }

    /// Set the total guest-to-host buffer pool size in 4 KiB pages.
    ///
    /// One page is split into small buffers. The rest must fit at least two
    /// transport buffers, so a host callback's request and reply can coexist.
    /// Smaller budgets are raised to this minimum: nine pages with the default
    /// 16 KiB transport buffers.
    pub fn with_output_transport_pool_pages(mut self, pages: usize) -> Self {
        self.output_transport.pool_pages = Some(pages);

        self
    }

    /// Set the total host-to-guest buffer pool size in 4 KiB pages.
    ///
    /// Must fit at least two transport buffers: one for data and one spare for
    /// control traffic. Smaller budgets are raised to this minimum: eight pages
    /// with the default 16 KiB transport buffers.
    pub fn with_input_transport_pool_pages(mut self, pages: usize) -> Self {
        self.input_transport.pool_pages = Some(pages);

        self
    }

    /// Set each large guest-to-host transport buffer's capacity in bytes.
    ///
    /// Defaults to 16 KiB; Hyperlight clamps sizes to `256..=u32::MAX`.
    /// The fixed 256-byte small-buffer tier is unaffected. Messages larger
    /// than one buffer, including framing, are split across buffers.
    ///
    /// Pool and descriptor sizing is deferred to configuration resolution,
    /// preserving explicit page budgets or the default message capacity.
    pub fn with_output_transport_buffer_size(mut self, size: usize) -> Self {
        self.output_transport.buffer_size = size;

        self
    }

    /// Set each host-to-guest transport buffer's capacity in bytes.
    ///
    /// Defaults to 16 KiB; Hyperlight clamps sizes to `256..=u32::MAX`.
    /// Messages larger than one buffer, including framing, are split across buffers.
    ///
    /// Pool and descriptor sizing is deferred to configuration resolution,
    /// preserving explicit page budgets or the default message capacity.
    pub fn with_input_transport_buffer_size(mut self, size: usize) -> Self {
        self.input_transport.buffer_size = size;

        self
    }

    /// Set the guest scratch size in bytes.
    /// Scratch backs the heap, stack, transport pools, page tables, and
    /// copy-on-write pages. Increase it for large objects, deep recursion,
    /// or larger transport pools. Exhaustion aborts the guest with `MallocFailed`
    /// and poisons the sandbox; restore a snapshot before reusing it.
    ///
    /// Defaults to 5 MiB. Smaller values are raised to this minimum.
    pub fn with_guest_scratch_size(mut self, guest_scratch_size: usize) -> Self {
        self.guest_scratch_size = guest_scratch_size.max(MIN_SCRATCH_SIZE);
        self
    }

    /// Enable or disable crashdump generation for the sandbox
    /// When enabled, core dumps will be generated when the guest crashes
    /// This requires the `crashdump` feature to be enabled
    #[cfg(crashdump)]
    pub fn with_crashdump_enabled(mut self, enabled: bool) -> Self {
        self.guest_core_dump = Some(enabled);
        self
    }

    /// Enable debugging for the guest runtime
    /// This will allow the guest runtime to be natively debugged using GDB or
    /// other debugging tools
    ///
    /// # Example:
    /// ```rust
    /// use hyperlight_js::SandboxBuilder;
    /// let sandbox = SandboxBuilder::new()
    ///    .with_debugging_enabled(8080) // Enable debugging on port 8080
    ///    .build()
    ///    .expect("Failed to build sandbox");
    /// ```
    /// # Note:
    /// This method is only available when the `gdb` feature is enabled, the
    /// code is compiled in debug mode, and the target architecture is x86_64.
    /// hyperlight-host only implements the gdb debug stub on x86_64.
    #[cfg(gdb)]
    pub fn with_debugging_enabled(mut self, port: u16) -> Self {
        let debug_info = hyperlight_host::sandbox::config::DebugInfo { port };
        self.guest_debug_info = Some(debug_info);
        self
    }

    /// Effective host-to-guest settings for a new sandbox, including the control spare.
    pub fn input_transport(&self) -> QueueConfig {
        let buffer_size = self.input_transport.effective_buffer_size();
        let pool_pages = match self.input_transport.pool_pages {
            Some(pages) => pages.max(Self::pages_for_buffers(2, buffer_size)),
            None => Self::pages_for_buffers(
                DEFAULT_TRANSPORT_MESSAGE_CAPACITY.div_ceil(buffer_size) + 1,
                buffer_size,
            ),
        };
        let buffers = pool_pages.saturating_mul(PAGE_SIZE) / buffer_size;
        QueueConfig {
            buffer_size,
            pool_pages,
            queue_size: Self::descriptor_count(buffers, QueueConfig::DEFAULT_HOST_TO_GUEST),
        }
    }

    /// Effective guest-to-host settings for a new sandbox, including the small-buffer page.
    pub fn output_transport(&self) -> QueueConfig {
        let buffer_size = self.output_transport.effective_buffer_size();
        let pool_pages = match self.output_transport.pool_pages {
            Some(pages) => pages.max(1 + Self::pages_for_buffers(2, buffer_size)),
            None => {
                1 + Self::pages_for_buffers(
                    2 * DEFAULT_TRANSPORT_MESSAGE_CAPACITY.div_ceil(buffer_size),
                    buffer_size,
                )
            }
        };
        let buffers =
            (pool_pages - 1).saturating_mul(PAGE_SIZE) / buffer_size + G2H_LOWER_SLOT_COUNT;
        QueueConfig {
            buffer_size,
            pool_pages,
            queue_size: Self::descriptor_count(buffers, QueueConfig::DEFAULT_GUEST_TO_HOST),
        }
    }

    fn descriptor_count(buffers: usize, defaults: QueueConfig) -> usize {
        // Hyperlight virtqueues use a power-of-two size capped at 32768 descriptors.
        buffers
            .clamp(defaults.queue_size, 32768)
            .next_power_of_two()
    }

    /// Rounds the combined buffer storage up to pages, saturating on overflow.
    fn pages_for_buffers(count: usize, buffer_size: usize) -> usize {
        count.saturating_mul(buffer_size).div_ceil(PAGE_SIZE)
    }
}

impl SandboxBuilder<NewSandbox> {
    /// Create a builder for a new sandbox.
    pub fn new() -> Self {
        Self::with_source(NewSandbox)
    }

    /// Prepare a fresh sandbox. Guest construction and startup happen in
    /// [`ProtoJSSandbox::load_runtime`], which reports any errors from those steps.
    pub fn build(self) -> Result<ProtoJSSandbox> {
        if !is_hypervisor_present() {
            return Err(HyperlightError::NoHypervisorFound());
        }

        let builder = self.apply_runtime_config(HyperlightSandboxBuilder::from_bytes(
            super::JSRUNTIME.to_vec(),
        ))?;
        let mut builder = builder
            .host_to_guest_queue(self.input_transport())
            .guest_to_host_queue(self.output_transport())
            .scratch_size(self.guest_scratch_size)
            .host_function("CurrentTimeMicros", current_time_micros);
        if let Some(host_print_fn) = self.host_print_fn {
            builder = builder.host_print(host_print_fn);
        }
        if let Some(module_loader) = self.module_loader {
            builder = module_loader.apply(builder);
        }
        let host_modules = host_modules_by_name(self.host_function_modules)?;
        Ok(ProtoJSSandbox::new(builder, host_modules))
    }
}

impl<T: SnapshotTarget> SandboxBuilder<Snapshot<T>> {
    /// Create a builder that restores `snapshot`.
    ///
    /// The snapshot's memory layout overrides scratch and transport
    /// settings. Supply every host function and module loader the snapshot uses.
    /// Host functions the snapshot does not record are registered in the guest,
    /// which costs one guest call and a copy of guest state. A `JSSandbox` pays
    /// this in `build()`, and a `LoadedJSSandbox` in `unload()`.
    pub fn from_snapshot(snapshot: Snapshot<T>) -> Self {
        Self::with_source(snapshot)
    }

    /// Restore the snapshot.
    ///
    /// Checks host-function requirements before running the guest.
    pub fn build(self) -> Result<T> {
        if !is_hypervisor_present() {
            return Err(HyperlightError::NoHypervisorFound());
        }
        let mut builder = self
            .apply_runtime_config(HyperlightSandboxBuilder::from_snapshot(self.source.inner()))?;
        let snapshot = self.source;
        let host_modules = host_modules_by_name(self.host_function_modules)?;
        let available_host_functions = host_function_manifest(&host_modules);
        snapshot
            .metadata()
            .validate_host_functions(&available_host_functions)?;

        if let Some(host_print_fn) = self.host_print_fn {
            builder = builder.host_print(host_print_fn);
        }
        builder = builder
            .host_function("CurrentTimeMicros", current_time_micros)
            .host_function("CallHostJsFunction", host_function_dispatch(host_modules));
        if let Some(module_loader) = self.module_loader {
            builder = module_loader.apply(builder);
        }

        let sandbox = builder.build().map_err(|error| match &error {
            HyperlightError::SnapshotHostFunctionMismatch { missing, .. }
                if missing.iter().any(|name| {
                    name == RESOLVE_MODULE_HOST_FUNCTION || name == LOAD_MODULE_HOST_FUNCTION
                }) =>
            {
                new_error!(
                    "Snapshot requires a module loader; call with_module_loader() on SandboxBuilder ({})",
                    error
                )
            }
            _ => error,
        })?;
        restore_target(sandbox, &snapshot, available_host_functions)
    }
}

impl<S> SandboxBuilder<S> {
    /// Apply settings that the snapshot layout does not fix.
    fn apply_runtime_config(
        &self,
        builder: HyperlightSandboxBuilder,
    ) -> Result<HyperlightSandboxBuilder> {
        let builder = builder.host_function("HostGetEntropy", host_get_entropy);
        #[cfg(target_os = "linux")]
        let builder = builder.interrupt_vcpu_sigrtmin_offset(self.interrupt_offset)?;
        #[cfg(any(kvm, mshv3, hvf))]
        let builder = builder.interrupt_retry_delay(self.interrupt_retry_delay);
        #[cfg(crashdump)]
        let builder = match self.guest_core_dump {
            Some(enabled) => builder.guest_core_dump(enabled),
            None => builder,
        };
        #[cfg(gdb)]
        let builder = match self.guest_debug_info {
            Some(debug_info) => builder.guest_debug_info(debug_info),
            None => builder,
        };
        Ok(builder)
    }
}

impl Default for SandboxBuilder<NewSandbox> {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_entropy_validates_lengths() {
        for length in [0, 1, 255, 256] {
            assert_eq!(host_get_entropy(length).unwrap().len(), length as usize);
        }
        for length in [-1, 257, i32::MAX] {
            assert!(host_get_entropy(length).is_err());
        }
    }

    #[test]
    fn transport_pool_budgets_follow_clamped_buffer_sizes() {
        let builder = SandboxBuilder::new()
            .with_output_transport_pool_pages(1)
            .with_input_transport_pool_pages(100)
            .with_input_transport(TransportConfig {
                buffer_size: 0,
                pool_pages: None,
            })
            .with_output_transport_buffer_size(32 * 1024);
        assert_eq!(builder.input_transport().buffer_size, 256);
        assert_eq!(builder.input_transport().pool_pages, 5);
        assert_eq!(builder.output_transport().pool_pages, 17);
    }

    #[test]
    fn explicit_output_budget_is_preserved_when_resizing_buffers() {
        let builder = SandboxBuilder::new()
            .with_output_transport(TransportConfig {
                pool_pages: Some(81),
                ..Default::default()
            })
            .with_output_transport_buffer_size(256);
        let output = builder.output_transport();
        assert_eq!(output.pool_pages, 81);
        assert_eq!(output.queue_size, 2048);
        assert_eq!(
            builder
                .with_output_transport_pool_pages(usize::MAX)
                .output_transport()
                .queue_size,
            32768
        );
    }

    #[cfg(any(kvm, mshv3))]
    #[test]
    fn runtime_config_reaches_hyperlight_builder() {
        let mut builder =
            SandboxBuilder::new().with_interrupt_retry_delay(Duration::from_millis(7));
        builder.set_interrupt_vcpu_sigrtmin_offset(3).unwrap();

        let hyperlight = builder
            .apply_runtime_config(HyperlightSandboxBuilder::from_bytes(Vec::new()))
            .unwrap();

        assert_eq!(hyperlight.get_interrupt_vcpu_sigrtmin_offset(), 3);
        assert_eq!(
            hyperlight.get_interrupt_retry_delay(),
            Duration::from_millis(7)
        );
    }
}
