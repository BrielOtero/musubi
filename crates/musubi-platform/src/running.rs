//! Keeps one copy of a thread running, and lets another start when it ended: macOS refuses an
//! event tap until Musubi is allowed, and the next try may succeed.

use std::sync::atomic::{AtomicBool, Ordering};

pub struct Running(AtomicBool);

/// Held by the thread for as long as it runs.
pub struct Turn(&'static Running);

impl Running {
    pub const fn new() -> Self {
        Self(AtomicBool::new(false))
    }

    /// `None` while another turn is held.
    pub fn begin(&'static self) -> Option<Turn> {
        (!self.0.swap(true, Ordering::AcqRel)).then_some(Turn(self))
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        self.0.0.store(false, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_at_a_time_and_again_once_it_ended() {
        static RUNNING: Running = Running::new();
        let first = RUNNING.begin();
        assert!(first.is_some());
        assert!(RUNNING.begin().is_none(), "running already");
        drop(first);
        assert!(RUNNING.begin().is_some(), "refused once, tried again");
    }
}
