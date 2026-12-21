//! Stateful protocol fake implementing `EffectSink` for offline zero-quota verification.

use skeleton_kernel::MachineEffect;
use skeleton_ports::EffectSink;

/// In-memory recording sink with optional fault injection.
#[derive(Debug, Default)]
pub struct FakeSink {
    pub recorded: Vec<MachineEffect>,
    pub fail_after: Option<usize>,
}

impl FakeSink {
    /// Creates an unbounded recording sink.
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a sink that fails once `limit` effects have been recorded.
    pub fn failing_after(limit: usize) -> Self {
        Self {
            recorded: Vec::new(),
            fail_after: Some(limit),
        }
    }
}

impl EffectSink for FakeSink {
    fn record(&mut self, effect: MachineEffect) -> Result<(), String> {
        if let Some(limit) = self.fail_after
            && self.recorded.len() >= limit
        {
            return Err(format!("fake sink fault injected at index {limit}"));
        }
        self.recorded.push(effect);
        Ok(())
    }
}
