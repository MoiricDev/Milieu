#![no_std]
#![forbid(unsafe_code)]

//! Single-operation port contracts depending only on `skeleton-kernel`.

extern crate alloc;

use alloc::string::String;
use skeleton_kernel::MachineEffect;

/// Sink port accepting one bounded effect per call.
pub trait EffectSink {
    /// Records one declarative effect. Adapters must not hide unbounded retries.
    fn record(&mut self, effect: MachineEffect) -> Result<(), String>;
}
