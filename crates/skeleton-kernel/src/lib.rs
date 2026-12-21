#![no_std]
#![forbid(unsafe_code)]

//! Pure Sans-I/O state machine example owned by `skeleton-kernel`.
//! Replace with your repository's domain kernel after `cargo xtask rename`.

extern crate alloc;

/// Finite states of the example bounded counter machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MachineState {
    Idle,
    Active { count: u32 },
    Halted { count: u32 },
}

/// Deterministic input events accepted by [`step_machine`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MachineEvent {
    Start,
    Increment,
    Halt,
}

/// Declarative effect descriptor returned for outer adapters to execute.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MachineEffect {
    None,
    RecordCount { count: u32 },
}

/// Pure transition function with explicit overflow bounds and zero ambient I/O.
pub fn step_machine(state: MachineState, event: MachineEvent) -> (MachineState, MachineEffect) {
    match (state, event) {
        (MachineState::Idle, MachineEvent::Start) => {
            (MachineState::Active { count: 0 }, MachineEffect::None)
        }
        (MachineState::Active { count }, MachineEvent::Increment) => {
            let next = count.saturating_add(1);
            (
                MachineState::Active { count: next },
                MachineEffect::RecordCount { count: next },
            )
        }
        (MachineState::Active { count }, MachineEvent::Halt) => (
            MachineState::Halted { count },
            MachineEffect::RecordCount { count },
        ),
        (other, _) => (other, MachineEffect::None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn start_increment_halt_sequence() {
        let (s, e) = step_machine(MachineState::Idle, MachineEvent::Start);
        assert_eq!(s, MachineState::Active { count: 0 });
        assert_eq!(e, MachineEffect::None);

        let (s, e) = step_machine(s, MachineEvent::Increment);
        assert_eq!(s, MachineState::Active { count: 1 });
        assert_eq!(e, MachineEffect::RecordCount { count: 1 });

        let (s, e) = step_machine(s, MachineEvent::Halt);
        assert_eq!(s, MachineState::Halted { count: 1 });
        assert_eq!(e, MachineEffect::RecordCount { count: 1 });

        // Halted is absorbing.
        let (s2, e2) = step_machine(s, MachineEvent::Increment);
        assert_eq!(s2, s);
        assert_eq!(e2, MachineEffect::None);
    }

    #[test]
    fn increment_saturates_at_u32_max() {
        let (s, e) = step_machine(
            MachineState::Active { count: u32::MAX },
            MachineEvent::Increment,
        );
        assert_eq!(s, MachineState::Active { count: u32::MAX });
        assert_eq!(e, MachineEffect::RecordCount { count: u32::MAX });
    }
}
