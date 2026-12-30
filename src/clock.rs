//! Where in the song we are. Players report this only now and then, often late
//! or rounded down, so the time in between is worked out here.

/// A position as the player gave it.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Report {
    /// Milliseconds into the song when the player wrote it down.
    pub at: f64,
    /// How long ago that was, in milliseconds.
    pub age: f64,
    pub playing: bool,
    /// 1 is normal speed.
    pub rate: f64,
    /// Changes whenever the player writes down a new position.
    pub stamp: i64,
}

/// Reports this far behind are taken for lateness and not for a jump back.
const LATE: f64 = 1500.;

#[derive(Clone, Copy, Debug, Default)]
pub struct Clock {
    at: f64,
    since: f64,
    rate: f64,
    pub playing: bool,
    stamp: i64,
    /// Until then, reports from before a jump are not believed.
    hold: f64,
    /// Where someone chose to go. Players often land a little before that, but what comes
    /// before it is not what was asked for, so it is never shown.
    chosen: f64,
}

impl Clock {
    /// Milliseconds into the song. `now` is in milliseconds too.
    pub fn at(&self, now: f64) -> f64 {
        self.really(now).max(self.chosen)
    }

    /// The same, even when that is still before the chosen place.
    fn really(&self, now: f64) -> f64 {
        if self.playing { self.at + (now - self.since).max(0.) * self.rate } else { self.at }
    }

    /// How fast it goes. 1 is normal.
    pub fn rate(&self) -> f64 {
        if self.rate > 0. { self.rate } else { 1. }
    }

    /// How long until the song reaches `ms`. None while it stands still.
    pub fn until(&self, ms: f64, now: f64) -> Option<f64> {
        self.playing.then(|| if ms <= self.chosen { 0. } else { (ms - self.really(now)).max(0.) / self.rate })
    }

    /// A different song started.
    pub fn restart(&mut self, r: Report, now: f64, first: bool) {
        // Some players name the new song before they reset the position.
        let old = !first && r.stamp == self.stamp;
        *self = Self { at: if old { 0. } else { place(&r) }, since: now, rate: speed(&r), playing: r.playing, stamp: r.stamp, hold: 0., chosen: 0. };
    }

    /// Goes to a place in the song without waiting for the player to say so.
    pub fn jump(&mut self, ms: f64, now: f64) {
        let ms = ms.max(0.);
        (self.at, self.since, self.hold, self.chosen) = (ms, now, now + 700., ms);
    }

    /// The player says where a jump has really taken it, as some only go to whole seconds.
    pub fn land(&mut self, ms: f64, now: f64) {
        let short = self.chosen - ms;
        if short.abs() > 20. && short.abs() < LATE && self.really(now) - self.chosen < LATE {
            (self.at, self.since) = (ms, now);
        }
    }

    /// Pauses or goes on, before the player says so.
    pub fn play(&mut self, on: bool, now: f64) {
        (self.at, self.since, self.playing) = (self.really(now), now, on);
    }

    /// The same song goes on.
    pub fn hear(&mut self, r: Report, now: f64) {
        let here = self.really(now);
        let news = r.stamp != self.stamp;
        let resumed = r.playing && !self.playing;
        let said = place(&r);
        let mut chosen = self.chosen;
        // Whole seconds are rounded down, so being less than one behind means nothing.
        let rounded = r.at % 1000. == 0. && here - said < 1000.;
        let at = if !news || (now < self.hold && (said - here).abs() > LATE) {
            here
        } else if here - said > LATE {
            // It has gone back, or never went there.
            chosen = 0.;
            said
        } else if said >= here || resumed && !rounded {
            if said < chosen {
                // It waits right here until the player has caught up.
                chosen = here.max(chosen);
            }
            said
        } else {
            here
        };
        *self = Self { at, since: now, rate: speed(&r), playing: r.playing, stamp: r.stamp, hold: self.hold, chosen };
    }
}

fn speed(r: &Report) -> f64 {
    if r.rate.is_finite() && r.rate > 0.05 { r.rate.min(16.) } else { 1. }
}

/// Where the song is by now, going by the report alone.
fn place(r: &Report) -> f64 {
    // An age of hours comes from players that never fill it in.
    let age = if r.playing && (0. ..7_200_000.).contains(&r.age) { r.age } else { 0. };
    (r.at + age * speed(r)).max(0.)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn say(at: f64, age: f64, playing: bool, stamp: i64) -> Report {
        Report { at, age, playing, rate: 1., stamp }
    }
    fn started(at: f64) -> Clock {
        let mut c = Clock::default();
        c.restart(say(at, 0., true, 1), 1000., true);
        c
    }

    #[test]
    fn runs_between_reports() {
        let c = started(5000.);
        assert_eq!(c.at(1000.), 5000.);
        assert_eq!(c.at(3500.), 7500.);
        assert_eq!(c.until(9000., 3500.), Some(1500.));
        assert_eq!(c.until(100., 3500.), Some(0.));
    }

    #[test]
    fn old_reports_are_brought_up_to_date() {
        let mut c = Clock::default();
        c.restart(say(5000., 2000., true, 1), 0., true);
        assert_eq!(c.at(0.), 7000.);
        c.restart(say(5000., 2000., false, 2), 0., true);
        assert_eq!(c.at(0.), 5000., "but not while paused");
        c.restart(say(5000., 9e12, true, 3), 0., true);
        assert_eq!(c.at(0.), 5000., "nor when the age makes no sense");
    }

    #[test]
    fn never_steps_back_over_rounding() {
        let mut c = started(5900.);
        // A second later the player says 6 seconds flat.
        c.hear(say(6000., 0., true, 2), 2000.);
        assert_eq!(c.at(2000.), 6900.);
        c.hear(say(7950., 0., true, 3), 3000.);
        assert_eq!(c.at(3000.), 7950., "being ahead is believed");
    }

    #[test]
    fn follows_real_jumps() {
        let mut c = started(60_000.);
        c.hear(say(10_000., 0., true, 2), 1100.);
        assert_eq!(c.at(1100.), 10_000.);
        c.hear(say(90_000., 0., true, 3), 1200.);
        assert_eq!(c.at(1200.), 90_000.);
    }

    #[test]
    fn jumps_at_once_and_then_listens_again() {
        let mut c = started(10_000.);
        c.jump(90_000., 1000.);
        // Written down before the player got there.
        c.hear(say(10_100., 0., true, 2), 1100.);
        assert_eq!(c.at(1100.), 90_100.);
        c.hear(say(90_300., 0., true, 3), 1300.);
        assert_eq!(c.at(1300.), 90_300.);
        // It never went there after all.
        c.hear(say(11_000., 0., true, 4), 2000.);
        assert_eq!(c.at(2000.), 11_000.);
        c.play(false, 2500.);
        assert_eq!((c.at(9000.), c.playing), (11_500., false));
    }

    /// Clicks a line that starts at 62.7 seconds and looks at what follows every 10 ms.
    fn shown_after(mut c: Clock, reports: &[(f64, Report)]) -> Vec<f64> {
        c.jump(62_700., 1000.);
        let mut left = reports.iter().peekable();
        (0..300).map(|i| {
            let now = 1000. + i as f64 * 10.;
            while let Some((_, r)) = left.next_if(|r| r.0 <= now) {
                c.hear(*r, now);
            }
            c.at(now)
        }).collect()
    }

    #[test]
    fn a_chosen_line_never_shows_the_one_before_it() {
        // Apple Music rounds down, and stops for a moment to load.
        let rounded = [(1100., say(62_000., 0., false, 2)), (1400., say(62_000., 0., true, 3)), (2300., say(63_000., 0., true, 4))];
        // Others say it exactly, but begin a little early.
        let early = [(1100., say(62_500., 0., false, 2)), (1300., say(62_450., 0., true, 3)), (2300., say(63_450., 0., true, 4))];
        // Or go on without a word about it.
        let plain = [(1200., say(62_600., 0., true, 2))];
        for reports in [&rounded[..], &early, &plain] {
            let seen = shown_after(started(10_000.), reports);
            assert!(seen.iter().all(|at| *at >= 62_700.), "{reports:?}");
            assert!(seen.windows(2).all(|w| w[1] >= w[0]) && *seen.last().unwrap() > 64_000., "it goes on");
        }
        // Even while it stands still.
        let seen = shown_after(started(10_000.), &[(1100., say(62_000., 0., false, 2))]);
        assert!(seen.iter().all(|at| *at >= 62_700.));
    }

    #[test]
    fn a_jump_that_lands_early_stays_in_time_with_the_music() {
        let mut c = started(10_000.);
        c.jump(62_700., 1000.);
        c.land(62_000., 1100.);
        assert_eq!([c.at(1100.), c.at(1700.), c.at(1800.), c.at(2300.)], [62_700., 62_700., 62_700., 63_200.]);
        assert_eq!([c.until(62_700., 1100.), c.until(64_000., 1100.)], [Some(0.), Some(2000.)]);
        // Landing a little further on counts as well.
        c.jump(75_800., 2400.);
        c.land(76_000., 2450.);
        assert_eq!([c.at(2450.), c.at(2550.)], [76_000., 76_100.]);
        // Old news about an earlier jump changes nothing.
        c.jump(90_000., 3000.);
        c.land(62_000., 3050.);
        assert_eq!(c.at(3100.), 90_100.);
        // Going back in the player itself still counts.
        c.hear(say(30_000., 0., true, 9), 9000.);
        assert_eq!(c.at(9000.), 30_000.);
    }

    #[test]
    fn stops_and_goes_on() {
        let mut c = started(0.);
        // Told about the pause with the position from the start.
        c.hear(say(0., 0., false, 1), 5000.);
        assert_eq!(c.at(9000.), 4000.);
        assert_eq!(c.until(9000., 9000.), None);
        c.hear(say(3500., 0., true, 2), 9000.);
        assert_eq!(c.at(9500.), 4000., "takes the player's word after a pause");
    }

    #[test]
    fn a_new_song_does_not_start_where_the_last_one_ended() {
        let mut c = started(200_000.);
        c.restart(say(200_000., 500., true, 1), 1500., false);
        assert_eq!(c.at(1500.), 0.);
        c.hear(say(300., 0., true, 2), 1700.);
        assert_eq!(c.at(1700.), 300.);
        // Resuming in the middle of a song is fine when the player says so.
        c.restart(say(42_000., 0., true, 3), 2000., false);
        assert_eq!(c.at(2000.), 42_000.);
    }

    #[test]
    fn speed_counts() {
        let mut c = Clock::default();
        c.restart(Report { rate: 2., ..say(0., 0., true, 1) }, 0., true);
        assert_eq!(c.at(1000.), 2000.);
        assert_eq!(c.until(4000., 1000.), Some(1000.));
        c.restart(Report { rate: 0., ..say(0., 0., true, 1) }, 0., true);
        assert_eq!(c.at(1000.), 1000.);
    }
}
