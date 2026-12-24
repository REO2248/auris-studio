//! Electric violins, violas, cellos and upright basses: the same string and bow, with a frame
//! where the body would be and a pickup under the bridge.
//!
//! Three things change when the body goes. The string ends on something rigid, so nobody
//! takes its energy but itself, and a plucked note rings for seconds. The bow is heard bare,
//! so it has to be played with more life than a body asks for: brighter when it digs in, darker
//! and a little heavier when it whispers, by an arm that wavers more. And what is heard is the
//! force on the bridge as a piezo element reports it: with its bottom lost in the preamplifier's
//! load, and no top to speak of above five kilohertz.
//!
//! A silent instrument's preamplifier usually offers a body it does not have. Here that is the
//! acoustic instrument's own, blended with the pickup.
//!
//! The upright bass is fitted to one recorded instrument (the CC0 set karoryfer "ergo"). The
//! violin, viola and cello are carried over from it, not measured.

use std::f32::consts::PI;

use auris_dsp::{Biquad, BiquadCoefficients};

use super::super::TICK;

/// Seconds the plucking finger takes to let go: a hard edge of flesh, and no body to blunt it.
pub(super) const LET_GO: f32 = 2.0e-4;
/// How much more the arm wavers than under an acoustic instrument. The bass has the recorded
/// noise between its partials, 27 decibels under the note, at its own; a shorter string is
/// steadied more by itself, and with the bass's share of it a violin was twelve decibels cleaner.
const UNSTEADY: [f32; 4] = [4.0, 3.4, 2.4, 1.8];
/// All a whispered string stands on any of them before it sounds its octave.
const UNSTEADY_SOFTLY: f32 = 1.8;
/// The share of the period the corner of the bowed string's motion arrives spread over.
pub(super) const SPREAD: [f32; 4] = [0.27, 0.27, 0.40, 0.45];
/// What makes the pickup as loud as the same instrument's body.
pub(super) const TRIM: [f32; 4] = [0.72, 1.18, 1.06, 1.95];

/// A string's own losses, open and stopped a fifth or more up it: what the air takes, by the
/// second, and what the string's bending takes, by the turn.
const AIR: [(f32, f32); 4] = [(7.0, 14.0), (5.5, 11.0), (2.5, 6.0), (1.5, 5.0)];
const BENDING: [(f32, f32); 4] = [
    (5.0e-4, 15.0e-4),
    (5.0e-4, 15.0e-4),
    (2.2e-4, 6.6e-4),
    (4.4e-4, 20.0e-4),
];

/// How a string nobody bows loses its motion.
#[derive(Clone, Copy, Debug)]
pub(super) struct Loss {
    air: f32,
    bending: f32,
}

impl Loss {
    /// A note at `hz` stopped on a string that sounds `open`, under a Damping control at
    /// `damping`.
    pub(super) fn new(body: usize, hz: f32, open: f32, damping: f32) -> Self {
        let stopped = ((hz / open).max(1.0).log2() / 0.6).clamp(0.0, 1.0);
        let between = |ends: (f32, f32)| ends.0 * (ends.1 / ends.0).powf(stopped);
        Self {
            air: between(AIR[body]),
            // Neutral where the control rests.
            bending: between(BENDING[body]) * 4.0_f32.powf(damping - 0.3),
        }
    }

    /// The same string with a hand on it that ends the note in `release` seconds.
    pub(super) fn released(self, release: f32) -> Self {
        Self {
            // Sixty decibels of an amplitude that falls as half of this by the second.
            air: self.air.max(13.815_5 / release.max(0.01)),
            ..self
        }
    }

    /// The pole and the gain of the low-pass at the bridge that make a loop at `hz`, run at
    /// `rate` and losing `nut` at its other end, lose this much of its first partial and of
    /// one well above it.
    pub(super) fn filter(self, hz: f32, rate: f32, nut: f32) -> (f32, f32) {
        // Two nearly equal gains are taken from each other: not for single precision.
        let (hz, rate, nut) = (f64::from(hz), f64::from(rate), f64::from(nut));
        let (air, bending) = (f64::from(self.air), f64::from(self.bending));
        let pi = std::f64::consts::PI;
        let high = (0.2 * rate / hz).floor().clamp(2.0, 16.0);
        let kept = |partial: f64| (-pi * partial * bending - air / (2.0 * hz)).exp() / nut;
        let turn = 2.0 * pi * hz / rate;
        let (low_cos, high_cos) = (turn.cos(), (high * turn).cos());
        let (low, top) = (kept(1.0).powi(2), kept(high).powi(2));
        let middle = (low * low_cos - top * high_cos) / (low - top);
        let pole = middle - (middle * middle - 1.0).max(0.0).sqrt();
        let passed = (1.0 - pole) / (1.0 - 2.0 * pole * low_cos + pole * pole).sqrt();
        (pole as f32, (kept(1.0) / passed).min(0.999_99) as f32)
    }
}

/// How much brighter than an acoustic string's the bowed string is at `velocity`: darker below
/// a *piano*, where a bare string otherwise sounds its octave, and twice as bright from *forte*.
pub(super) fn brightness(velocity: f32) -> f32 {
    if velocity < 0.35 {
        0.7 + 0.3 * ((velocity - 0.05) / 0.30).max(0.0)
    } else {
        1.0 + ((velocity - 0.35) / 0.35).min(1.0)
    }
}

/// How much heavier, on the Bow Pressure control's scale, a soft stroke is played.
pub(super) fn firmness(velocity: f32) -> f32 {
    0.3 * ((0.4 - velocity) / 0.35).clamp(0.0, 1.0)
}

/// How much more than under an acoustic instrument the arm wavers on `body` at `velocity`.
pub(super) fn unsteady(body: usize, velocity: f32) -> f32 {
    let under_way = ((velocity - 0.05) / 0.30).clamp(0.0, 1.0);
    UNSTEADY_SOFTLY + (UNSTEADY[body] - UNSTEADY_SOFTLY) * under_way
}

/// The controls of the pickup's preamplifier.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Preamp {
    /// How much of what is heard is the simulated body.
    pub(super) blend: f32,
    /// Where the pickup's bottom is lost, in hertz.
    pub(super) low_cut: f32,
    pub(super) bass_db: f32,
    pub(super) treble_db: f32,
}

/// The preamplifier's bass and treble controls turn about these, in hertz.
const BASS_HZ: f32 = 150.0;
const TREBLE_HZ: f32 = 3_000.0;
/// Where the pickup's top is lost, in hertz.
const TOP_HZ: f32 = 5_000.0;
/// The time constant a preamplifier control moves to where it was put with, in seconds.
const FOLLOW_SECONDS: f32 = 0.010;

/// A one-pole filter by the trapezoidal rule: what it passes below its corner. What it holds
/// back is the input less that.
#[derive(Clone, Copy, Debug, Default)]
struct OnePole(f32);

impl OnePole {
    #[inline]
    fn low(&mut self, input: f32, share: f32) -> f32 {
        let step = (input - self.0) * share;
        let low = self.0 + step;
        self.0 = low + step;
        low
    }

    fn share(hz: f32, rate: f32) -> f32 {
        let turn = (PI * hz.min(0.45 * rate) / rate).tan();
        turn / (1.0 + turn)
    }
}

/// One signal's way through the pickup and its preamplifier.
#[derive(Clone, Copy, Debug)]
struct Channel {
    cut: OnePole,
    top: Biquad,
    bass: OnePole,
    treble: OnePole,
}

/// The pickup of an electric instrument.
#[derive(Clone, Debug)]
pub(super) struct Pickup {
    rate: f32,
    channels: [Channel; 2],
    now: Preamp,
    /// The corners' shares, and what each shelf adds of what is on its side.
    cut: f32,
    bass: (f32, f32),
    treble: (f32, f32),
    follow: f32,
    /// How the blend moves over the tick, to end where the controls have it.
    blend: f32,
    blend_step: f32,
    heard: bool,
    awake: bool,
}

impl Default for Pickup {
    fn default() -> Self {
        Self {
            rate: 48_000.0,
            channels: [Channel {
                cut: OnePole::default(),
                top: Biquad::new(BiquadCoefficients::identity()),
                bass: OnePole::default(),
                treble: OnePole::default(),
            }; 2],
            now: Preamp::default(),
            cut: 0.0,
            bass: (0.0, 0.0),
            treble: (0.0, 0.0),
            follow: 1.0,
            blend: 0.0,
            blend_step: 0.0,
            heard: false,
            awake: false,
        }
    }
}

impl Pickup {
    pub(super) fn prepare(&mut self, rate: f32) {
        self.rate = rate;
        self.follow = 1.0 - (-(TICK as f32) / (FOLLOW_SECONDS * rate)).exp();
        let top = BiquadCoefficients::lowpass(
            f64::from(rate),
            TOP_HZ.min(0.45 * rate),
            std::f32::consts::FRAC_1_SQRT_2,
        );
        for channel in &mut self.channels {
            channel.top = Biquad::new(top);
        }
        self.bass.0 = OnePole::share(BASS_HZ, rate);
        self.treble.0 = OnePole::share(TREBLE_HZ, rate);
        self.now.low_cut = 0.0;
    }

    /// Silences the pickup and puts its controls straight to `wanted`.
    pub(super) fn reset(&mut self, wanted: Preamp) {
        self.rest();
        self.set(wanted);
        self.blend = wanted.blend;
        self.blend_step = 0.0;
    }

    fn rest(&mut self) {
        for channel in &mut self.channels {
            channel.cut = OnePole::default();
            channel.bass = OnePole::default();
            channel.treble = OnePole::default();
            channel.top.reset();
        }
        self.awake = false;
    }

    fn set(&mut self, now: Preamp) {
        if now == self.now {
            return;
        }
        let shelf = |db: f32| 10.0_f32.powf(db / 20.0) - 1.0;
        self.cut = OnePole::share(now.low_cut, self.rate);
        self.bass.1 = shelf(now.bass_db);
        self.treble.1 = shelf(now.treble_db);
        self.now = now;
    }

    /// Moves the controls toward `wanted`, once a control tick: at once when the instrument is
    /// `silent`, and otherwise over a hundredth of a second.
    pub(super) fn tick(&mut self, wanted: Preamp, silent: bool) {
        if !std::mem::take(&mut self.heard) && self.awake {
            let most = self
                .channels
                .iter()
                .flat_map(|channel| [channel.cut.0, channel.bass.0, channel.treble.0])
                .fold(0.0_f32, |most, state| most.max(state.abs()));
            if most < 1.0e-9 {
                self.rest();
            }
        }
        let from = self.now;
        // Close enough is there: an exponential never arrives.
        let toward = |from: f32, to: f32, near: f32| {
            if silent || (to - from).abs() < near {
                to
            } else {
                from + (to - from) * self.follow
            }
        };
        let now = Preamp {
            blend: toward(from.blend, wanted.blend, 1.0e-3),
            low_cut: toward(from.low_cut, wanted.low_cut, 0.1),
            bass_db: toward(from.bass_db, wanted.bass_db, 0.01),
            treble_db: toward(from.treble_db, wanted.treble_db, 0.01),
        };
        self.blend = if silent { now.blend } else { from.blend };
        self.blend_step = (now.blend - self.blend) / TICK as f32;
        self.set(now);
    }

    /// How much of the simulated body is heard on each of the next `frames` samples.
    pub(super) fn blends(&mut self, frames: usize) -> [f32; TICK] {
        let mut blends = [0.0; TICK];
        for blend in &mut blends[..frames] {
            self.blend += self.blend_step;
            *blend = self.blend;
        }
        blends
    }

    /// Passes what the bridges press on the pickup, middle and side, through it in place.
    pub(super) fn process(&mut self, bus: &mut [[f32; TICK]; 2], frames: usize) {
        if bus
            .iter()
            .any(|signal| signal[..frames].iter().any(|sample| *sample != 0.0))
        {
            self.heard = true;
            self.awake = true;
        }
        if !self.awake {
            return;
        }
        for (channel, signal) in self.channels.iter_mut().zip(bus) {
            for sample in &mut signal[..frames] {
                let cut = *sample - channel.cut.low(*sample, self.cut);
                let topped = channel.top.process_sample(cut);
                let low = topped + self.bass.1 * channel.bass.low(topped, self.bass.0);
                *sample = low + self.treble.1 * (low - channel.treble.low(low, self.treble.0));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::goertzel;

    #[test]
    fn a_free_strings_loop_loses_what_the_string_does() {
        // One trip through the loop's filter and nut, against `exp(-pi n bending - air / 2f)`.
        for rate in [44_100.0_f32, 48_000.0, 96_000.0, 192_000.0] {
            for (body, open) in [(0, 196.0_f32), (1, 130.81), (2, 65.41), (3, 41.2)] {
                for semitones in [0, 3, 7, 24] {
                    let hz = open * (semitones as f32 / 12.0).exp2();
                    let loss = Loss::new(body, hz, open, 0.3);
                    let (pole, bridge) = loss.filter(hz, rate, 0.997);
                    assert!((0.0..1.0).contains(&pole) && 0.997 * bridge < 1.0);
                    let turn = std::f32::consts::TAU * hz / rate;
                    let kept = 0.997 * bridge * super::super::lowpass_gain(pole, turn);
                    let wanted = (-PI * loss.bending - loss.air / (2.0 * hz)).exp();
                    let off = (kept.ln() / wanted.ln() - 1.0).abs();
                    assert!(off < 0.02, "body {body} at {hz} Hz, {rate}: {off}");
                }
            }
        }
    }

    #[test]
    fn the_pickup_loses_its_bottom_and_top_and_its_shelves_turn_the_ends() {
        let level = |preamp: Preamp, hz: f64| {
            let mut pickup = Pickup::default();
            pickup.prepare(48_000.0);
            pickup.reset(preamp);
            let mut out = Vec::new();
            for block in 0..48_000 / TICK {
                let mut bus = [[0.0; TICK]; 2];
                for (n, sample) in bus[0].iter_mut().enumerate() {
                    let at = (block * TICK + n) as f64 / 48_000.0;
                    *sample = (std::f64::consts::TAU * hz * at).sin() as f32;
                }
                pickup.process(&mut bus, TICK);
                out.extend_from_slice(&bus[0]);
            }
            20.0 * goertzel(&out[24_000..], 48_000.0, hz).log10()
        };
        let flat = Preamp {
            blend: 0.0,
            low_cut: 240.0,
            bass_db: 0.0,
            treble_db: 0.0,
        };
        assert!((level(flat, 240.0) + 3.01).abs() < 0.1);
        assert!((level(flat, 5_000.0) + 3.01).abs() < 0.1);
        assert!(level(flat, 1_000.0).abs() < 0.4);
        assert!(level(flat, 60.0) < -12.0);
        let turned = Preamp {
            bass_db: 12.0,
            treble_db: -12.0,
            ..flat
        };
        assert!((level(turned, 40.0) - level(flat, 40.0) - 12.0).abs() < 1.0);
        // A first-order shelf two octaves past its corner is still on its way.
        let top = level(turned, 12_000.0) - level(flat, 12_000.0);
        assert!((-12.0..-7.5).contains(&top), "{top}");
        // And neither leaves the middle quite alone.
        assert!((level(turned, 700.0) - level(flat, 700.0)).abs() < 2.5);
    }
}
