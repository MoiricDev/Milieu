//! Composition root: the only crate that wires outer adapters into the application layer.

use skeleton_adapter_fake::FakeSink;
use skeleton_app::run_sequence;
use skeleton_kernel::{MachineEvent, MachineState};

fn main() {
    let events = [
        MachineEvent::Start,
        MachineEvent::Increment,
        MachineEvent::Increment,
        MachineEvent::Halt,
    ];
    let mut sink = FakeSink::new();
    match run_sequence(MachineState::Idle, &events, &mut sink) {
        Ok(final_state) => {
            println!("final={final_state:?} effects={}", sink.recorded.len());
        }
        Err(err) => {
            eprintln!("error: {err}");
            std::process::exit(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use skeleton_kernel::MachineEffect;

    #[test]
    fn composition_root_runs_with_fake_sink() {
        let events = [
            MachineEvent::Start,
            MachineEvent::Increment,
            MachineEvent::Halt,
        ];
        let mut sink = FakeSink::new();
        let final_state = run_sequence(MachineState::Idle, &events, &mut sink)
            .expect("fake sink should accept valid effects");
        assert_eq!(final_state, MachineState::Halted { count: 1 });
        assert_eq!(
            sink.recorded,
            vec![
                MachineEffect::RecordCount { count: 1 },
                MachineEffect::RecordCount { count: 1 },
            ]
        );
    }

    #[test]
    fn injected_fault_propagates_without_masking() {
        let events = [
            MachineEvent::Start,
            MachineEvent::Increment,
            MachineEvent::Halt,
        ];
        let mut sink = FakeSink::failing_after(1);
        let err = run_sequence(MachineState::Idle, &events, &mut sink)
            .expect_err("second effect should trigger injected fault");
        assert!(err.contains("index 1"));
    }
}
