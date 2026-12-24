//! The mute a player puts on the bridge: a weight on a springy, lossy foot.
//!
//! A bridge moves under the strings' force as readily as the body behind it lets it, which is
//! its admittance: a few named peaks low down and an even crowd above them. A mute clamped to
//! it has to be moved as well. Where the mute is stiffly held it is only more weight, and the
//! bridge moves less; near the note its weight and the body's own springiness ring together,
//! and there the bridge moves *more*; and far above, the mute's foot gives way and lets the
//! bridge go on without it. So a mute raises the lowest octave a little, takes out the middle
//! and gives some of the top back. No low-pass does that.
//!
//! The strings' force goes in and what is left of it for the body comes out, so this stands
//! between the strings and the body filter. The two sides, the bridge as thirty-two modes and
//! the mute as a mass on a spring and a damper, are each a straight line between force and
//! velocity within one sample, and the sample is where the lines cross. Both are passive in
//! discrete time too, so nothing here can grow at any rate or weight.
//!
//! The violin's numbers are fitted to published measurements of five mutes on one violin
//! (Zenodo record 15109018). The other three bodies' are not measurements: their admittances are
//! read from published curves, and their light and concert mutes are scaled to veil them as
//! much as the violin's veils the violin.

use std::f32::consts::{PI, TAU};

use super::super::TICK;

const LANES: usize = 8;
const GROUPS: usize = 4;
const MODES: usize = LANES * GROUPS;
type Lanes = [[f32; LANES]; GROUPS];

/// Seconds a mute takes to go on or come off. A practice mute takes fifteen decibels, and over a
/// third of this the last of them went two and a half to the millisecond.
const FADE: f32 = 0.060;
/// What a bank's motion has to have fallen under before it is put to rest.
const STILL: f32 = 1.0e-9;

/// Which mute is on the bridge.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Kind {
    #[default]
    Off,
    Concert,
    Practice,
    Light,
}

impl Kind {
    pub(super) fn from_value(value: f32) -> Self {
        match value.round() as i32 {
            i32::MIN..=0 => Self::Off,
            1 => Self::Concert,
            2 => Self::Practice,
            _ => Self::Light,
        }
    }
}

/// How readily a body's bridge moves: peaks of `(hertz, decibels re 1 m/s/N, Q)`, and above
/// them a crowd evenly spaced from the last of them to `top`, as high as `plot` has it there.
struct Mobility {
    /// The held instrument as a whole, broad and weak. Without it a heavy mute rings on the
    /// body's stiffness alone, and booms under the lowest notes.
    held: f32,
    named: &'static [(f32, f32, f32)],
    top: f32,
    plot: &'static [(f32, f32)],
}

const MOBILITY: [Mobility; 4] = [
    Mobility {
        held: 165.0,
        named: &[
            (278.0, -37.2, 22.4),
            (360.0, -34.4, 25.2),
            (456.0, -24.4, 30.8),
            (536.0, -14.9, 39.2),
            (710.0, -30.1, 39.2),
            (845.0, -26.0, 39.2),
            (980.0, -22.9, 36.4),
        ],
        top: 9_000.0,
        plot: &[
            (1_100.0, -30.4),
            (1_500.0, -26.8),
            (2_300.0, -22.0),
            (3_200.0, -27.3),
            (5_000.0, -35.2),
            (9_000.0, -42.1),
        ],
    },
    Mobility {
        held: 94.0,
        named: &[
            (158.0, -38.0, 20.0),
            (232.0, -34.0, 20.0),
            (312.0, -30.0, 20.0),
            (412.0, -21.0, 20.0),
            (525.0, -22.0, 22.0),
            (660.0, -30.0, 28.0),
            (840.0, -30.0, 31.0),
        ],
        top: 7_000.0,
        plot: &[
            (940.0, -32.0),
            (1_400.0, -36.0),
            (2_000.0, -31.0),
            (3_000.0, -34.0),
            (5_000.0, -40.0),
        ],
    },
    Mobility {
        held: 57.0,
        named: &[
            (96.0, -38.0, 20.0),
            (136.0, -35.0, 22.0),
            (178.0, -28.0, 25.0),
            (245.0, -36.0, 28.0),
            (345.0, -29.0, 31.0),
            (470.0, -31.0, 34.0),
        ],
        top: 5_500.0,
        plot: &[
            (540.0, -33.0),
            (1_000.0, -41.0),
            (1_400.0, -46.0),
            (2_150.0, -39.0),
            (4_000.0, -47.0),
        ],
    },
    Mobility {
        held: 36.0,
        named: &[
            (60.0, -42.0, 20.0),
            (92.0, -32.0, 20.0),
            (128.0, -33.0, 20.0),
            (180.0, -35.0, 22.0),
            (265.0, -38.0, 25.0),
        ],
        top: 3_600.0,
        plot: &[
            (310.0, -38.0),
            (700.0, -44.0),
            (1_000.0, -50.0),
            (1_400.0, -45.0),
            (2_800.0, -54.0),
        ],
    },
];

/// A mute: its mass in kilograms, its foot's stiffness in newtons a metre and loss in
/// kilograms a second, and how much of the strings' force goes by it. The masses are about
/// twice the real ones: a real bridge rocks, and this one only moves up and down.
type Weight = (f32, f32, f32, f32);

/// The violin's concert, practice and light mutes, in [`Kind`]'s order.
const WEIGHTS: [Weight; 3] = [
    (0.013_22, 9.42e4, 41.1, 0.049),
    (0.115_4, 1.033e6, 135.0, 0.113),
    (0.001_276, 2.04e5, 17.5, -0.136),
];
/// What each body's mute has of the violin's mass, stiffness and loss, and what its practice
/// mute has of the mass.
const SCALES: [(f32, f32, f32, f32); 4] = [
    (1.0, 1.0, 1.0, 1.0),
    (1.8, 1.4, 1.3, 1.8),
    (8.0, 2.0, 5.0, 5.8),
    (20.0, 2.5, 9.0, 14.5),
];

fn weight(body: usize, kind: usize) -> Weight {
    let (mass, stiffness, loss, by) = WEIGHTS[kind];
    let (m, k, r, practice) = SCALES[body];
    let m = if kind == 1 { practice } else { m };
    (mass * m, stiffness * k, loss * r, by)
}

impl Mobility {
    /// Every mode as `(hertz, admittance at its peak, Q)`.
    fn modes(&self) -> [(f32, f32, f32); MODES] {
        let gain = |db: f32| 10.0_f32.powf(db / 20.0);
        let mut modes = [(self.held, gain(-48.0), 0.7); MODES];
        for (mode, (hz, db, q)) in modes[1..].iter_mut().zip(self.named) {
            *mode = (*hz, gain(*db), *q);
        }
        let crowd = &mut modes[1 + self.named.len()..];
        let first = self.named.last().map_or(self.held, |mode| mode.0) * 1.09;
        let ratio = (self.top / first).powf(1.0 / (crowd.len() - 1) as f32);
        let q = 1.0 / (0.8 * (ratio - 1.0));
        for (index, mode) in crowd.iter_mut().enumerate() {
            let hz = first * ratio.powi(index as i32);
            *mode = (hz, gain(self.level(hz)), q);
        }
        modes
    }

    /// The crowd's level at `hz` in decibels, along straight lines over log frequency.
    fn level(&self, hz: f32) -> f32 {
        let after = self.plot.partition_point(|point| point.0 < hz);
        let last = self.plot.len() - 1;
        let (low, high) = (
            self.plot[after.saturating_sub(1)],
            self.plot[after.min(last)],
        );
        if low.0 >= high.0 {
            return low.1;
        }
        low.1 + (high.1 - low.1) * (hz / low.0).ln() / (high.0 / low.0).ln()
    }
}

/// A body's bridge at one sample rate: how each mode turns, and how much it moves the bridge.
#[derive(Clone, Copy, Debug, Default)]
struct Bridge {
    cosine: Lanes,
    sine: Lanes,
    share: Lanes,
    /// Half the shares together: how far a force moves the bridge within its own sample.
    at_once: f32,
}

impl Bridge {
    fn new(mobility: &Mobility, rate: f32) -> Self {
        let mut bridge = Self::default();
        for (index, (hz, admittance, q)) in mobility.modes().into_iter().enumerate() {
            if hz >= 0.45 * rate {
                continue;
            }
            let (group, lane) = (index / LANES, index % LANES);
            let radius = (-PI * hz / q / rate).exp();
            let (sine, cosine) = (TAU * hz / rate).sin_cos();
            bridge.cosine[group][lane] = radius * cosine;
            bridge.sine[group][lane] = radius * sine;
            bridge.share[group][lane] = admittance * TAU * hz / q / rate;
        }
        bridge.at_once = 0.5 * bridge.share.iter().flatten().sum::<f32>();
        bridge
    }
}

/// A mute at one sample rate, on one body.
#[derive(Clone, Copy, Debug, Default)]
struct Load {
    /// Half a sample, in seconds, and that over the mass.
    half: f32,
    inertia: f32,
    /// What the foot's stretch gives, over what it gives within the sample.
    stiffness: f32,
    /// The force the mute takes for each unit of the bridge's velocity within the sample.
    impedance: f32,
    /// One over what the two sides' lines close on each other by.
    crossing: f32,
    by: f32,
}

impl Load {
    fn new((mass, stiffness, loss, by): Weight, at_once: f32, rate: f32) -> Self {
        let half = 0.5 / rate;
        let foot = loss + stiffness * half;
        let inertia = half / mass;
        let impedance = 1.0 / (1.0 / foot + inertia);
        Self {
            half,
            inertia,
            stiffness: stiffness / foot,
            impedance,
            crossing: 1.0 / (1.0 + at_once * impedance),
            by,
        }
    }
}

/// One signal's bridge and mute in motion.
#[derive(Clone, Copy, Debug, Default)]
struct Bank {
    re: Lanes,
    im: Lanes,
    /// The force left to the bridge last sample, not yet put into its modes.
    push: f32,
    /// The bridge's velocity, the mute's, how far the foot is stretched, and the force on it.
    bridge: f32,
    mute: f32,
    stretch: f32,
    taken: f32,
    awake: bool,
    heard: bool,
}

impl Bank {
    #[inline]
    fn next(&mut self, bridge: &Bridge, load: &Load, force: f32) -> f32 {
        let mut moving = [0.0_f32; LANES];
        let state = self.re.iter_mut().zip(self.im.iter_mut());
        let turns = bridge.cosine.iter().zip(&bridge.sine).zip(&bridge.share);
        for ((re, im), ((cosine, sine), share)) in state.zip(turns) {
            for lane in 0..LANES {
                let pushed = re[lane] + self.push;
                re[lane] = cosine[lane] * pushed - sine[lane] * im[lane];
                im[lane] = sine[lane] * pushed + cosine[lane] * im[lane];
                moving[lane] += share[lane] * re[lane];
            }
        }
        let ringing: f32 = moving.iter().sum();
        // The mute's line is `taken = impedance * velocity + offset`.
        let stretching = self.stretch + load.half * (self.bridge - self.mute);
        let offset =
            (load.stiffness * stretching - self.mute - load.inertia * self.taken) * load.impedance;
        let velocity = (bridge.at_once * (force - offset) + ringing) * load.crossing;
        let taken = load.impedance * velocity + offset;
        let mute = self.mute + load.inertia * (taken + self.taken);
        self.stretch = stretching + load.half * (velocity - mute);
        self.bridge = velocity;
        self.mute = mute;
        self.taken = taken;
        self.push = force - taken;
        self.push + load.by * force
    }

    /// Looks at a bank no force has reached for a tick, and stops it once it has rung out.
    fn settle(&mut self) {
        if std::mem::take(&mut self.heard) || !self.awake {
            return;
        }
        let mut most = self.taken.abs().max(self.push.abs());
        for value in self.re.iter_mut().chain(self.im.iter_mut()).flatten() {
            if value.abs() < 1.0e-20 {
                // Long before its arithmetic would slow to a crawl.
                *value = 0.0;
            }
            most = most.max(value.abs());
        }
        if most < STILL {
            *self = Self::default();
        }
    }
}

/// The mute of a whole instrument: every body's bridge, and what is on it.
#[derive(Clone, Debug, Default)]
pub(super) struct Sordino {
    bridges: [Bridge; 4],
    loads: [[Load; 3]; 4],
    banks: [[Bank; 2]; 4],
    /// The mute the banks are carrying, how much of it is heard, and which way that is going.
    on: Kind,
    mix: f32,
    step: f32,
    rising: bool,
}

impl Sordino {
    pub(super) fn prepare(&mut self, rate: f32) {
        for (body, (bridge, loads)) in self.bridges.iter_mut().zip(&mut self.loads).enumerate() {
            *bridge = Bridge::new(&MOBILITY[body], rate);
            for (kind, load) in loads.iter_mut().enumerate() {
                *load = Load::new(weight(body, kind), bridge.at_once, rate);
            }
        }
        self.step = 1.0 / (FADE * rate).max(1.0);
    }

    /// Silences the banks, with `wanted` on the bridge from the first note.
    pub(super) fn reset(&mut self, wanted: Kind) {
        self.banks = Default::default();
        self.on = wanted;
        self.rising = wanted != Kind::Off;
        self.mix = f32::from(u8::from(self.rising));
    }

    /// Puts `wanted` on, once a control tick: at once when the instrument is `silent`, and
    /// otherwise by fading out whatever is on and then fading it in.
    pub(super) fn tick(&mut self, wanted: Kind, silent: bool) {
        for bank in self.banks.iter_mut().flatten() {
            bank.settle();
        }
        if wanted == self.on {
            self.rising = wanted != Kind::Off;
        } else if self.mix == 0.0 || (silent && self.banks.iter().flatten().all(|b| !b.awake)) {
            self.reset(wanted);
            if !silent {
                self.mix = 0.0;
            }
        } else {
            self.rising = false;
        }
    }

    /// Passes the strings' force on each body, the first `frames` of its middle and side,
    /// through that body's muted bridge in place.
    pub(super) fn process(&mut self, buses: &mut [[[f32; TICK]; 2]; 4], frames: usize) {
        if self.on == Kind::Off {
            return;
        }
        let mut mixes = [0.0_f32; TICK];
        let step = if self.rising { self.step } else { -self.step };
        for mix in &mut mixes[..frames] {
            self.mix = (self.mix + step).clamp(0.0, 1.0);
            *mix = self.mix;
        }
        let kind = self.on as usize - 1;
        let bodies = self.banks.iter_mut().zip(buses.iter_mut());
        for ((banks, bus), (bridge, loads)) in bodies.zip(self.bridges.iter().zip(&self.loads)) {
            for (bank, signal) in banks.iter_mut().zip(bus.iter_mut()) {
                let signal = &mut signal[..frames];
                if signal.iter().any(|sample| *sample != 0.0) {
                    bank.awake = true;
                    bank.heard = true;
                }
                if !bank.awake {
                    continue;
                }
                for (sample, mix) in signal.iter_mut().zip(&mixes) {
                    let muted = bank.next(bridge, &loads[kind], *sample);
                    *sample += mix * (muted - *sample);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::goertzel;

    /// What the formula says a mute lets through at `hz`: `1 / (1 + Z Y)` and what goes by it.
    fn formula(body: usize, kind: usize, hz: f64) -> f64 {
        let (mut re, mut im) = (0.0, 0.0);
        for (at, admittance, q) in MOBILITY[body].modes() {
            let (at, admittance, q) = (f64::from(at), f64::from(admittance), f64::from(q));
            let off = q * (hz / at - at / hz);
            re += admittance / (1.0 + off * off);
            im -= admittance * off / (1.0 + off * off);
        }
        let (mass, stiffness, loss, by) = weight(body, kind);
        let turn = std::f64::consts::TAU * hz;
        let (loss, reactance) = (f64::from(loss), -f64::from(stiffness) / turn);
        let foot = loss * loss + reactance * reactance;
        // The mass and the foot in series: one over the sum of their mobilities.
        let (a, b) = (
            loss / foot,
            -reactance / foot - 1.0 / (turn * f64::from(mass)),
        );
        let norm = a * a + b * b;
        let (zr, zi) = (a / norm, -b / norm);
        let (dr, di) = (1.0 + zr * re - zi * im, zr * im + zi * re);
        let size = dr * dr + di * di;
        (dr / size + f64::from(by)).hypot(di / size)
    }

    #[test]
    fn the_stepped_bridge_answers_as_the_formula_says_at_every_rate() {
        for rate in [44_100.0_f32, 48_000.0, 96_000.0, 192_000.0] {
            for body in 0..4 {
                for (kind, on) in [Kind::Concert, Kind::Practice, Kind::Light]
                    .into_iter()
                    .enumerate()
                {
                    let mut sordino = Sordino::default();
                    sordino.prepare(rate);
                    sordino.reset(on);
                    let mut heard = Vec::new();
                    for block in 0..rate as usize / 2 / TICK {
                        let mut buses = [[[0.0; TICK]; 2]; 4];
                        buses[body][0][0] = f32::from(u8::from(block == 0));
                        sordino.process(&mut buses, TICK);
                        heard.extend_from_slice(&buses[body][0]);
                    }
                    let lowest = f64::from(MOBILITY[body].named[0].0) * 0.7;
                    let whole = heard.len() as f64 / 2.0;
                    let mut errors: Vec<f64> = (0..200)
                        .map(|n| lowest + (7_000.0 - lowest) * f64::from(n) / 199.0)
                        .map(|hz| {
                            let got = goertzel(&heard, f64::from(rate), hz) * whole;
                            20.0 * (got / formula(body, kind, hz)).log10().abs()
                        })
                        .collect();
                    errors.sort_by(f64::total_cmp);
                    assert!(
                        errors[100] < 0.3 && errors[190] < 1.0,
                        "{on:?} on body {body} at {rate}: median {:.2} dB, {:.2} at the 95th of a hundred",
                        errors[100],
                        errors[190],
                    );
                }
            }
        }
    }

    #[test]
    fn an_absurd_blow_dies_away_and_leaves_the_bridge_at_rest() {
        for on in [Kind::Concert, Kind::Practice, Kind::Light] {
            let mut sordino = Sordino::default();
            sordino.prepare(48_000.0);
            sordino.reset(on);
            for block in 0..48_000 * 8 / TICK {
                let mut buses = [[[0.0; TICK]; 2]; 4];
                if block < 100 {
                    buses.iter_mut().for_each(|bus| bus[0] = [1.0e6; TICK]);
                }
                sordino.tick(on, false);
                sordino.process(&mut buses, TICK);
                assert!(buses.iter().flatten().flatten().all(|s| s.is_finite()));
            }
            assert!(sordino.banks.iter().flatten().all(|bank| !bank.awake));
        }
    }
}
