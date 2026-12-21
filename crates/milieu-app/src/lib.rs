#![no_std]
#![forbid(unsafe_code)]

//! Pure Sans-I/O application orchestration over `milieu-kernel` and `milieu-ports`.

extern crate alloc;

use alloc::string::String;
use milieu_kernel::{MachineEffect, MachineEvent, MachineState, step_machine};
use milieu_ports::EffectSink;

/// Runs a fixed sequence of events through the kernel and forwards emitted effects to `sink`.
pub fn run_sequence<S: EffectSink>(
    initial: MachineState,
    events: &[MachineEvent],
    sink: &mut S,
) -> Result<MachineState, String> {
    let mut state = initial;
    for &event in events {
        let (next, effect) = step_machine(state, event);
        state = next;
        if effect != MachineEffect::None {
            sink.record(effect)?;
        }
    }
    Ok(state)
}
