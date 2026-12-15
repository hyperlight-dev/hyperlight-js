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
use hyperlight_guest_bin::libc;
use rquickjs::{Ctx, Function, Object};

const _: () = assert!(libc::RAND_MAX == 0x7fff_ffff);

/// Backs `Math.random` with libc `rand()`, which Hyperlight reseeds on every
/// snapshot restore. QuickJS's built-in generator keeps its state in the JS
/// context, so every restore of a snapshot would replay the same sequence.
#[rquickjs::function]
fn random() -> f64 {
    let (hi, lo) = unsafe { (libc::rand() as u64, libc::rand() as u64) };
    let bits = ((hi << 31) | lo) >> 9;
    bits as f64 / (1u64 << 53) as f64
}

pub fn setup(ctx: &Ctx<'_>) -> rquickjs::Result<()> {
    let math: Object = ctx.globals().get("Math")?;
    math.set(
        "random",
        Function::new(ctx.clone(), random)?.with_name("random")?,
    )?;
    Ok(())
}
