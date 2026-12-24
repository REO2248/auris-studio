//! Sections of more than four players.
//!
//! Sixteen strings solved for every note would cost most of a processor. But the players of a
//! section differ mostly in when they move and at what pitch, so a few are solved and each of
//! the others *follows* one of those: they read the last tenths of a second of what their
//! leader's bridge did, at the slightly different speed that turns the leader's pitch at that
//! moment into their own. Each has a tuning, a wander and a vibrato to themselves, by the same
//! rules as a solved player.
//!
//! A reader faster than the writer catches it up, and a slower one falls ever further behind,
//! so now and then a follower steps by a whole number of the leader's periods. How long those
//! were is known exactly, because the engine set that pitch itself; both sides of the step are
//! then at the same place in the same tone, and a short crossfade joins them unheard. This is
//! not a chorus: no reader goes round and round.

use std::f32::consts::{LN_2, TAU};

use super::super::TICK;
use super::super::body::seeded;
use super::super::hertz;
use super::super::waveguide::{Decimator, Line, Noise};
use super::{LOWEST_HZ, PLAYERS};

/// The most players of one note.
pub(super) const SECTION: usize = 16;

/// Seconds after the key within which every follower has come in: at an ordinary bow response,
/// and plucking.
const ENTRIES: f32 = 0.095;
const PLUCKED_ENTRIES: f32 = 0.045;
/// How far a follower may be from the section's pitch, in cents: further than a solved player,
/// as wide as listeners still take for a section, and half that among basses.
const DETUNE: f32 = 12.0;
const BASS_DETUNE: f32 = 6.0;
/// Seconds of a leader's sound that are kept: the latest entry, or a few of the longest periods.
const KEPT: f32 = 0.16;
/// The least a follower steps by, and the least the step is faded over, in seconds; both are
/// at least a period.
const STEP_SECONDS: f32 = 0.005;
const FADE_SECONDS: f32 = 0.002;
/// The nearest a follower comes to what its leader is playing now, in samples.
const NEAREST: u32 = 4;
/// A step waits while the note slides by more than this between its two ends, in semitones.
const SLIDING: f32 = 0.03;
/// Strings let go in one instant are in step and add up louder than the followers', who let go
/// one after another, and on a short note that is most of what is heard. So the followers of a
/// bowed note released early are raised by up to this many decibels, on each instrument.
const LIFT_DB: [f32; 4] = [2.5, 2.5, 5.0, 5.0];
const LIFT_SECONDS: f32 = 0.005;

/// Where player number `number` of a section sits: the first in the middle, and any number of
/// the next spread evenly about it.
pub(super) fn seat(number: usize) -> f32 {
    1.2 * ((0.5 + 0.618_034 * number as f32).fract() - 0.5)
}

/// How a player's left hand holds the note: how far they are tuned from the section's pitch and
/// wander from it, in cents; and their vibrato's phase in turns, its rate in hertz, its depth
/// against the section's, and the seconds into a note before it blooms.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Hand {
    pub(super) detune: f32,
    pub(super) drift: f32,
    pub(super) vibrato: f32,
    pub(super) rate: f32,
    pub(super) depth: f32,
    pub(super) delay: f32,
}

/// What every hand of a note shares for one control tick.
#[derive(Clone, Copy, Debug)]
pub(super) struct Fingering {
    /// Seconds since the note was fingered, and the cents of vibrato it asks for.
    pub(super) since: f32,
    pub(super) vibrato: f32,
    pub(super) ticks_per_second: f32,
}

impl Hand {
    /// Moves on by a control tick; how far from the note this hand now stops the string, in
    /// cents.
    pub(super) fn cents(&mut self, noise: &mut Noise, note: Fingering) -> f32 {
        // No hand holds a pitch still: a cent or two of slow wander, which also gently
        // breathes life into vibrato rate and depth so it does not sound like a fixed LFO.
        self.drift += (noise.next() * 1.8 - self.drift) * 0.03;
        let rate_sway = 1.0 + (0.04 * self.drift).clamp(-0.08, 0.08);
        let depth_sway = 1.0 + (0.08 * self.drift).clamp(-0.15, 0.15);
        self.vibrato = (self.vibrato + self.rate * rate_sway / note.ticks_per_second).fract();
        // Vibrato comes in once each player has settled on the note, staggered across a section.
        let settled = ((note.since - self.delay) / 0.32).clamp(0.0, 1.0);
        let settled = settled * settled * (3.0 - 2.0 * settled);
        let depth = note.vibrato * settled;
        let phase = TAU * self.vibrato;
        let wave = phase.sin() - 0.07 * (2.0 * phase).sin();
        self.detune + self.drift + depth * self.depth * depth_sway * wave
    }
}

/// A solved player others follow.
#[derive(Clone, Debug, Default)]
struct Leader {
    halver: Decimator,
    decimator: Decimator,
    /// What this player's bridge did lately, at the host's rate, and how far from the note they
    /// were at the time, one value a control tick.
    heard: Line,
    cents: Line,
    /// Host samples after the key at which they came in.
    entry: f32,
}

/// How far behind its leader a follower reads, in samples. The part of a sample is kept to
/// itself: it moves by thousandths of one, which a single number this large would lose.
#[derive(Clone, Copy, Debug, Default)]
struct Lag {
    whole: u32,
    part: f32,
}

impl Lag {
    fn new(samples: f32) -> Self {
        Self::default().plus(samples)
    }

    fn samples(self) -> f32 {
        self.whole as f32 + self.part
    }

    /// This much further behind, but never nearer than [`NEAREST`].
    #[inline]
    fn plus(self, samples: f32) -> Self {
        let part = self.part + samples;
        let turns = part.floor();
        let whole = self.whole as i32 + turns as i32;
        if whole < NEAREST as i32 {
            return Self {
                whole: NEAREST,
                part: 0.0,
            };
        }
        Self {
            whole: whole as u32,
            part: part - turns,
        }
    }

    /// Reads `line` this far behind, `since` samples before the last one written: the same cubic
    /// as [`Line::read`], which cannot be told the two parts of a delay apart.
    #[inline]
    fn read(self, line: &Line, since: usize) -> f32 {
        let (whole, f) = (self.whole as usize + since + 1, self.part);
        let newer = -f * (f - 1.0) * (f - 2.0) / 6.0;
        let new = (f + 1.0) * (f - 1.0) * (f - 2.0) / 2.0;
        let old = -(f + 1.0) * f * (f - 2.0) / 2.0;
        let older = (f + 1.0) * f * (f - 1.0) / 6.0;
        line.tap(whole - 1) * newer
            + line.tap(whole) * new
            + line.tap(whole + 1) * old
            + line.tap(whole + 2) * older
    }

    /// How many control ticks ago what is read here was played, counting the coming one.
    fn ticks(self) -> usize {
        self.whole as usize / TICK + 2
    }
}

/// A player who follows a solved one.
#[derive(Clone, Copy, Debug, Default)]
struct Follower {
    leader: usize,
    hand: Hand,
    noise: Noise,
    gain: f32,
    seat: f32,
    /// How far behind this one came in, and is now; and where they were before the step they
    /// are taking, with the samples of it left.
    home: f32,
    lag: Lag,
    before: Lag,
    left: u32,
    fade: u32,
    /// How much faster than its leader played it reads.
    ahead: f32,
}

/// Everything about a note that decides who comes in when.
#[derive(Clone, Copy, Debug)]
pub(super) struct Entries {
    pub(super) seed: u32,
    /// Players in all, and those of them that are solved.
    pub(super) count: usize,
    pub(super) solved: usize,
    pub(super) body: usize,
    pub(super) plucked: bool,
    /// How slowly this section's bows speak, against the usual, and how briskly it is playing.
    pub(super) response: f32,
    pub(super) agility: f32,
    /// The note's fundamental, in hertz.
    pub(super) hz: f32,
}

/// The followers of one voice, and what they read.
#[derive(Clone, Debug, Default)]
pub(super) struct Section {
    rate: f32,
    leaders: Vec<Leader>,
    followers: [Follower; SECTION],
    solved: usize,
    count: usize,
    /// The pitch the note was at, bends and slides and all, one value a control tick.
    pitches: Line,
    /// Host samples since the note began.
    age: u32,
    lift: f32,
    lift_to: f32,
    lift_step: f32,
    #[cfg(test)]
    steps: u32,
}

/// The period of a note at `pitch` semitones, at `rate`.
fn period(pitch: f32, rate: f32) -> f32 {
    rate / hertz(pitch).max(LOWEST_HZ)
}

/// How many periods of `period` samples a follower steps by, at `rate`.
fn turns(period: f32, rate: f32) -> f32 {
    (STEP_SECONDS * rate / period).ceil().max(1.0)
}

impl Section {
    /// Makes room for as many leaders as are ever solved at `rate`.
    pub(super) fn prepare(&mut self, rate: f32) {
        self.rate = rate;
        // Above a hundred kilohertz the rings double again, and two players lead.
        self.leaders = vec![Leader::default(); if rate > 100_000.0 { 2 } else { PLAYERS }];
        let kept = (KEPT * rate) as usize;
        for leader in &mut self.leaders {
            leader.heard.prepare(kept);
            leader.cents.prepare(kept / TICK + 2);
        }
        self.pitches.prepare(kept / TICK + 2);
        self.lift_step = 1.0 - (-1.0 / (LIFT_SECONDS * rate)).exp();
        self.count = 0;
    }

    /// How many players of a large section are solved, of the `wanted` its quality asks for.
    pub(super) fn solved(&self, wanted: usize) -> usize {
        wanted.min(self.leaders.len())
    }

    /// Seats the players of a new note. `waits` are the host samples after the key at which each
    /// solved player comes in.
    pub(super) fn start(&mut self, note: Entries, waits: &[f32]) {
        let rate = self.rate;
        self.solved = note.solved.min(self.leaders.len());
        self.count = note.count.saturating_sub(note.solved).min(SECTION);
        self.age = 0;
        self.lift = 1.0;
        self.lift_to = 1.0;
        #[cfg(test)]
        {
            self.steps = 0;
        }
        for (leader, wait) in self.leaders.iter_mut().zip(waits).take(self.solved) {
            leader.halver.reset();
            leader.decimator.reset();
            // Whoever reads further back than the note hears nothing: that is a late entry.
            leader.heard.fill(0.0);
            leader.entry = *wait;
        }
        let within = if note.plucked {
            PLUCKED_ENTRIES
        } else {
            (ENTRIES * note.response * (1.0 - 0.65 * note.agility)).max(0.008)
        };
        let period = rate / note.hz;
        let furthest = 0.95 * self.furthest() - 2.6 * turns(period, rate) * period;
        let detune = if note.body == 3 { BASS_DETUNE } else { DETUNE };
        for (follower, number) in self.followers[..self.count].iter_mut().zip(note.solved..) {
            let salt = 200 + 8 * number as u32;
            let any = |n: u32| seeded(note.seed, salt + n);
            let near = |n: u32| 2.0 * any(n) - 1.0;
            let entry = any(0) * within * rate;
            // One of those who are playing by then; the first always is.
            let playing = waits[..self.solved].iter().filter(|w| **w <= entry).count();
            let leader = waits[..self.solved]
                .iter()
                .enumerate()
                .filter(|(_, wait)| **wait <= entry)
                .nth(number % playing.max(1))
                .map_or(0, |(leader, _)| leader);
            let home = (entry - waits.get(leader).copied().unwrap_or(0.0)).min(furthest);
            *follower = Follower {
                leader,
                hand: Hand {
                    detune: detune * near(1),
                    drift: 0.0,
                    rate: 5.4 * (1.0 + 0.14 * near(2)),
                    depth: 1.0 + 0.25 * near(3),
                    vibrato: any(4),
                    delay: 0.14 + 0.20 * any(5),
                },
                gain: 1.0 + 0.1 * near(6),
                seat: seat(number),
                home,
                lag: Lag::new(home + NEAREST as f32),
                ..Follower::default()
            };
            follower
                .noise
                .seed(note.seed ^ 0x6A09_E667_u32.wrapping_mul(number as u32 + 1));
        }
    }

    /// Takes the pitch the note starts at and the cents each solved player is from it as what
    /// they were before it.
    pub(super) fn settle(&mut self, pitch: f32, cents: &[f32]) {
        self.pitches.fill(pitch);
        for (leader, cents) in self.leaders.iter_mut().zip(cents) {
            leader.cents.fill(*cents);
        }
    }

    /// The furthest back a follower may read, with room for the block that is being written.
    fn furthest(&self) -> f32 {
        self.leaders
            .first()
            .map_or(0.0, |leader| leader.heard.reach() - (TICK + 4) as f32)
    }

    /// Moves every follower's hand on by a control tick, and has those step who have come too
    /// near or fallen too far behind. The note is at `pitch`, and each solved player `cents`
    /// from it.
    pub(super) fn tick(&mut self, pitch: f32, cents: &[f32], note: Fingering) {
        let (rate, age, furthest) = (self.rate, self.age as f32, self.furthest());
        self.pitches.write(pitch);
        for (leader, cents) in self.leaders.iter_mut().zip(cents) {
            leader.cents.write(*cents);
        }
        let period = period(pitch, rate);
        let turns = turns(period, rate);
        for follower in &mut self.followers[..self.count] {
            let own = follower.hand.cents(&mut follower.noise, note);
            let leader = &self.leaders[follower.leader];
            let lag = follower.lag.samples();
            let theirs = leader.cents.tap(follower.lag.ticks());
            // 2^(cents/1200) - 1, to a hundredth of a cent.
            let apart = (own - theirs) * LN_2 / 1_200.0;
            follower.ahead = apart + 0.5 * apart * apart;
            if follower.left > 0 {
                continue;
            }
            let there = self.pitches.tap(follower.lag.ticks());
            let step = turns * self::period(there + theirs / 100.0, rate);
            let top = (follower.home + 1.5 * turns * period).min(furthest);
            let step = if lag > top && lag - step > NEAREST as f32 {
                -step
            } else if lag < NEAREST as f32 + 0.25 * period
                && age - lag - step > leader.entry + period
                && lag + step < furthest
            {
                step
            } else {
                continue;
            };
            let to = follower.lag.plus(step);
            let slid = (self.pitches.tap(to.ticks()) - there).abs();
            if slid > SLIDING && lag < furthest - TICK as f32 {
                continue;
            }
            follower.before = follower.lag;
            follower.lag = to;
            follower.fade = period.max(FADE_SECONDS * rate) as u32;
            follower.left = follower.fade;
            #[cfg(test)]
            {
                self.steps += 1;
            }
        }
    }

    /// Takes what solved player `number` did over one host sample, which was `subs` of as many
    /// internal ones, and gives it at the host's rate.
    #[inline]
    pub(super) fn lead(&mut self, number: usize, subs: &[f32]) -> f32 {
        let Some(leader) = self.leaders.get_mut(number) else {
            return 0.0;
        };
        let sample = match *subs {
            [a, b, c, d] => {
                let (first, second) = (leader.halver.process(a, b), leader.halver.process(c, d));
                leader.decimator.process(first, second)
            }
            [a, b] => leader.decimator.process(a, b),
            [a, ..] => a,
            [] => 0.0,
        };
        leader.heard.write(sample);
        sample
    }

    /// Adds the followers to `centre`, and to `seated` by where each sits, over the samples the
    /// leaders have just played.
    pub(super) fn follow(&mut self, centre: &mut [f32], seated: &mut [f32]) {
        let frames = centre.len();
        let mut sums = [[0.0_f32; 2]; TICK];
        for follower in &mut self.followers[..self.count] {
            let heard = &self.leaders[follower.leader].heard;
            let (ahead, gain) = (-follower.ahead, follower.gain);
            for (frame, sum) in sums[..frames].iter_mut().enumerate() {
                let since = frames - 1 - frame;
                let mut wave = follower.lag.read(heard, since);
                if follower.left > 0 {
                    let share = follower.left as f32 / follower.fade as f32;
                    wave += share * (follower.before.read(heard, since) - wave);
                    follower.before = follower.before.plus(ahead);
                    follower.left -= 1;
                }
                follower.lag = follower.lag.plus(ahead);
                sum[0] += gain * wave;
                sum[1] += gain * follower.seat * wave;
            }
        }
        for ((centre, seated), sum) in centre.iter_mut().zip(seated).zip(&sums) {
            self.lift += (self.lift_to - self.lift) * self.lift_step;
            *centre += self.lift * sum[0];
            *seated += self.lift * sum[1];
        }
        self.age = self.age.saturating_add(frames as u32);
    }

    /// The key of a bowed note on `body` goes up after `held` seconds.
    pub(super) fn release(&mut self, body: usize, held: f32) {
        let early = ((0.25 - held) / 0.17).clamp(0.0, 1.0);
        self.lift_to = 10.0_f32.powf(LIFT_DB[body.min(3)] * early / 20.0);
    }

    /// The bow is on the string again.
    pub(super) fn take_up(&mut self) {
        self.lift_to = 1.0;
    }
}

/// What the measurements look at.
#[cfg(test)]
impl Section {
    /// Host samples after the key at which each follower comes in.
    pub(super) fn entries(&self) -> impl Iterator<Item = f32> + '_ {
        self.followers[..self.count]
            .iter()
            .map(|follower| self.leaders[follower.leader].entry + follower.home)
    }

    /// How far from the note every player is now heard, in cents.
    pub(super) fn hands(&self) -> Vec<f32> {
        let leaders = self.leaders[..self.solved].iter();
        let followers = self.followers[..self.count].iter().map(|follower| {
            let theirs = self.leaders[follower.leader]
                .cents
                .tap(follower.lag.ticks());
            theirs + follower.ahead.ln_1p() * 1_200.0 / LN_2
        });
        leaders
            .map(|leader| leader.cents.tap(1))
            .chain(followers)
            .collect()
    }

    /// Tunes the first follower `cents` from the note, and has it hold still there.
    pub(super) fn detune(&mut self, cents: f32) {
        self.followers[0].hand.detune = cents;
    }

    /// The first follower's gain, in decibels.
    pub(super) fn gain(&self) -> f64 {
        20.0 * f64::from(self.followers[0].gain).log10()
    }

    /// Steps the followers have taken since the note began.
    pub(super) fn steps(&self) -> u32 {
        self.steps
    }
}
