//! Getting VALORANT running once Riot Client is open: waiting for it to be ready, asking it to
//! start the game, and saying what a launch is waiting for.
//!
//! `--launch-product` alone isn't enough: Riot can switch Riot Client's auto-start off from its
//! servers (its `autoLaunch.disabled` flag, on since at least 2026-11-22), and then Riot Client
//! stops at its Play button.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use riot::local_client::{InstallState, LaunchReadiness};

/// How long signing in may take before the player is asked to look at Riot Client.
const SIGN_IN_PATIENCE: Duration = Duration::from_secs(30);
/// How long Riot Client may sit on anything else before the player is asked to press Play.
const READY_PATIENCE: Duration = Duration::from_secs(20);
/// How long Riot Client gets to start the game by itself, when it says it will.
const AUTO_START_PATIENCE: Duration = Duration::from_secs(15);
/// How long the game may take to start after Riot Client accepted the request.
const START_PATIENCE: Duration = Duration::from_secs(45);

/// What a launch is waiting for.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum LaunchStage {
    #[default]
    Opening,
    SigningIn,
    Updating,
    Starting,
    /// The saved login didn't sign in by itself, or signed in someone else.
    NeedsSignIn,
    /// Riot Client is open but won't start the game for Prime.
    NeedsPlay,
}

/// The stage of a launch in flight, shared between the launch and the button that shows it.
#[derive(Clone, Debug, Default)]
pub struct LaunchProgress(Arc<Mutex<LaunchStage>>);

impl LaunchProgress {
    pub fn stage(&self) -> LaunchStage {
        *self.0.lock().unwrap_or_else(|error| error.into_inner())
    }

    pub fn set(&self, stage: LaunchStage) {
        *self.0.lock().unwrap_or_else(|error| error.into_inner()) = stage;
    }
}

/// What to do after a look at Riot Client.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Step {
    Wait(LaunchStage),
    /// Ask Riot Client to start the game. Given at most once.
    Ask,
}

/// Decides when to ask Riot Client for the game. It keeps no clock: `now` is the time since the
/// launch began.
pub(crate) struct GameStart {
    puuid: String,
    /// The stage Riot Client has been at, and since when.
    since: (Blocker, Duration),
    ready_looks: u8,
    asked: Option<Asked>,
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Asked {
    Waiting,
    Accepted(Duration),
    Refused,
}

/// What keeps Riot Client from being asked.
#[derive(Clone, Copy, Eq, PartialEq)]
enum Blocker {
    Closed,
    SignIn,
    Updating,
    NotReady,
    AutoStart,
    Nothing,
}

impl GameStart {
    pub(crate) fn new(puuid: &str) -> Self {
        Self {
            puuid: puuid.to_string(),
            since: (Blocker::Closed, Duration::ZERO),
            ready_looks: 0,
            asked: None,
        }
    }

    /// `riot_client` is `None` while its local API doesn't answer.
    pub(crate) fn next(
        &mut self,
        riot_client: Option<&LaunchReadiness>,
        game_running: bool,
        now: Duration,
    ) -> Step {
        if game_running {
            return Step::Wait(LaunchStage::Starting);
        }
        match self.asked {
            Some(Asked::Refused) => return Step::Wait(LaunchStage::NeedsPlay),
            Some(Asked::Accepted(at)) if now.saturating_sub(at) >= START_PATIENCE => {
                return Step::Wait(LaunchStage::NeedsPlay);
            }
            Some(_) => return Step::Wait(LaunchStage::Starting),
            None => {}
        }

        let blocker = self.blocker(riot_client);
        if self.since.0 != blocker {
            self.since = (blocker, now);
        }
        let waited = now.saturating_sub(self.since.1);
        let ready = match blocker {
            Blocker::Nothing => true,
            Blocker::AutoStart => waited >= AUTO_START_PATIENCE,
            _ => false,
        };
        // Riot Client can look ready for a moment while it still loads.
        self.ready_looks = if ready { self.ready_looks + 1 } else { 0 };
        if self.ready_looks >= 2 {
            self.asked = Some(Asked::Waiting);
            return Step::Ask;
        }

        Step::Wait(match blocker {
            Blocker::Closed => LaunchStage::Opening,
            Blocker::SignIn if waited >= SIGN_IN_PATIENCE => LaunchStage::NeedsSignIn,
            Blocker::SignIn => LaunchStage::SigningIn,
            Blocker::Updating => LaunchStage::Updating,
            Blocker::NotReady if waited >= READY_PATIENCE => LaunchStage::NeedsPlay,
            Blocker::NotReady | Blocker::AutoStart | Blocker::Nothing => LaunchStage::Starting,
        })
    }

    /// Records how Riot Client answered [`Step::Ask`].
    pub(crate) fn answered(&mut self, accepted: bool, now: Duration) {
        self.asked = Some(if accepted {
            Asked::Accepted(now)
        } else {
            Asked::Refused
        });
    }

    fn blocker(&self, riot_client: Option<&LaunchReadiness>) -> Blocker {
        let Some(riot_client) = riot_client else {
            return Blocker::Closed;
        };
        // Never start the game as anyone but the account this launch is for.
        let signed_in = riot_client
            .signed_in_puuid
            .as_deref()
            .is_some_and(|puuid| puuid.eq_ignore_ascii_case(&self.puuid));
        if !signed_in {
            Blocker::SignIn
        } else if riot_client.install == InstallState::Updating {
            Blocker::Updating
        } else if riot_client.install != InstallState::UpToDate || !riot_client.can_launch {
            Blocker::NotReady
        } else if riot_client.will_auto_start {
            Blocker::AutoStart
        } else {
            Blocker::Nothing
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PUUID: &str = "11111111-2222-3333-4444-555555555555";

    fn ready() -> LaunchReadiness {
        LaunchReadiness {
            signed_in_puuid: Some(PUUID.to_string()),
            install: InstallState::UpToDate,
            can_launch: true,
            will_auto_start: false,
        }
    }

    fn secs(seconds: u64) -> Duration {
        Duration::from_secs(seconds)
    }

    #[test]
    fn asks_once_after_two_ready_looks() {
        let mut start = GameStart::new(PUUID);
        assert_eq!(
            start.next(None, false, secs(0)),
            Step::Wait(LaunchStage::Opening)
        );
        assert_eq!(
            start.next(Some(&ready()), false, secs(1)),
            Step::Wait(LaunchStage::Starting)
        );
        assert_eq!(start.next(Some(&ready()), false, secs(2)), Step::Ask);
        assert_eq!(
            start.next(Some(&ready()), false, secs(3)),
            Step::Wait(LaunchStage::Starting)
        );
        start.answered(true, secs(4));
        assert_eq!(
            start.next(Some(&ready()), false, secs(5)),
            Step::Wait(LaunchStage::Starting)
        );
    }

    #[test]
    fn a_ready_look_that_goes_away_starts_the_count_again() {
        let mut start = GameStart::new(PUUID);
        let loading = LaunchReadiness {
            can_launch: false,
            ..ready()
        };
        start.next(Some(&ready()), false, secs(0));
        start.next(Some(&loading), false, secs(1));
        assert_ne!(start.next(Some(&ready()), false, secs(2)), Step::Ask);
        assert_eq!(start.next(Some(&ready()), false, secs(3)), Step::Ask);
    }

    #[test]
    fn never_asks_while_the_game_runs() {
        let mut start = GameStart::new(PUUID);
        for second in 0..5 {
            assert_eq!(
                start.next(Some(&ready()), true, secs(second)),
                Step::Wait(LaunchStage::Starting)
            );
        }
    }

    #[test]
    fn never_asks_as_another_account() {
        let mut start = GameStart::new(PUUID);
        let other = LaunchReadiness {
            signed_in_puuid: Some("someone-else".to_string()),
            ..ready()
        };
        assert_eq!(
            start.next(Some(&other), false, secs(0)),
            Step::Wait(LaunchStage::SigningIn)
        );
        assert_eq!(
            start.next(Some(&other), false, secs(30)),
            Step::Wait(LaunchStage::NeedsSignIn)
        );
    }

    #[test]
    fn a_login_that_does_not_sign_in_asks_the_player_and_still_recovers() {
        let mut start = GameStart::new(PUUID);
        let signed_out = LaunchReadiness {
            signed_in_puuid: None,
            ..ready()
        };
        assert_eq!(
            start.next(Some(&signed_out), false, secs(2)),
            Step::Wait(LaunchStage::SigningIn)
        );
        assert_eq!(
            start.next(Some(&signed_out), false, secs(32)),
            Step::Wait(LaunchStage::NeedsSignIn)
        );
        start.next(Some(&ready()), false, secs(60));
        assert_eq!(start.next(Some(&ready()), false, secs(61)), Step::Ask);
    }

    #[test]
    fn an_update_is_waited_out_however_long_it_takes() {
        let mut start = GameStart::new(PUUID);
        let updating = LaunchReadiness {
            install: InstallState::Updating,
            ..ready()
        };
        for second in [0, 60, 600] {
            assert_eq!(
                start.next(Some(&updating), false, secs(second)),
                Step::Wait(LaunchStage::Updating)
            );
        }
        start.next(Some(&ready()), false, secs(601));
        assert_eq!(start.next(Some(&ready()), false, secs(602)), Step::Ask);
    }

    #[test]
    fn an_update_riot_client_does_not_start_needs_the_player() {
        let mut start = GameStart::new(PUUID);
        let outdated = LaunchReadiness {
            install: InstallState::NeedsPlayer,
            ..ready()
        };
        start.next(Some(&outdated), false, secs(0));
        assert_eq!(
            start.next(Some(&outdated), false, secs(20)),
            Step::Wait(LaunchStage::NeedsPlay)
        );
    }

    #[test]
    fn riot_clients_own_auto_start_gets_time_first() {
        let mut start = GameStart::new(PUUID);
        let auto = LaunchReadiness {
            will_auto_start: true,
            ..ready()
        };
        for second in 0..15 {
            assert_eq!(
                start.next(Some(&auto), false, secs(second)),
                Step::Wait(LaunchStage::Starting)
            );
        }
        start.next(Some(&auto), false, secs(15));
        assert_eq!(start.next(Some(&auto), false, secs(16)), Step::Ask);
    }

    #[test]
    fn a_refusal_or_no_game_asks_for_play_and_never_asks_again() {
        for accepted in [false, true] {
            let mut start = GameStart::new(PUUID);
            start.next(Some(&ready()), false, secs(0));
            assert_eq!(start.next(Some(&ready()), false, secs(1)), Step::Ask);
            start.answered(accepted, secs(2));
            for second in 47..50 {
                assert_eq!(
                    start.next(Some(&ready()), false, secs(second)),
                    Step::Wait(LaunchStage::NeedsPlay)
                );
            }
        }
    }

    #[test]
    fn the_stage_is_shared() {
        let progress = LaunchProgress::default();
        let launch = progress.clone();
        launch.set(LaunchStage::Updating);
        assert_eq!(progress.stage(), LaunchStage::Updating);
    }
}
