use std::sync::Arc;

use parking_lot::RwLock;
use tokio::sync::broadcast;
use wrone_foundation::contracts::{CoreEvent, PipelineState};
use wrone_foundation::{Result, WroneError};

/// Thread-safe state holder that emits every successful transition.
#[derive(Clone)]
pub struct StateMachine {
    state: Arc<RwLock<PipelineState>>,
    events: broadcast::Sender<CoreEvent>,
}

impl StateMachine {
    pub fn new() -> Self {
        let (events, _) = broadcast::channel(64);
        Self {
            state: Arc::new(RwLock::new(PipelineState::Idle)),
            events,
        }
    }

    pub fn current(&self) -> PipelineState {
        *self.state.read()
    }

    pub fn subscribe(&self) -> broadcast::Receiver<CoreEvent> {
        self.events.subscribe()
    }

    pub fn transition(&self, next: PipelineState) -> Result<()> {
        let current = self.current();
        if !current.can_transition_to(next) {
            return Err(WroneError::Other(format!(
                "illegal pipeline transition: {current:?} -> {next:?}"
            )));
        }
        *self.state.write() = next;
        let _ = self.events.send(CoreEvent::StateChanged { state: next });
        Ok(())
    }

    pub fn reset(&self) {
        *self.state.write() = PipelineState::Idle;
        let _ = self.events.send(CoreEvent::StateChanged {
            state: PipelineState::Idle,
        });
    }

    pub fn emit(&self, event: CoreEvent) {
        let _ = self.events.send(event);
    }
}

impl Default for StateMachine {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allows_valid_transitions_and_rejects_invalid() {
        let machine = StateMachine::new();
        machine.transition(PipelineState::Listening).unwrap();
        machine.transition(PipelineState::Finalizing).unwrap();
        machine.transition(PipelineState::Rewriting).unwrap();
        machine.transition(PipelineState::Committing).unwrap();
        machine.transition(PipelineState::Idle).unwrap();
        assert_eq!(machine.current(), PipelineState::Idle);
        assert!(machine.transition(PipelineState::Rewriting).is_err());
    }

    #[test]
    fn emits_state_events() {
        let machine = StateMachine::new();
        let mut rx = machine.subscribe();
        machine.transition(PipelineState::Listening).unwrap();
        let event = rx.try_recv().unwrap();
        assert!(matches!(
            event,
            CoreEvent::StateChanged {
                state: PipelineState::Listening
            }
        ));
    }
}
