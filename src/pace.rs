//! When Jane is woken by silence. The same quiet means different things: a capable player over a
//! challenge is playing, one who has just finished it is waiting for the game to go on, and a
//! newcomer is lost. In the playtests nearly everyone who gave up did it in a silence of the
//! second or third kind.

use std::time::{Duration, Instant};

/// What is known of the player when they go quiet.
#[derive(Clone, Copy, Default)]
pub struct Situation {
    /// Most of what they tried lately has failed.
    pub failing: bool,
    /// They have run something.
    pub begun: bool,
    /// The last challenge has ended and no other has started since.
    pub between: bool,
    /// Jane has had to teach them commands in this session.
    pub taught: bool,
}

pub struct Patience {
    pub short: Duration,
    pub long: Duration,
}

impl Patience {
    /// How long a first silence may last. Players went on within half a minute of finishing
    /// something in most cases, and thought for up to a minute and a half in the middle of it.
    fn first(&self, now: Situation) -> Duration {
        if now.failing {
            self.short
        } else if now.between {
            self.long / 3
        } else if now.taught || !now.begun {
            self.long / 2
        } else {
            self.long
        }
    }

    /// How long it may last after `looks` have already been taken in it. Each wait is twice the
    /// one before, and after the third look the player has probably left the room.
    pub fn next(&self, now: Situation, looks: u32) -> Option<Duration> {
        (looks < 3).then(|| self.first(now) * 2u32.pow(looks))
    }
}

/// The latest of several moments: a silence starts after the last thing that broke it.
pub fn latest(moments: &[Instant]) -> Instant {
    *moments.iter().max().expect("at least one")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_player_with_nothing_to_think_about_is_not_left_as_long() {
        let patience = Patience { short: Duration::from_secs(25), long: Duration::from_secs(120) };
        let thinking = Situation { begun: true, ..Default::default() };
        let seconds = |now, looks| patience.next(now, looks).map(|wait| wait.as_secs());
        assert_eq!(seconds(thinking, 0), Some(120));
        assert_eq!(seconds(Situation { between: true, ..thinking }, 0), Some(40));
        assert_eq!(seconds(Situation { taught: true, ..thinking }, 0), Some(60));
        assert_eq!(seconds(Situation::default(), 0), Some(60));
        assert_eq!(seconds(Situation { failing: true, between: true, ..thinking }, 0), Some(25));
        assert_eq!([1, 2, 3].map(|looks| seconds(thinking, looks)), [Some(240), Some(480), None]);
    }
}
