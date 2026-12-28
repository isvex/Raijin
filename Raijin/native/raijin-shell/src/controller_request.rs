#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Request {
    #[default]
    Idle,
    Pending(u64),
    Live(u64),
    Failed,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum FixtureFault {
    Immediate,
    Completion,
    NullCore,
    Downloads,
}

impl Request {
    pub fn begin(&mut self, token: u64) -> bool {
        if !matches!(self, Self::Idle | Self::Failed) {
            return false;
        }
        *self = Self::Pending(token);
        true
    }

    pub fn complete(&mut self, token: u64, success: bool) -> bool {
        if *self != Self::Pending(token) {
            return false;
        }
        *self = if success {
            Self::Live(token)
        } else {
            Self::Failed
        };
        true
    }

    pub fn live(self) -> Option<u64> {
        match self {
            Self::Live(token) => Some(token),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Request;

    #[test]
    fn rejected_requests_can_retry_and_ignore_late_or_duplicate_completions() {
        let mut request = Request::default();
        assert!(request.begin(1));
        assert!(!request.begin(2));
        assert!(request.complete(1, false)); // Immediate HRESULT failure.
        assert!(request.begin(2));
        assert!(!request.complete(1, true));
        assert!(request.complete(2, false)); // Failed or null asynchronous result.
        assert!(request.begin(3));
        assert!(request.complete(3, true));
        assert!(!request.complete(3, false));
        assert!(!request.begin(4));
        assert_eq!(request.live(), Some(3));
    }

    #[test]
    fn cancellation_invalidates_pending_and_live_generations() {
        let mut request = Request::default();
        assert!(request.begin(1));
        request = Request::Idle;
        assert!(!request.complete(1, true));
        assert!(request.begin(2));
        assert!(request.complete(2, true));
        request = Request::Failed;
        assert_eq!(request.live(), None);
        assert!(!request.complete(2, true));
    }
}
