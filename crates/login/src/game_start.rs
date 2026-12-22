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
/// How long Riot Client gets to start the game by itself, when it may.
const AUTO_START_PATIENCE: Duration = Duration::from_secs(30);
/// How long the game may take to start after Riot Client accepted the request.
const START_PATIENCE: Duration = Duration::from_secs(45);
/// How long Riot Client may be gone, once it was open, before the launch ends.
const CLOSED_LIMIT: Duration = Duration::from_secs(60);
/// How long a launch may take. It starts over when the game is asked for or starts running.
const LAUNCH_LIMIT: Duration = Duration::from_secs(300);
/// The same once VALORANT has been updating, counted from the update's last progress.
const UPDATE_LIMIT: Duration = Duration::from_secs(600);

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
        let mut current = self.0.lock().unwrap_or_else(|error| error.into_inner());
        if *current != stage {
            log::info!("launch stage: {stage:?}");
            *current = stage;
        }
    }
}

/// What to do after a look at Riot Client.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Step {
    Wait(LaunchStage),
    /// Save the login Riot Client renewed while signing in, then look again.
    SaveLogin,
    /// Ask Riot Client to start the game. Given at most once.
    Ask,
    /// End the launch, and why.
    GiveUp(&'static str),
}

/// Decides when to ask Riot Client for the game, and when to stop waiting. It keeps no clock:
/// `now` is the time since the launch began.
pub(crate) struct GameStart {
    puuid: String,
    /// What Riot Client has been held up by, and since when.
    since: (Blocker, Duration),
    /// When the time a launch may take last started over.
    limit_from: Duration,
    /// The update's progress when last seen, empty before one and once the game is asked for.
    update_progress: String,
    /// Since when nothing but its own auto-start has held Riot Client up.
    ready_since: Option<Duration>,
    /// Whether Riot Client may be starting the game by itself. Once true it stays so, since a
    /// failed look can come between that start and the game running.
    may_auto_start: bool,
    /// What it said about that at the last look.
    said_auto_start: bool,
    opened: bool,
    login_saved: bool,
    game_running: bool,
    /// The game ran since Riot Client opened, so it isn't one this launch closed.
    game_seen: bool,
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
            limit_from: Duration::ZERO,
            update_progress: String::new(),
            ready_since: None,
            may_auto_start: false,
            said_auto_start: false,
            opened: false,
            login_saved: false,
            game_running: false,
            game_seen: false,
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
        self.opened |= riot_client.is_some();
        self.game_seen |= game_running && self.opened;
        if game_running && !self.game_running {
            self.limit_from = now;
        }
        self.game_running = game_running;
        let blocker = self.blocker(riot_client, now);
        if self.since.0 != blocker {
            self.since = (blocker, now);
        }
        let waited = now.saturating_sub(self.since.1);
        if let Some(riot_client) = riot_client
            && blocker == Blocker::Updating
            && self.update_progress != riot_client.update_progress
        {
            self.update_progress = riot_client.update_progress.clone();
            self.limit_from = now;
        }

        if game_running {
            return if self.over_limit(now) {
                Step::GiveUp("VALORANT is running, but its window didn't show")
            } else {
                Step::Wait(LaunchStage::Starting)
            };
        }
        if blocker == Blocker::Closed && self.opened && waited >= CLOSED_LIMIT {
            return Step::GiveUp("Riot Client closed before VALORANT opened");
        }

        let stage = match self.asked {
            Some(Asked::Refused) => LaunchStage::NeedsPlay,
            Some(Asked::Accepted(at)) if now.saturating_sub(at) >= START_PATIENCE => {
                LaunchStage::NeedsPlay
            }
            Some(_) => LaunchStage::Starting,
            // It started without Prime's request and is gone again, so it was closed or crashed.
            // Starting it once more is the player's call.
            None if self.game_seen => LaunchStage::NeedsPlay,
            None => match blocker {
                // Riot Client can look ready for a moment while it still loads, so it's asked at
                // the second look in a row, with the login saved in between.
                Blocker::Nothing if self.login_saved => {
                    self.asked = Some(Asked::Waiting);
                    self.limit_from = now;
                    self.update_progress.clear();
                    return Step::Ask;
                }
                Blocker::Nothing => {
                    self.login_saved = true;
                    return Step::SaveLogin;
                }
                Blocker::Closed => LaunchStage::Opening,
                Blocker::SignIn if waited >= SIGN_IN_PATIENCE => LaunchStage::NeedsSignIn,
                Blocker::SignIn => LaunchStage::SigningIn,
                Blocker::Updating => LaunchStage::Updating,
                Blocker::NotReady if waited >= READY_PATIENCE => LaunchStage::NeedsPlay,
                Blocker::NotReady | Blocker::AutoStart => LaunchStage::Starting,
            },
        };
        self.login_saved = false;

        if self.over_limit(now) {
            return Step::GiveUp(match stage {
                LaunchStage::Opening => "Riot Client didn't open",
                LaunchStage::Updating => {
                    "VALORANT's update stopped moving; look at it in Riot Client"
                }
                LaunchStage::SigningIn | LaunchStage::NeedsSignIn => {
                    "Riot Client didn't sign in to this account. Sign in there, or re-capture its login"
                }
                _ => "VALORANT didn't open. Press Play in Riot Client, or launch again",
            });
        }
        Step::Wait(stage)
    }

    /// Records how Riot Client answered [`Step::Ask`].
    pub(crate) fn answered(&mut self, accepted: bool, now: Duration) {
        self.limit_from = now;
        self.asked = Some(if accepted {
            Asked::Accepted(now)
        } else {
            Asked::Refused
        });
    }

    fn over_limit(&self, now: Duration) -> bool {
        let limit = if self.update_progress.is_empty() {
            LAUNCH_LIMIT
        } else {
            UPDATE_LIMIT
        };
        now.saturating_sub(self.limit_from) >= limit
    }

    fn blocker(&mut self, riot_client: Option<&LaunchReadiness>, now: Duration) -> Blocker {
        let Some(riot_client) = riot_client else {
            self.ready_since = None;
            return Blocker::Closed;
        };
        let said_auto_start = self.said_auto_start;
        self.said_auto_start = riot_client.may_auto_start;
        // Never start the game as anyone but the account this launch is for.
        let signed_in = riot_client
            .signed_in_puuid
            .as_deref()
            .is_some_and(|puuid| puuid.eq_ignore_ascii_case(&self.puuid));
        let blocker = if !signed_in {
            Blocker::SignIn
        } else if riot_client.install == InstallState::Updating {
            Blocker::Updating
        } else if riot_client.install != InstallState::UpToDate || !riot_client.can_launch {
            Blocker::NotReady
        } else {
            Blocker::Nothing
        };
        if blocker != Blocker::Nothing {
            self.ready_since = None;
            return blocker;
        }

        // Riot Client can only start the game from here on, and may stop saying it will as it does.
        let since = *self.ready_since.get_or_insert_with(|| {
            self.may_auto_start |= said_auto_start;
            now
        });
        self.may_auto_start |= riot_client.may_auto_start;
        if self.may_auto_start && now.saturating_sub(since) < AUTO_START_PATIENCE {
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
    const STARTING: Step = Step::Wait(LaunchStage::Starting);
    const NEEDS_PLAY: Step = Step::Wait(LaunchStage::NeedsPlay);

    fn ready() -> LaunchReadiness {
        LaunchReadiness {
            signed_in_puuid: Some(PUUID.to_string()),
            install: InstallState::UpToDate,
            update_progress: String::new(),
            can_launch: true,
            may_auto_start: false,
        }
    }

    fn signed_out() -> LaunchReadiness {
        LaunchReadiness {
            signed_in_puuid: None,
            ..ready()
        }
    }

    fn updating(progress: &str) -> LaunchReadiness {
        LaunchReadiness {
            install: InstallState::Updating,
            update_progress: progress.to_string(),
            ..ready()
        }
    }

    /// Looks at `riot_client` at `second`, with the game not running.
    fn look(start: &mut GameStart, riot_client: &LaunchReadiness, second: u64) -> Step {
        start.next(Some(riot_client), false, secs(second))
    }

    fn secs(seconds: u64) -> Duration {
        Duration::from_secs(seconds)
    }

    /// A launch that asked at second 1.
    fn asked() -> GameStart {
        let mut start = GameStart::new(PUUID);
        assert_eq!(look(&mut start, &ready(), 0), Step::SaveLogin);
        assert_eq!(look(&mut start, &ready(), 1), Step::Ask);
        start
    }

    #[test]
    fn saves_the_login_then_asks_once() {
        let mut start = GameStart::new(PUUID);
        assert_eq!(
            start.next(None, false, secs(0)),
            Step::Wait(LaunchStage::Opening)
        );
        assert_eq!(look(&mut start, &ready(), 1), Step::SaveLogin);
        assert_eq!(look(&mut start, &ready(), 2), Step::Ask);
        assert_eq!(look(&mut start, &ready(), 3), STARTING);
        start.answered(true, secs(4));
        assert_eq!(look(&mut start, &ready(), 5), STARTING);
    }

    #[test]
    fn a_ready_look_that_goes_away_starts_over() {
        let loading = LaunchReadiness {
            can_launch: false,
            ..ready()
        };
        for other in [loading, signed_out()] {
            let mut start = GameStart::new(PUUID);
            assert_eq!(look(&mut start, &ready(), 0), Step::SaveLogin);
            look(&mut start, &other, 1);
            assert_eq!(look(&mut start, &ready(), 2), Step::SaveLogin);
            assert_eq!(look(&mut start, &ready(), 3), Step::Ask);
        }
    }

    #[test]
    fn a_game_that_ran_is_never_asked_for() {
        for may_auto_start in [false, true] {
            let riot_client = LaunchReadiness {
                may_auto_start,
                ..ready()
            };
            let mut start = GameStart::new(PUUID);
            assert_eq!(start.next(Some(&riot_client), true, secs(0)), STARTING);
            for second in 1..60 {
                assert_eq!(look(&mut start, &riot_client, second), NEEDS_PLAY);
            }
        }
    }

    #[test]
    fn never_asks_as_another_account() {
        let other = LaunchReadiness {
            signed_in_puuid: Some("someone-else".to_string()),
            ..ready()
        };
        let mut start = GameStart::new(PUUID);
        assert_eq!(
            look(&mut start, &other, 0),
            Step::Wait(LaunchStage::SigningIn)
        );
        assert_eq!(
            look(&mut start, &other, 30),
            Step::Wait(LaunchStage::NeedsSignIn)
        );
    }

    #[test]
    fn a_late_sign_in_by_hand_still_gets_the_whole_time_to_start() {
        let mut start = GameStart::new(PUUID);
        assert_eq!(
            look(&mut start, &signed_out(), 2),
            Step::Wait(LaunchStage::SigningIn)
        );
        assert_eq!(
            look(&mut start, &signed_out(), 294),
            Step::Wait(LaunchStage::NeedsSignIn)
        );
        assert_eq!(look(&mut start, &ready(), 295), Step::SaveLogin);
        assert_eq!(look(&mut start, &ready(), 296), Step::Ask);
        start.answered(true, secs(306));
        assert_eq!(look(&mut start, &ready(), 307), STARTING);
    }

    #[test]
    fn a_moving_update_is_waited_out_and_a_stuck_one_is_not() {
        let mut start = GameStart::new(PUUID);
        for second in [0, 500, 1000, 1500] {
            assert_eq!(
                look(&mut start, &updating(&second.to_string()), second),
                Step::Wait(LaunchStage::Updating)
            );
        }
        assert_eq!(
            look(&mut start, &updating("1500"), 2099),
            Step::Wait(LaunchStage::Updating)
        );
        assert!(matches!(
            look(&mut start, &updating("1500"), 2100),
            Step::GiveUp(_)
        ));
    }

    #[test]
    fn a_finished_update_goes_on_to_the_game() {
        let mut start = GameStart::new(PUUID);
        look(&mut start, &updating("1"), 0);
        look(&mut start, &updating("2"), 590);
        assert_eq!(look(&mut start, &ready(), 591), Step::SaveLogin);
        assert_eq!(look(&mut start, &ready(), 592), Step::Ask);
    }

    #[test]
    fn an_update_riot_client_does_not_start_needs_the_player() {
        let outdated = LaunchReadiness {
            install: InstallState::NeedsPlayer,
            ..ready()
        };
        let mut start = GameStart::new(PUUID);
        assert_eq!(look(&mut start, &outdated, 0), STARTING);
        assert_eq!(look(&mut start, &outdated, 20), NEEDS_PLAY);
    }

    #[test]
    fn riot_clients_own_auto_start_gets_time_first() {
        let auto = LaunchReadiness {
            may_auto_start: true,
            ..ready()
        };
        // Even once it stops saying so, as it may while it starts the game.
        for later in [auto.clone(), ready()] {
            let mut start = GameStart::new(PUUID);
            assert_eq!(look(&mut start, &auto, 0), STARTING);
            for second in 1..30 {
                assert_eq!(look(&mut start, &later, second), STARTING);
            }
            assert_eq!(look(&mut start, &later, 30), Step::SaveLogin);
            assert_eq!(look(&mut start, &later, 31), Step::Ask);
        }
    }

    #[test]
    fn auto_start_gets_its_time_from_when_riot_client_could_use_it() {
        let auto = LaunchReadiness {
            may_auto_start: true,
            ..ready()
        };
        let auto_signed_out = LaunchReadiness {
            may_auto_start: true,
            ..signed_out()
        };
        let auto_updating = LaunchReadiness {
            may_auto_start: true,
            ..updating("1")
        };
        for held_up in [auto_signed_out, auto_updating] {
            for later in [auto.clone(), ready()] {
                let mut start = GameStart::new(PUUID);
                for second in 0..60 {
                    look(&mut start, &held_up, second);
                }
                for second in 60..90 {
                    assert_eq!(look(&mut start, &later, second), STARTING);
                }
                assert_eq!(look(&mut start, &later, 90), Step::SaveLogin);
            }
        }
    }

    #[test]
    fn a_blip_while_riot_client_starts_the_game_does_not_ask_for_it_too() {
        let auto = LaunchReadiness {
            may_auto_start: true,
            ..ready()
        };
        let blip = LaunchReadiness {
            can_launch: false,
            ..ready()
        };
        let mut start = GameStart::new(PUUID);
        assert_eq!(look(&mut start, &auto, 0), STARTING);
        assert_eq!(look(&mut start, &ready(), 1), STARTING);
        assert_eq!(look(&mut start, &blip, 2), STARTING);
        for second in 3..33 {
            assert_eq!(look(&mut start, &ready(), second), STARTING);
        }
        assert_eq!(look(&mut start, &ready(), 33), Step::SaveLogin);
    }

    #[test]
    fn a_game_still_closing_does_not_stop_the_launch() {
        let mut start = GameStart::new(PUUID);
        assert_eq!(start.next(None, true, secs(0)), STARTING);
        assert_eq!(look(&mut start, &ready(), 1), Step::SaveLogin);
        assert_eq!(look(&mut start, &ready(), 2), Step::Ask);
    }

    #[test]
    fn a_game_started_again_by_hand_gets_the_whole_time() {
        let mut start = GameStart::new(PUUID);
        start.next(Some(&ready()), true, secs(0));
        assert_eq!(look(&mut start, &ready(), 280), NEEDS_PLAY);
        assert_eq!(start.next(Some(&ready()), true, secs(290)), STARTING);
        assert_eq!(start.next(Some(&ready()), true, secs(310)), STARTING);
    }

    #[test]
    fn an_update_that_keeps_failing_ends_the_launch() {
        let outdated = LaunchReadiness {
            install: InstallState::NeedsPlayer,
            ..ready()
        };
        let mut start = GameStart::new(PUUID);
        for second in 0..600 {
            let state = if second % 60 < 30 {
                &updating("1")
            } else {
                &outdated
            };
            assert!(matches!(look(&mut start, state, second), Step::Wait(_)));
        }
        assert!(matches!(
            look(&mut start, &updating("1"), 600),
            Step::GiveUp(_)
        ));
    }

    #[test]
    fn a_refusal_or_no_game_asks_for_play_then_gives_up() {
        for accepted in [false, true] {
            let mut start = asked();
            start.answered(accepted, secs(2));
            for second in 47..60 {
                assert_eq!(look(&mut start, &ready(), second), NEEDS_PLAY);
            }
            assert!(matches!(look(&mut start, &ready(), 302), Step::GiveUp(_)));
        }
    }

    #[test]
    fn a_closed_riot_client_ends_the_launch_only_once_it_was_open() {
        let mut never_open = GameStart::new(PUUID);
        let mut closed = GameStart::new(PUUID);
        look(&mut closed, &signed_out(), 0);
        for second in 1..61 {
            let opening = Step::Wait(LaunchStage::Opening);
            assert_eq!(never_open.next(None, false, secs(second)), opening);
            assert_eq!(closed.next(None, false, secs(second)), opening);
        }
        assert_eq!(
            never_open.next(None, false, secs(61)),
            Step::Wait(LaunchStage::Opening)
        );
        assert!(matches!(
            closed.next(None, false, secs(61)),
            Step::GiveUp(_)
        ));
        assert!(matches!(
            never_open.next(None, false, secs(300)),
            Step::GiveUp(_)
        ));
    }

    #[test]
    fn a_game_without_a_window_ends_the_launch() {
        let mut start = asked();
        start.answered(true, secs(10));
        assert_eq!(start.next(Some(&ready()), true, secs(20)), STARTING);
        assert_eq!(start.next(Some(&ready()), true, secs(319)), STARTING);
        assert!(matches!(
            start.next(Some(&ready()), true, secs(320)),
            Step::GiveUp(_)
        ));
    }

    #[test]
    fn the_stage_is_shared() {
        let progress = LaunchProgress::default();
        let launch = progress.clone();
        launch.set(LaunchStage::Updating);
        assert_eq!(progress.stage(), LaunchStage::Updating);
    }
}
