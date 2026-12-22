//! A switch for two things tests must not do on the PC they run on: touch the mouse (the cursor
//! calls, active-window lookups and raw mouse reader in `aim::raw_mouse`), and send requests to the
//! Riot Client's local API (`riot::local_client`). It starts off and only Prime's `main` turns it
//! on, so no test binary does either, whichever crate it tests.
//! Nothing else is gated: closing processes and the Riot Client's live login folder aren't.

use std::sync::atomic::{AtomicBool, Ordering};

static ALLOWED: AtomicBool = AtomicBool::new(false);

/// Tests must never call this: it can't be turned off again and applies to every test in the
/// process.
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
