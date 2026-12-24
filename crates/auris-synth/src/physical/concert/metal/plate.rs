//! A large thin plate struck hard enough that its modes stop being independent.
//!
//! A tam-tam's beater is soft and reaches nothing above a hundred hertz or so. What is heard a
//! third of a second later, up to several kilohertz, was never struck: the plate bends by more
//! than its own thickness, its modes push each other, and energy is handed up the spectrum. How
//! fast depends on how much of it there is, squared, which is why a tam-tam opens late, why a
//! soft stroke never opens at all, and why one already warm opens sooner.
//!
//! Solving that mode by mode costs hundreds of times what an instrument may. Averaged over the
//! modes of a band it is a diffusion of energy along the frequency axis whose coefficient grows
//! with the energy itself (Humbert, Josserand, Touzé and Cadot 2016), and that is what is solved
//! here, every few milliseconds, on [`BANDS`] bands. Two banks of phasors make it audible: the
//! lowest modes one by one, struck at the exact sample and then held at the level of their band,
//! and above them a fixed set of lines whose gains follow their band. Energy pouring through a
//! band stirs the phases of its lines, which is the dense roar of the first second; as it dries
//! up they settle into the separate lines of the tail.

use std::f32::consts::{PI, TAU};

use super::tables::*;
use crate::physical::TICK;
use crate::physical::body::seeded;
use crate::physical::rotors::{LANES, Lane, Rotors, decay_rate};

const BANDS: usize = 56;
const LOWEST: f64 = 40.0;
const HIGHEST: f64 = 20_000.0;
/// Least energy density a band can hold: no band ever reaches zero or the denormal range.
const REST: f64 = 1.0e-22;
/// Seconds between two steps of the transport.
const STEP: f64 = 0.002_667;
/// Room for the modes kept one by one, and for the lines above them in groups of [`LANES`].
const MODES: usize = 64;
const GROUPS: usize = 81;
/// The same at draft quality.
const DRAFT_MODES: usize = 32;
const DRAFT_GROUPS: usize = 48;
/// Lines are evenly spaced up to here and then in even steps of pitch, 300 of them to the top.
const KNEE: f64 = 6_000.0;
const TOP: f64 = 18_000.0;
const LINES_ABOVE: usize = 300;
/// Hertz between two lines below the knee.
const LINE_SPACING: f64 = 16.0;
/// Gains under this are silence.
const SILENT: f32 = 1.0e-7;
/// Settings of the bloom control at which the stretch of the hardest stroke is worked out.
const BLOOMS: usize = 17;

type Bands = [f64; BANDS];

/// A number from the bell curve, the same for the same two arguments everywhere.
pub(super) fn normal(seed: u32, index: u32) -> f32 {
    let radius = (-2.0 * (1.0 - seeded(seed, 2 * index)).ln()).sqrt();
    radius * (TAU * seeded(seed, 2 * index + 1)).cos()
}

/// The frequency axis, in radians per second but for `hz`.
#[derive(Clone, Debug)]
struct Axis {
    edge: [f64; BANDS + 1],
    centre: Bands,
    width: Bands,
    hz: Bands,
}

impl Axis {
    fn new() -> Self {
        let turn = std::f64::consts::TAU;
        let edge = std::array::from_fn(|n| {
            turn * LOWEST * (HIGHEST / LOWEST).powf(n as f64 / BANDS as f64)
        });
        let centre: Bands = std::array::from_fn(|n: usize| {
            let edge: &[f64; BANDS + 1] = &edge;
            (edge[n] * edge[n + 1]).sqrt()
        });
        Self {
            width: std::array::from_fn(|n| edge[n + 1] - edge[n]),
            hz: centre.map(|w| w / turn),
            centre,
            edge,
        }
    }

    /// Joules a square metre over the whole axis.
    fn total(&self, energy: &Bands) -> f64 {
        energy.iter().zip(&self.width).map(|(e, d)| e * d).sum()
    }

    /// What crosses the edge below band `above`, for each unit of the slope across it.
    fn conductance(&self, energy: &Bands, above: usize, strength: f64, quiet: f64) -> f64 {
        let mean = 0.5 * (energy[above - 1] + energy[above]);
        strength * self.edge[above] * (mean * mean + quiet * mean)
            / (self.centre[above] - self.centre[above - 1])
    }

    /// Moves `energy` on by `seconds`. The coefficient is taken from the last pass and the flux
    /// from this one, so the matrix has an inverse that is nowhere negative and no larger than
    /// one: whatever the energy, the coefficient or the step, nothing can grow or go negative.
    fn step(&self, energy: &mut Bands, loss: &Bands, strength: f64, quiet: f64, seconds: f64) {
        let mut guess = *energy;
        for _ in 0..2 {
            let mut upper = [0.0; BANDS];
            let mut right = [0.0; BANDS];
            // What crosses the edge below, how much of it stays here, and what came with it.
            let (mut below, mut stays, mut came) = (0.0, 0.0, 0.0);
            for n in 0..BANDS {
                let above = if n + 1 < BANDS {
                    seconds * self.conductance(&guess, n + 1, strength, quiet)
                } else {
                    0.0
                };
                // Nothing is ever subtracted, so nothing is lost to rounding.
                let own = (1.0 + 2.0 * seconds * loss[n]) * self.width[n] + below * stays;
                let pivot = own + above;
                upper[n] = above / pivot;
                right[n] = (energy[n] * self.width[n] + below * came) / pivot;
                (below, stays, came) = (above, own / pivot, right[n]);
            }
            guess[BANDS - 1] = right[BANDS - 1];
            for n in (0..BANDS - 1).rev() {
                guess[n] = right[n] + upper[n] * guess[n + 1];
            }
        }
        // `max` also takes the number when the other side is not one.
        *energy = guess.map(|e| e.max(REST));
    }

    /// The spectrum as it is heard. The equation has a sharp front where a real plate's falls
    /// away exponentially.
    fn heard(&self, energy: &Bands) -> Bands {
        let most = 0.95 * self.total(energy);
        let mut sum = 0.0;
        let front = (0..BANDS)
            .find(|&n| {
                sum += energy[n] * self.width[n];
                sum >= most
            })
            .unwrap_or(BANDS - 1);
        let mut out = *energy;
        for n in front + 1..BANDS {
            let past = (self.hz[n] - self.hz[front]) / (TAIL * self.hz[front]);
            out[n] = out[n].max(energy[front] * (-past).exp());
        }
        out
    }

    /// Energy density of a stroke of `joules` that reaches up to `cutoff` hertz.
    fn blow(&self, size: &Size, joules: f64, cutoff: f64) -> Bands {
        let shape = self
            .hz
            .map(|hz| 1.0 / (1.0 + (hz / cutoff).powf(size.slope)));
        let scale = joules / size.area / self.total(&shape);
        shape.map(|s| s * scale)
    }

    /// Mean square slope of the plate, which is what stretches it.
    fn stretch(&self, energy: &Bands) -> f64 {
        let each = energy.iter().zip(&self.width).zip(&self.centre);
        each.map(|((e, d), w)| e * d / w).sum()
    }
}

/// A mode kept by itself.
#[derive(Clone, Copy, Debug)]
struct Mode {
    hz: f64,
    band: usize,
    /// Its amplitude for the root of its band's energy density, and how it is heard.
    share: f32,
    ear: f32,
}

/// Eight lines from all over the spectrum, as they never change.
#[derive(Clone, Copy, Debug, Default)]
struct Lines {
    cosine: Lane,
    sine: Lane,
    /// Amplitude for the root of the energy density where the line is.
    weight: Lane,
    /// The band under it, and how far it is on the way to the next.
    band: [u8; LANES],
    along: Lane,
    begins: [Lane; 2],
    lean: f32,
}

/// The same eight as they move.
#[derive(Clone, Copy, Debug, Default)]
struct Moving {
    re: Lane,
    im: Lane,
    cosine: Lane,
    sine: Lane,
    gain: Lane,
    slide: Lane,
    heard: bool,
}

/// One size at one quality, worked out before anything sounds.
#[derive(Clone, Debug)]
struct Cast {
    modes: Vec<Mode>,
    lines: Vec<Lines>,
    /// Loss of each band's amplitude, in nepers a second.
    loss: Bands,
    /// Power heard for each unit of each band's energy density.
    ear: Bands,
    /// Stretch of the hardest stroke 50 ms on, for each setting of bloom.
    stretch: [f64; BLOOMS],
    /// Samples between two steps of the transport.
    step: usize,
}

impl Cast {
    fn new(axis: &Axis, size: &Size, cast: u32, draft: bool, rate: f64) -> Self {
        let (most, groups) = if draft {
            (DRAFT_MODES, DRAFT_GROUPS)
        } else {
            (MODES, GROUPS)
        };
        let heard = |hz: f64| {
            let octave = (hz as f32 / HEARD_AT[0]).log2().clamp(0.0, 8.0);
            let below = (octave as usize).min(7);
            let level = size.heard[below]
                + (size.heard[below + 1] - size.heard[below]) * (octave - below as f32);
            10.0_f32.powf(level / 20.0)
        };
        // Where `hz` is among the centres of the bands.
        let place = |hz: f64| {
            let above = axis.hz.iter().position(|centre| *centre > hz);
            let below = above.unwrap_or(BANDS).saturating_sub(1).min(BANDS - 2);
            let along = (hz / axis.hz[below]).ln() / (axis.hz[below + 1] / axis.hz[below]).ln();
            (below, along.clamp(0.0, 1.0) as f32)
        };
        let audible = |hz: f64| if hz < 0.45 * rate { 1.0 } else { 0.0 };
        let ear = std::array::from_fn(|n| {
            let weight = f64::from(heard(axis.hz[n]));
            0.5 * weight * weight * axis.width[n] / std::f64::consts::TAU
        });

        let mut hz: Vec<f64> = size.modes.to_vec();
        while let Some(last) = hz.last().copied()
            && last < size.split
            && hz.len() < most
        {
            let uneven = 0.4 + 1.2 * f64::from(seeded(cast ^ 0x10, hz.len() as u32));
            hz.push(last + size.spacing * uneven);
        }
        let strengths: Vec<f32> = (0..hz.len())
            .map(|n| 10.0_f32.powf(MODE_SPREAD * normal(cast ^ 0x20, n as u32) / 20.0))
            .collect();
        let even = level(&strengths);
        let modes: Vec<Mode> = (0..hz.len())
            .map(|n| {
                let (low, high) = (n.saturating_sub(1), (n + 1).min(hz.len() - 1));
                let gap = (hz[high] - hz[low]) / (high - low) as f64;
                let sign = if seeded(cast ^ 0x30, n as u32) < 0.75 {
                    1.0
                } else {
                    -1.0
                };
                Mode {
                    hz: hz[n],
                    band: axis.edge[1..BANDS]
                        .iter()
                        .filter(|edge| **edge <= std::f64::consts::TAU * hz[n])
                        .count(),
                    share: strengths[n] / even * (gap as f32).sqrt(),
                    ear: sign * heard(hz[n]) * audible(hz[n]),
                }
            })
            .collect();

        // The lines begin where the modes end, and at draft quality stand further apart.
        let thin = groups as f64 / GROUPS as f64;
        let start = hz.last().copied().unwrap_or(size.split);
        let above = (LINES_ABOVE as f64 * thin) as usize;
        let below = ((KNEE - start) / LINE_SPACING * thin) as usize;
        let below = below.min(groups * LANES - above);
        let cell = |n: usize| {
            if n <= below {
                start + (KNEE - start) * n as f64 / below as f64
            } else {
                KNEE * (TOP / KNEE).powf((n - below) as f64 / above as f64)
            }
        };
        let count = below + above;
        let weights: Vec<f32> = (0..count)
            .map(|n| 10.0_f32.powf(LINE_SPREAD * normal(cast ^ 0x40, n as u32) / 20.0))
            .collect();
        let even = level(&weights);
        let mut lines = vec![Lines::default(); groups];
        for (n, weight) in weights.iter().enumerate() {
            // Each group holds lines from the whole spectrum: neighbours lean differently.
            let (group, lane) = (&mut lines[n % groups], n / groups);
            let width = cell(n + 1) - cell(n);
            let hz = cell(n) + width * f64::from(0.05 + 0.9 * seeded(cast ^ 0x50, n as u32));
            let (sine, cosine) = (std::f64::consts::TAU * hz / rate).sin_cos();
            let phase = TAU * seeded(cast ^ 0x60, n as u32);
            let (band, along) = place(hz);
            group.cosine[lane] = cosine as f32;
            group.sine[lane] = sine as f32;
            group.weight[lane] = weight / even * (width as f32).sqrt() * heard(hz) * audible(hz);
            group.band[lane] = band as u8;
            group.along[lane] = along;
            group.begins[0][lane] = phase.cos();
            group.begins[1][lane] = phase.sin();
        }
        for (n, group) in lines.iter_mut().enumerate() {
            group.lean = LEAN * (2.0 * seeded(cast ^ 0x70, n as u32) - 1.0);
        }

        let (at_1k, power, longest) = size.rings;
        let loss = axis.hz.map(|hz| {
            let seconds = (at_1k * (hz / 1_000.0).powf(-power)).min(longest);
            f64::from(decay_rate(seconds as f32))
        });
        let ticks = (if draft { 2.0 * STEP } else { STEP }) * rate / TICK as f64;
        let step = TICK * (ticks.round() as usize).max(1);
        let seconds = step as f64 / rate;
        let stretch = std::array::from_fn(|n| {
            let mut energy = axis.blow(size, size.energy.0, size.cutoff.0);
            let strength = strength(size, n as f64 / (BLOOMS - 1) as f64);
            for _ in 0..(0.05 / seconds) as usize {
                axis.step(&mut energy, &loss, strength, size.quiet, seconds);
            }
            axis.stretch(&energy)
        });
        Self {
            modes,
            lines,
            loss,
            ear,
            stretch,
            step,
        }
    }
}

/// Root mean square.
fn level(values: &[f32]) -> f32 {
    (values.iter().map(|x| x * x).sum::<f32>() / values.len().max(1) as f32).sqrt()
}

/// How strongly the bands of `size` exchange energy: a thin plate far more than a thick one,
/// which is what `bloom` from nought to one makes of it.
fn strength(size: &Size, bloom: f64) -> f64 {
    let thick = size.thickness.powi(3) * DENSITY;
    COUPLING / (thick * thick) * 64.0_f64.powf(2.0 * (bloom - 0.5))
}

/// A stroke: its energy in joules, how high its beater reaches in hertz, and what is random
/// about it.
#[derive(Clone, Copy, Debug)]
pub(super) struct Stroke {
    pub joules: f64,
    pub cutoff: f64,
    pub seed: u32,
}

/// The plate. Asleep until it is struck.
pub(super) struct Plate {
    axis: Axis,
    rate: f64,
    /// Medium and large, each at full and at draft quality.
    casts: Vec<Cast>,
    size: usize,
    cast: usize,
    awake: bool,
    energy: Bands,
    /// The same as it is heard, and what it stirs the lines with.
    out: Bands,
    modes: Rotors,
    lines: [Moving; GROUPS],
    random: [u32; LANES],
    /// Samples to the next step of the transport, and to the end of a stroke's own rise.
    until: usize,
    rise: usize,
    bloom: f64,
    /// Losses on top of the plate's own: the damping control's, and a hand's, which is on its
    /// way to a target.
    damping: f64,
    hand: f64,
    grip: f64,
    /// How loud a roll's expression says the plate really is, against what it holds.
    colour: f64,
    loudness: f32,
}

impl Plate {
    pub(super) fn new() -> Self {
        Self {
            axis: Axis::new(),
            rate: 48_000.0,
            casts: Vec::new(),
            size: 0,
            cast: 0,
            awake: false,
            energy: [REST; BANDS],
            out: [REST; BANDS],
            modes: Rotors::default(),
            lines: [Moving::default(); GROUPS],
            random: [1; LANES],
            until: TICK,
            rise: 0,
            bloom: 0.5,
            damping: 0.0,
            hand: 0.0,
            grip: 0.0,
            colour: 1.0,
            loudness: 0.0,
        }
    }

    /// Works out every size at every quality. The only method that allocates.
    pub(super) fn prepare(&mut self, rate: f32) {
        self.prepare_cast(rate, CAST);
    }

    pub(super) fn prepare_cast(&mut self, rate: f32, cast: u32) {
        self.rate = f64::from(rate);
        self.casts = SIZES
            .iter()
            .flat_map(|size| [false, true].map(|draft| (size, draft)))
            .map(|(size, draft)| Cast::new(&self.axis, size, cast, draft, self.rate))
            .collect();
        self.modes.prepare(MODES);
        self.reset();
    }

    pub(super) fn reset(&mut self) {
        self.random = std::array::from_fn(|n| 0x9E37_79B9_u32.wrapping_mul(2 * n as u32 + 1));
        self.sleep();
    }

    /// Stops everything where it is.
    pub(super) fn sleep(&mut self) {
        self.awake = false;
        self.energy = [REST; BANDS];
        self.modes.clear();
        self.lines = [Moving::default(); GROUPS];
        (self.hand, self.grip) = (0.0, 0.0);
        self.colour = 1.0;
        self.rise = 0;
        self.loudness = 0.0;
    }

    pub(super) fn is_awake(&self) -> bool {
        self.awake
    }

    /// Whether a stroke is still on its way in.
    pub(super) fn is_struck(&self) -> bool {
        self.rise > 0
    }

    /// Which size it is, and what that is made of.
    pub(super) fn number(&self) -> usize {
        self.size
    }

    pub(super) fn size(&self) -> &'static Size {
        &SIZES[self.size]
    }

    /// Makes a sleeping plate `size`, medium (0) or large (1), ready to be struck.
    pub(super) fn wake(&mut self, size: usize, draft: bool) {
        let size = size.min(SIZES.len() - 1);
        let cast = 2 * size + usize::from(draft);
        let Some(table) = self.casts.get(cast) else {
            return;
        };
        (self.size, self.cast) = (size, cast);
        self.modes.set_len(table.modes.len());
        for (n, mode) in table.modes.iter().enumerate() {
            self.modes.set(
                n,
                crate::physical::rotors::Rotor {
                    listen_im: mode.ear,
                    ..Default::default()
                },
            );
        }
        for (moving, lines) in self.lines.iter_mut().zip(&table.lines) {
            *moving = Moving {
                re: lines.begins[0],
                im: lines.begins[1],
                cosine: lines.cosine,
                sine: lines.sine,
                ..Moving::default()
            };
        }
        self.until = table.step;
        self.awake = true;
        self.steer_modes();
    }

    /// Thinner and faster, or thicker and slower.
    pub(super) fn set_bloom(&mut self, bloom: f32) {
        self.bloom = f64::from(bloom);
    }

    /// Extra loss from the damping control, in nepers a second.
    pub(super) fn set_damping(&mut self, nepers: f32) {
        self.damping = f64::from(nepers);
    }

    /// Lays a hand on the plate that takes `nepers` a second, at once or as fast as a hand
    /// comes; none lets it go again.
    pub(super) fn hold(&mut self, nepers: f32, at_once: bool) {
        self.grip = f64::from(nepers);
        if at_once {
            self.hand = self.grip;
        }
    }

    /// The plate sounds `colour` times what its state says, and behaves as one that does.
    pub(super) fn set_colour(&mut self, colour: f32) {
        self.colour = f64::from(colour);
    }

    /// Scales everything that rings by `factor`.
    pub(super) fn rescale(&mut self, factor: f32) {
        for energy in self.energy.iter_mut().chain(&mut self.out) {
            *energy *= f64::from(factor * factor);
        }
        for n in 0..self.modes.capacity() {
            let (re, im) = self.modes.at(n);
            if (re, im) != (0.0, 0.0) {
                self.modes.place(n, re * factor, im * factor);
            }
        }
        for moving in &mut self.lines {
            for value in moving.gain.iter_mut().chain(&mut moving.slide) {
                *value *= factor;
            }
        }
        self.loudness *= factor;
    }

    /// Adds a stroke to whatever rings.
    pub(super) fn strike(&mut self, stroke: Stroke) {
        let Some(cast) = self.casts.get(self.cast).filter(|_| self.awake) else {
            return;
        };
        let blow = self.axis.blow(self.size(), stroke.joules, stroke.cutoff);
        for (energy, blow) in self.energy.iter_mut().zip(&blow) {
            *energy += blow;
        }
        for (n, mode) in cast.modes.iter().enumerate() {
            let push = mode.share * blow[mode.band].sqrt() as f32;
            let sign = if seeded(stroke.seed ^ 0x51, n as u32) < 0.5 {
                -1.0
            } else {
                1.0
            };
            let (re, im) = self.modes.at(n);
            self.modes.place(n, re + sign * push, im);
        }
        // A pulse that reaches no higher than the cutoff lasts this long.
        self.rise = ((0.72 / stroke.cutoff).max(0.000_5) * self.rate) as usize;
        self.steer_lines(self.rise, false);
    }

    /// Samples until something other than ringing is due.
    pub(super) fn until(&self) -> usize {
        if self.rise > 0 {
            self.until.min(self.rise)
        } else {
            self.until
        }
    }

    /// Rings for `mid.len()` samples, no more than [`Plate::until`] or [`TICK`], adding to
    /// `mid` and, as far as each line leans, to `lean`. Returns whether the transport moved on.
    pub(super) fn ring(&mut self, mid: &mut [f32], lean: &mut [f32]) -> bool {
        let frames = mid.len().min(TICK);
        let mut heard = [[0.0_f32; LANES]; TICK];
        let mut leant = [[0.0_f32; LANES]; TICK];
        for (moving, lines) in self
            .lines
            .iter_mut()
            .zip(
                self.casts
                    .get(self.cast)
                    .map_or(&[][..], |cast| &cast.lines),
            )
            .filter(|(moving, _)| moving.heard)
        {
            // Copies the compiler can keep in registers.
            let Moving {
                mut re,
                mut im,
                cosine,
                sine,
                mut gain,
                slide,
                ..
            } = *moving;
            for (heard, leant) in heard[..frames].iter_mut().zip(&mut leant) {
                for lane in 0..LANES {
                    let turned = cosine[lane] * re[lane] - sine[lane] * im[lane];
                    im[lane] = sine[lane] * re[lane] + cosine[lane] * im[lane];
                    re[lane] = turned;
                    gain[lane] += slide[lane];
                    let sound = gain[lane] * im[lane];
                    heard[lane] += sound;
                    leant[lane] += lines.lean * sound;
                }
            }
            (moving.re, moving.im, moving.gain) = (re, im, gain);
        }
        self.modes.ring(&mut mid[..frames]);
        for ((mid, lean), (heard, leant)) in mid.iter_mut().zip(lean).zip(heard.iter().zip(&leant))
        {
            *mid += heard.iter().sum::<f32>();
            *lean += leant.iter().sum::<f32>();
        }
        if self.rise > 0 {
            self.rise -= frames;
            if self.rise == 0 {
                for moving in &mut self.lines {
                    moving.slide = [0.0; LANES];
                }
            }
        }
        self.until -= frames;
        if self.until == 0 {
            self.step();
            return true;
        }
        false
    }

    /// One step of the transport, and everything that follows it set going towards the new
    /// levels.
    fn step(&mut self) {
        let Some(cast) = self.casts.get(self.cast) else {
            return;
        };
        self.until = cast.step;
        self.rise = 0;
        let seconds = cast.step as f64 / self.rate;
        // A hand comes down in 30 ms and lifts in 5.
        let most = seconds
            * if self.grip > self.hand {
                10.0 / 0.030
            } else {
                10.0 / 0.005
            };
        self.hand += (self.grip - self.hand).clamp(-most, most);
        let loss = self.loss();
        let (strength, quiet) = self.exchange();
        self.axis
            .step(&mut self.energy, &loss, strength, quiet, seconds);
        self.steer_modes();
        self.steer_lines(self.until, true);
    }

    fn loss(&self) -> Bands {
        let extra = self.damping + self.hand;
        self.casts
            .get(self.cast)
            .map_or([0.0; BANDS], |cast| cast.loss.map(|loss| loss + extra))
    }

    /// Strength of the exchange and the energy under which it stops falling. A plate that is
    /// really `colour` times as loud as its state exchanges as one that loud does.
    fn exchange(&self) -> (f64, f64) {
        let loud = self.colour * self.colour;
        (
            strength(self.size(), self.bloom) * loud * loud,
            self.size().quiet / loud,
        )
    }

    /// Turns every low mode towards the level of its band over the next step, at the pitch the
    /// plate's stretch gives it.
    fn steer_modes(&mut self) {
        let loss = self.loss();
        let Some(cast) = self.casts.get(self.cast) else {
            return;
        };
        let at = self.bloom.clamp(0.0, 1.0) * (BLOOMS - 1) as f64;
        let below = (at as usize).min(BLOOMS - 2);
        let full = cast.stretch[below]
            * (cast.stretch[below + 1] / cast.stretch[below]).powf(at - below as f64);
        let stretch = self.colour * self.colour * self.axis.stretch(&self.energy) / full;
        let bent = 1.0 + self.size().glide * stretch.min(1.5);
        for (n, mode) in cast.modes.iter().enumerate() {
            let (re, im) = self.modes.at(n);
            let now = f64::from(re.hypot(im));
            let want = f64::from(mode.share) * self.energy[mode.band].sqrt();
            let radius = if now > 1.0e-3 * want {
                (want / now).powf(1.0 / cast.step as f64)
            } else {
                (-loss[mode.band] / self.rate).exp()
            };
            let (sine, cosine) = (std::f64::consts::TAU * mode.hz * bent / self.rate).sin_cos();
            self.modes
                .turn(n, (radius * cosine) as f32, (radius * sine) as f32);
        }
    }

    /// Aims every line's gain at its band's level, to arrive in `samples`; at a step of the
    /// transport also gives every phase its share of the stirring.
    fn steer_lines(&mut self, samples: usize, stir: bool) {
        let (strength, quiet) = self.exchange();
        let Some(cast) = self.casts.get(self.cast) else {
            return;
        };
        let axis = &self.axis;
        self.out = axis.heard(&self.energy);
        let power: f64 = self.out.iter().zip(&cast.ear).map(|(e, ear)| e * ear).sum();
        self.loudness = power.sqrt() as f32;
        let out = self.out.map(|e| e as f32);
        let seconds = cast.step as f64 / self.rate;
        let mut stirred = [0.0_f32; BANDS];
        if stir {
            for n in 1..BANDS {
                let (below, here) = (self.energy[n - 1], self.energy[n]);
                if here > 10.0 * REST {
                    let inflow =
                        axis.conductance(&self.energy, n, strength, quiet) * (below - here);
                    let renewed = (inflow.max(0.0) / (here * axis.width[n])).min(STIR_LIMIT);
                    // Uniform twice over has a variance of a sixth.
                    let spread = (6.0 * 2.0 * STIR * renewed * seconds).sqrt();
                    stirred[n] = (spread / cast.step as f64) as f32;
                }
            }
        }
        let each = 1.0 / samples.max(1) as f32;
        for (moving, lines) in self.lines.iter_mut().zip(&cast.lines) {
            let mut most = 0.0_f32;
            for lane in 0..LANES {
                let band = usize::from(lines.band[lane]).min(BANDS - 2);
                let here = out[band] + (out[band + 1] - out[band]) * lines.along[lane];
                let target = here.max(0.0).sqrt() * lines.weight[lane];
                moving.slide[lane] = (target - moving.gain[lane]) * each;
                most = most.max(target).max(moving.gain[lane]);
            }
            moving.heard = most > SILENT;
            if !moving.heard {
                moving.gain = [0.0; LANES];
                moving.slide = [0.0; LANES];
            }
            if !stir {
                continue;
            }
            for lane in 0..LANES {
                let x = &mut self.random[lane];
                *x ^= *x << 13;
                *x ^= *x >> 17;
                *x ^= *x << 5;
                let uniform = (*x & 0xFFFF) as f32 + (*x >> 16) as f32;
                let turn = (uniform / 65_536.0 - 1.0) * stirred[usize::from(lines.band[lane])];
                let near = 1.0 - 0.5 * turn * turn;
                moving.cosine[lane] = lines.cosine[lane] * near - lines.sine[lane] * turn;
                moving.sine[lane] = lines.sine[lane] * near + lines.cosine[lane] * turn;
                // Back to unit size, where rounding and the short sine leave it.
                let (re, im) = (moving.re[lane], moving.im[lane]);
                let size = re * re + im * im;
                if (0.25..2.25).contains(&size) {
                    moving.re[lane] = re * (1.5 - 0.5 * size);
                    moving.im[lane] = im * (1.5 - 0.5 * size);
                } else {
                    (moving.re[lane], moving.im[lane]) = (1.0, 0.0);
                }
            }
        }
    }

    /// Root mean square of what is heard, before any trim.
    pub(super) fn loudness(&self) -> f32 {
        if self.awake { self.loudness } else { 0.0 }
    }

    /// Displacement of the `n`th mode and how far it swings.
    pub(super) fn mode(&self, n: usize) -> (f32, f32) {
        let (re, im) = self.modes.at(n);
        (im, re.hypot(im))
    }

    /// Displacement at a place on the plate, `radius` from nought to one: the lowest modes, each
    /// given a figure of a round plate in turn.
    pub(super) fn shape(&self, radius: f32, angle: f32) -> f32 {
        (0..12)
            .map(|n| {
                let lobes = 2 + n % 5;
                let figure = (lobes as f32 * angle + PI * 0.38 * n as f32).cos();
                self.mode(n).0 * radius.powi(lobes as i32) * figure
            })
            .sum()
    }
}

#[cfg(test)]
impl Plate {
    /// Where the `n`th mode now sounds, in hertz.
    pub(super) fn pitch(&self, n: usize) -> f64 {
        let (cosine, sine) = self.modes.pole(n);
        f64::from(sine).atan2(f64::from(cosine)) * self.rate / std::f64::consts::TAU
    }

    /// Energy density heard at `hz`.
    pub(super) fn heard_at(&self, hz: f64) -> f64 {
        let band = self.axis.hz.partition_point(|centre| *centre < hz);
        self.out[band.min(BANDS - 1)]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_transport_keeps_every_joule_and_never_goes_negative() {
        let axis = Axis::new();
        for size in &SIZES {
            for joules in [0.01, 1.0, 5_000.0] {
                for bloom in [0.0, 0.5, 1.0] {
                    let mut energy = axis.blow(size, joules, 100.0);
                    let before = axis.total(&energy);
                    assert!((before * size.area / joules - 1.0).abs() < 1.0e-12);
                    for _ in 0..200 {
                        let strength = strength(size, bloom);
                        axis.step(&mut energy, &[0.0; BANDS], strength, size.quiet, STEP);
                        assert!(energy.iter().all(|e| *e >= REST && e.is_finite()));
                    }
                    let kept = axis.total(&energy) / before;
                    assert!((kept - 1.0).abs() < 1.0e-12, "{kept}");
                }
            }
        }
    }

    #[test]
    fn every_low_mode_ends_a_step_at_the_level_of_its_band() {
        for size in 0..2 {
            for velocity in [0.2_f64, 0.55, 1.0] {
                let mut plate = Plate::new();
                plate.prepare(48_000.0);
                plate.wake(size, false);
                let made = plate.size();
                plate.strike(Stroke {
                    joules: made.energy.0 * velocity.powf(made.energy.1),
                    cutoff: made.cutoff.0,
                    seed: 3,
                });
                let (mut mid, mut lean) = ([0.0; TICK], [0.0; TICK]);
                for step in 1..1_870 {
                    // What the last step of the transport aimed the modes at.
                    let aim = plate.energy;
                    loop {
                        let count = plate.until().min(TICK);
                        if plate.ring(&mut mid[..count], &mut lean[..count]) {
                            break;
                        }
                    }
                    if step <= 18 {
                        continue;
                    }
                    for (n, mode) in plate.casts[plate.cast].modes.iter().enumerate() {
                        let want = f64::from(mode.share) * aim[mode.band].sqrt();
                        let off = 20.0 * (f64::from(plate.mode(n).1) / want).log10();
                        assert!(off.abs() < 0.5, "step {step} mode {n}: {off} dB");
                    }
                }
            }
        }
    }
}
