//! Which of any mouse's control events Musubi takes, for the systems whose hooks see one
//! event at a time. A press is taken when its control is bound; a release only when its
//! press was, so the system never sees half a click. The engine is told of the controls
//! held and bound, also when the bindings change under a held one.

use std::sync::atomic::{AtomicU16, Ordering};

pub struct Controls {
    bound: AtomicU16,
    /// The controls whose press was taken and whose release is still to come.
    held: AtomicU16,
}

impl Controls {
    pub const fn new() -> Self {
        Self {
            bound: AtomicU16::new(0),
            held: AtomicU16::new(0),
        }
    }

    pub fn bound(&self) -> u16 {
        self.bound.load(Ordering::Relaxed)
    }

    /// The controls whose release is still to be taken.
    #[cfg_attr(
        not(target_os = "linux"),
        allow(
            dead_code,
            reason = "Linux keeps a mouse held until those releases come"
        )
    )]
    pub fn held(&self) -> u16 {
        self.held.load(Ordering::Relaxed)
    }

    /// A press or release of `bit` (`Some`), or a wheel step (`None`), which reports a
    /// press and its release at once: the masks to report, or `None` to pass it on.
    pub fn event(&self, bit: u16, down: Option<bool>) -> Option<Vec<u16>> {
        let bound = self.bound();
        match down {
            Some(true) if bound & bit != 0 => {
                let held = self.held.fetch_or(bit, Ordering::Relaxed) | bit;
                Some(vec![held & bound])
            }
            Some(false) if self.held.load(Ordering::Relaxed) & bit != 0 => {
                let held = self.held.fetch_and(!bit, Ordering::Relaxed) & !bit;
                Some(vec![held & bound])
            }
            None if bound & bit != 0 => {
                let held = self.held.load(Ordering::Relaxed) & bound;
                Some(vec![held | bit, held])
            }
            _ => None,
        }
    }

    /// The device holding `bits` went away, so their releases never come: the mask to report
    /// when some were held.
    #[cfg_attr(
        not(target_os = "linux"),
        allow(dead_code, reason = "only Linux reads each mouse apart")
    )]
    pub fn gone(&self, bits: u16) -> Option<u16> {
        let before = self.held.fetch_and(!bits, Ordering::Relaxed);
        (before & bits != 0).then_some(before & !bits & self.bound())
    }

    /// New bindings: the mask to report when a held control's binding came or went.
    pub fn bind(&self, bound: u16) -> Option<u16> {
        let before = self.bound.swap(bound, Ordering::Relaxed);
        let held = self.held.load(Ordering::Relaxed);
        (held & before != held & bound).then_some(held & bound)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BACK: u16 = 1 << 1;
    const MIDDLE: u16 = 1 << 0;

    #[test]
    fn a_release_is_taken_only_when_its_press_was() {
        let controls = Controls::new();
        assert_eq!(controls.event(MIDDLE, Some(true)), None, "not bound yet");
        controls.bind(MIDDLE);
        assert_eq!(
            controls.event(MIDDLE, Some(false)),
            None,
            "the system saw the press, so it gets the release"
        );
        assert_eq!(controls.event(MIDDLE, Some(true)), Some(vec![MIDDLE]));
        controls.bind(0);
        assert_eq!(
            controls.event(MIDDLE, Some(false)),
            Some(vec![0]),
            "taken, though no longer bound"
        );
    }

    #[test]
    fn a_held_control_is_let_go_for_the_engine_when_its_binding_goes() {
        let controls = Controls::new();
        controls.bind(BACK);
        controls.event(BACK, Some(true));
        assert_eq!(controls.bind(MIDDLE), Some(0), "the engine lets go of Back");
        assert_eq!(controls.bind(MIDDLE), None, "nothing changed");
        assert_eq!(
            controls.bind(BACK | MIDDLE),
            Some(BACK),
            "held again for the engine"
        );
    }

    #[test]
    fn what_a_mouse_held_is_let_go_when_it_goes_away() {
        let controls = Controls::new();
        controls.bind(BACK | MIDDLE);
        controls.event(BACK, Some(true));
        controls.event(MIDDLE, Some(true));
        assert_eq!(controls.gone(BACK), Some(MIDDLE), "another mouse's stays");
        assert_eq!(controls.gone(BACK), None, "nothing more of it");
        assert_eq!(
            controls.event(BACK, Some(true)),
            Some(vec![BACK | MIDDLE]),
            "pressed again once it is back"
        );
    }

    #[test]
    fn a_step_is_a_press_and_a_release_at_once() {
        let controls = Controls::new();
        controls.bind(BACK | MIDDLE);
        controls.event(MIDDLE, Some(true));
        assert_eq!(
            controls.event(BACK, None),
            Some(vec![BACK | MIDDLE, MIDDLE])
        );
    }
}
