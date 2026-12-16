use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ServiceState {
    Unprepared,
    Preparing,
    Starting,
    LoadingModel,
    Available,
    Stopping,
    Stopped,
    Unavailable,
}

impl ServiceState {
    pub fn is_running(self) -> bool {
        matches!(self, ServiceState::Available | ServiceState::LoadingModel)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            ServiceState::Unprepared => "unprepared",
            ServiceState::Preparing => "preparing",
            ServiceState::Starting => "starting",
            ServiceState::LoadingModel => "loading_model",
            ServiceState::Available => "available",
            ServiceState::Stopping => "stopping",
            ServiceState::Stopped => "stopped",
            ServiceState::Unavailable => "unavailable",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServiceEvent {
    StartRequested,
    GatewayReady,
    ModelLoaded,
    StartFailed,
    StopRequested,
    Stopped,
    Crash,
    Reset,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum TransitionError {
    #[error("event {event:?} is not valid in state {state:?}")]
    Invalid { state: ServiceState, event: ServiceEvent },
}

pub fn transition(state: ServiceState, event: ServiceEvent) -> Result<ServiceState, TransitionError> {
    use ServiceEvent as E;
    use ServiceState as S;
    let next = match (state, event) {
        (S::Stopped | S::Unavailable | S::Unprepared, E::StartRequested) => S::Preparing,
        (S::Preparing, E::GatewayReady) => S::LoadingModel,
        (S::Preparing | S::LoadingModel, E::StartFailed) => S::Unavailable,
        (S::LoadingModel, E::ModelLoaded) => S::Available,
        (S::Available | S::Preparing | S::LoadingModel | S::Unavailable, E::StopRequested) => S::Stopping,
        (S::Stopping, E::Stopped) => S::Stopped,
        (S::Available | S::LoadingModel | S::Preparing, E::Crash) => S::Unavailable,
        (S::Stopping | S::Unavailable | S::Stopped, E::Reset) => S::Stopped,
        _ => {
            return Err(TransitionError::Invalid { state, event });
        }
    };
    Ok(next)
}

#[derive(Debug, Clone, Default)]
pub struct ServiceMachine {
    state: Option<ServiceState>,
}

impl ServiceMachine {
    pub fn new() -> Self {
        Self { state: None }
    }

    pub fn state(&self) -> ServiceState {
        self.state.unwrap_or(ServiceState::Unprepared)
    }

    pub fn apply(&mut self, event: ServiceEvent) -> Result<ServiceState, TransitionError> {
        let next = transition(self.state(), event)?;
        self.state = Some(next);
        Ok(next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_is_unprepared() {
        let m = ServiceMachine::new();
        assert_eq!(m.state(), ServiceState::Unprepared);
    }

    #[test]
    fn happy_path_start_and_stop() {
        let mut m = ServiceMachine::new();
        assert_eq!(m.apply(ServiceEvent::StartRequested).unwrap(), ServiceState::Preparing);
        assert_eq!(m.apply(ServiceEvent::GatewayReady).unwrap(), ServiceState::LoadingModel);
        assert_eq!(m.apply(ServiceEvent::ModelLoaded).unwrap(), ServiceState::Available);
        assert_eq!(m.apply(ServiceEvent::StopRequested).unwrap(), ServiceState::Stopping);
        assert_eq!(m.apply(ServiceEvent::Stopped).unwrap(), ServiceState::Stopped);
    }

    #[test]
    fn start_failure_goes_unavailable_and_can_retry() {
        let mut m = ServiceMachine::new();
        m.apply(ServiceEvent::StartRequested).unwrap();
        assert_eq!(m.apply(ServiceEvent::StartFailed).unwrap(), ServiceState::Unavailable);
        assert_eq!(m.apply(ServiceEvent::StartRequested).unwrap(), ServiceState::Preparing);
    }

    #[test]
    fn crash_while_running_is_unavailable() {
        let mut m = ServiceMachine::new();
        m.apply(ServiceEvent::StartRequested).unwrap();
        m.apply(ServiceEvent::GatewayReady).unwrap();
        m.apply(ServiceEvent::ModelLoaded).unwrap();
        assert_eq!(m.apply(ServiceEvent::Crash).unwrap(), ServiceState::Unavailable);
    }

    #[test]
    fn invalid_transition_is_rejected() {
        let mut m = ServiceMachine::new();
        assert!(m.apply(ServiceEvent::ModelLoaded).is_err());
        assert!(m.apply(ServiceEvent::StopRequested).is_err());
        m.apply(ServiceEvent::StartRequested).unwrap();
        assert!(m.apply(ServiceEvent::StartRequested).is_err());
    }

    #[test]
    fn stopped_is_not_running() {
        assert!(!ServiceState::Stopped.is_running());
        assert!(!ServiceState::Unavailable.is_running());
        assert!(ServiceState::Available.is_running());
    }
}
