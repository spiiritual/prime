//! Whether this process may touch the PC it runs on: move or clip the real cursor, or reach the
//! Riot Client running here. It starts off and only Prime's `main` turns it on, so no test binary
//! can, whichever crate it tests.

use std::sync::atomic::{AtomicBool, Ordering};

static ALLOWED: AtomicBool = AtomicBool::new(false);

pub fn allow() {
    ALLOWED.store(true, Ordering::Relaxed);
}

pub fn allowed() -> bool {
    ALLOWED.load(Ordering::Relaxed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tests_may_not_touch_the_real_pc() {
        assert!(!allowed());
    }
}
