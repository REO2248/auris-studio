//! What a drum's skins and air do together, solved once and off the audio thread.
//!
//! Two problems live here side by side. [`HeadTable`] is one thin skin over one open column of
//! air: the timbales and the djembe. [`TwoHeads`] is two skins on one closed shell: the field and
//! tenor drums. They share the Bessel functions and the eigenvalue solver and nothing else, on
//! purpose: the second one's constants were fitted with its simpler air.
//!
//! Every vector is scaled to unit modal mass, so a mode's shape is per square root of a kilogram
//! and its phasor carries the square root of a joule.

use std::f64::consts::{LN_2, PI, TAU};
use std::sync::Arc;

use crate::physical::rotors::decay_rate;

/// Density of air in kilograms per cubic metre and the speed of sound in it, at 20 degrees.
const AIR: f64 = 1.204;
const SOUND: f64 = 343.2;
/// Density times the speed of sound squared, as the two-headed drums were fitted with it.
const CLOSED_AIR: f64 = 1.2 * 343.0 * 343.0;

/// Orders `J_0` to `J_25`: the most nodal diameters any head here has, and one more for its norm.
pub(super) const ORDERS: usize = 26;
/// Largest argument of the table; the largest zero in use is 43.0.
const REACH: f64 = 44.0;
/// Rows of the table for each unit of the argument. Linear between rows is good to 6e-5.
const DENSITY: f64 = 32.0;
/// Zeros with one nodal circle or more that a head's list is made of.
const CIRCLES: usize = 12;

/// Every order of the Bessel function of the first kind at `x`, by the downward recurrence,
/// which gives all of them in one pass and loses nothing at large arguments.
fn bessel(x: f64) -> [f64; ORDERS] {
    let mut orders = [0.0; ORDERS];
    if x < 1.0e-9 {
        orders[0] = 1.0;
        return orders;
    }
    let top = (ORDERS.max(x as usize) + 30) / 2 * 2;
    let (mut above, mut here, mut sum) = (0.0, 1.0e-200, 0.0);
    for order in (1..=top).rev() {
        if let Some(slot) = orders.get_mut(order) {
            *slot = here;
        }
        if order % 2 == 0 {
            sum += 2.0 * here;
        }
        (above, here) = (here, 2.0 * order as f64 / x * here - above);
        if here.abs() > 1.0e200 {
            for value in orders.iter_mut().chain([&mut above, &mut here, &mut sum]) {
                *value *= 1.0e-250;
            }
        }
    }
    orders[0] = here;
    sum += here;
    orders.map(|value| value / sum)
}

/// The Bessel functions by table, for the audio thread and for the integrals of `prepare`.
#[derive(Debug)]
pub(super) struct Bessel {
    rows: Vec<[f32; ORDERS]>,
}

impl Bessel {
    pub(super) fn new() -> Arc<Self> {
        let rows = (REACH * DENSITY) as usize + 2;
        Arc::new(Self {
            rows: (0..rows)
                .map(|row| bessel(row as f64 / DENSITY).map(|value| value as f32))
                .collect(),
        })
    }

    /// `J_order(x)`. An argument past the table is held at its end.
    pub(super) fn at(&self, order: usize, x: f32) -> f32 {
        debug_assert!((0.0..=REACH as f32).contains(&x), "J{order}({x})");
        let place = x.clamp(0.0, REACH as f32) * DENSITY as f32;
        let row = place as usize;
        let (low, high) = (self.rows[row][order], self.rows[row + 1][order]);
        low + (high - low) * (place - row as f32)
    }

    /// The first `count` zeros above zero of `J_order` that the table reaches.
    fn zeros(&self, order: usize, count: usize) -> Vec<f64> {
        let mut found = Vec::with_capacity(count);
        for (row, pair) in self.rows.windows(2).enumerate() {
            if pair[0][order] * pair[1][order] < 0.0 && found.len() < count {
                let (mut low, mut high) = (row as f64 / DENSITY, (row + 1) as f64 / DENSITY);
                let sign = f64::from(pair[0][order]);
                for _ in 0..24 {
                    let middle = 0.5 * (low + high);
                    if bessel(middle)[order] * sign > 0.0 {
                        low = middle;
                    } else {
                        high = middle;
                    }
                }
                found.push(0.5 * (low + high));
            }
        }
        found
    }
}

/// The eigenvalues of a symmetric matrix from the smallest up, and its unit eigenvectors, one
/// after another, by cyclic Jacobi rotations.
fn eigen(mut a: Vec<f64>, n: usize) -> (Vec<f64>, Vec<f64>) {
    let mut v = vec![0.0; n * n];
    for i in 0..n {
        v[i * n + i] = 1.0;
    }
    let size: f64 = a.iter().map(|value| value * value).sum();
    for _ in 0..30 {
        let off: f64 = (0..n)
            .flat_map(|p| (p + 1..n).map(move |q| (p, q)))
            .map(|(p, q)| a[p * n + q] * a[p * n + q])
            .sum();
        if off <= 1.0e-26 * size {
            break;
        }
        for p in 0..n {
            for q in p + 1..n {
                let g = a[p * n + q];
                if g == 0.0 {
                    continue;
                }
                let theta = (a[q * n + q] - a[p * n + p]) / (2.0 * g);
                let t = theta.signum() / (theta.abs() + (theta * theta + 1.0).sqrt());
                let c = 1.0 / (t * t + 1.0).sqrt();
                let s = t * c;
                for i in 0..n {
                    let (x, y) = (a[i * n + p], a[i * n + q]);
                    (a[i * n + p], a[i * n + q]) = (c * x - s * y, s * x + c * y);
                }
                for i in 0..n {
                    let (x, y) = (a[p * n + i], a[q * n + i]);
                    (a[p * n + i], a[q * n + i]) = (c * x - s * y, s * x + c * y);
                    let (x, y) = (v[p * n + i], v[q * n + i]);
                    (v[p * n + i], v[q * n + i]) = (c * x - s * y, s * x + c * y);
                }
            }
        }
    }
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|p, q| a[p * n + p].total_cmp(&a[q * n + q]));
    let values = order.iter().map(|p| a[p * n + p]).collect();
    let vectors = order
        .iter()
        .flat_map(|p| v[p * n..(p + 1) * n].iter().copied())
        .collect();
    (values, vectors)
}

/// A cubic through two values with two slopes, `x` of the way from the first to the second.
fn hermite(x: f32, values: (f32, f32), slopes: (f32, f32)) -> f32 {
    let (square, cube) = (x * x, x * x * x);
    values.0
        + (3.0 * square - 2.0 * cube) * (values.1 - values.0)
        + (cube - 2.0 * square + x) * slopes.0
        + (cube - square) * slopes.1
}

// ---------------------------------------------------------------------------------------------
// One skin over an open column of air.

/// Nodal diameters of the bank. Modes with more are 47 dB and further below the loudest.
pub(super) const DIAMETERS: usize = 12;
/// Shapes of the skin without a nodal diameter that couple to the air.
pub(super) const ROUND: usize = 8;
/// Pieces of the air column.
const PIECES: usize = 16;
const COUPLED: usize = ROUND + PIECES;
/// Steps of the tuning, a semitone apart, and the one at rest.
const STEPS: usize = 11;
const REST: usize = STEPS / 2;
/// Nothing above this is worth a phasor.
const CEILING: f64 = 9_000.0;
/// Places in radius and angle at which a mode is heard by the microphone.
const RINGS: usize = 16;
const SPOKES: usize = 32;

/// Air carried outside and inside by the lowest modes, in radii: diameters, circles, the sum.
const CARRIED: [(usize, usize, f64); 7] = [
    (1, 1, 0.330 + 0.418),
    (2, 1, 0.226 + 0.261),
    (3, 1, 0.175 + 0.194),
    (4, 1, 0.144 + 0.156),
    (5, 1, 0.122 + 0.131),
    (1, 2, 0.170 + 0.205),
    (2, 2, 0.134 + 0.151),
];

/// First zeros of the derivatives of `J_1` to `J_11`: where a duct begins to carry a mode.
const DUCT: [f64; DIAMETERS - 1] = [
    1.841_2, 3.054_2, 4.201_2, 5.317_6, 6.415_6, 7.501_3, 8.577_8, 9.647_4, 10.711_4, 11.770_9,
    12.826_5,
];

/// One thin head over one open air column.
#[derive(Debug)]
pub(super) struct OpenHead {
    /// Metres.
    pub radius: f64,
    /// Kilograms per square metre.
    pub density: f64,
    /// Newtons per metre of the skin's resistance to being stretched.
    pub stretch: f64,
    /// Radius of the bore at distances from the head, both in metres.
    pub bore: &'static [(f64, f64)],
    /// End correction of the open mouth, in radii.
    pub mouth: f64,
    /// Which of the modes without a nodal diameter carries the note.
    pub note: usize,
    /// What the skin loses inside itself: nepers per second over 6.9 at rest, and per square
    /// hertz.
    pub loss: [f64; 2],
    /// Sound lost to the air by the modes without a diameter, over what the formula gives.
    pub radiation: f64,
    /// Seconds in which the air alone falls 60 dB.
    pub air_seconds: f64,
    /// How often the mouth is heard: twice with a floor under it.
    pub floor: f64,
    /// The microphone, in metres: along the side of the hand, across it, above the head.
    pub mic: [f64; 3],
    /// Tension in newtons per metre at -5 to 5 semitones.
    pub tension: [f64; STEPS],
}

/// The modes without a nodal diameter at one tension.
struct Axial {
    hz: Vec<f64>,
    /// Head coefficients and volumes along the bore of one mode after another.
    vectors: Vec<f64>,
    /// How much of each mode's stiffness is the tension of the head.
    share: Vec<f64>,
}

/// The coupled masses and springs of a head's round modes and its air, but for the tension.
struct Column {
    mass: Vec<f64>,
    /// Lower triangle of the Cholesky factor of `mass`.
    lower: Vec<f64>,
    air: Vec<f64>,
    /// Stiffness of each head shape per newton per metre of tension.
    taut: [f64; ROUND],
    /// Volume each head shape moves.
    volume: [f64; ROUND],
    length: f64,
}

impl Column {
    fn new(head: &OpenHead, zeros: &[f64]) -> Self {
        let n = COUPLED;
        let (a, area) = (head.radius, PI * head.radius * head.radius);
        let slope = |zero: f64| bessel(zero)[1];
        let volume = std::array::from_fn(|s| 2.0 * area * slope(zeros[s]) / zeros[s]);
        let size: [f64; ROUND] = std::array::from_fn(|s| area * slope(zeros[s]).powi(2));
        let mut mass = vec![0.0; n * n];
        let mut air = vec![0.0; n * n];
        for s in 0..ROUND {
            let carried = [0.746, 0.262, 0.152]
                .get(s)
                .copied()
                .unwrap_or(1.0 / zeros[s]);
            mass[s * n + s] = (head.density + AIR * a * carried) * size[s];
        }
        // Volume `0` is what the head pushes; the others are unknowns of their own.
        let members = |node: usize| -> Vec<(usize, f64)> {
            match node {
                0 => volume.iter().copied().enumerate().collect(),
                _ => vec![(ROUND + node - 1, 1.0)],
            }
        };
        let join = |matrix: &mut [f64], p: usize, q: usize, value: f64| {
            for (i, x) in members(p) {
                for (j, y) in members(q) {
                    matrix[i * n + j] += value * x * y;
                }
            }
        };
        let length = head.bore.last().map_or(0.0, |end| end.0);
        let piece = length / PIECES as f64;
        for node in 0..PIECES {
            let radius = bore_radius(head.bore, (node as f64 + 0.5) * piece);
            let across = PI * radius * radius;
            let (inert, stiff) = (AIR * piece / across, AIR * SOUND * SOUND / (across * piece));
            for (p, q) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
                let same = p == q;
                let share = if same { 5.0 / 12.0 } else { 1.0 / 12.0 };
                join(&mut mass, node + p, node + q, inert * share);
                join(
                    &mut air,
                    node + p,
                    node + q,
                    if same { stiff } else { -stiff },
                );
            }
        }
        let end = head.bore.last().map_or(a, |end| end.1);
        mass[n * n - 1] += AIR * head.mouth / (PI * end);
        let mut lower = mass.clone();
        for i in 0..n {
            for j in 0..=i {
                let sum: f64 = (0..j).map(|k| lower[i * n + k] * lower[j * n + k]).sum();
                let rest = lower[i * n + j] - sum;
                lower[i * n + j] = if i == j {
                    rest.sqrt()
                } else {
                    rest / lower[j * n + j]
                };
            }
        }
        Self {
            mass,
            lower,
            air,
            taut: std::array::from_fn(|s| (zeros[s] / a).powi(2) * size[s]),
            volume,
            length,
        }
    }

    fn solve(&self, tension: f64) -> Axial {
        let n = COUPLED;
        let mut reduced = self.air.clone();
        for s in 0..ROUND {
            reduced[s * n + s] += tension * self.taut[s];
        }
        // L^-1 K, then the same from the other side.
        for _ in 0..2 {
            for column in 0..n {
                for i in 0..n {
                    let sum: f64 = (0..i)
                        .map(|k| self.lower[i * n + k] * reduced[k * n + column])
                        .sum();
                    reduced[i * n + column] =
                        (reduced[i * n + column] - sum) / self.lower[i * n + i];
                }
            }
            for i in 0..n {
                for j in 0..i {
                    reduced.swap(i * n + j, j * n + i);
                }
            }
        }
        let (values, mut vectors) = eigen(reduced, n);
        for vector in vectors.chunks_mut(n) {
            for i in (0..n).rev() {
                let sum: f64 = (i + 1..n).map(|k| self.lower[k * n + i] * vector[k]).sum();
                vector[i] = (vector[i] - sum) / self.lower[i * n + i];
            }
        }
        let share = values
            .iter()
            .zip(vectors.chunks(n))
            .map(|(value, vector)| {
                let head: f64 = (0..ROUND)
                    .map(|s| tension * self.taut[s] * vector[s] * vector[s])
                    .sum();
                head / value
            })
            .collect();
        Axial {
            hz: values.iter().map(|w| w.max(0.0).sqrt() / TAU).collect(),
            vectors,
            share,
        }
    }

    /// The mass-weighted product of two mode vectors: one for a mode with itself.
    fn overlap(&self, a: &[f64], b: &[f64]) -> f64 {
        let row = |i: usize| -> f64 {
            (0..COUPLED)
                .map(|j| self.mass[i * COUPLED + j] * b[j])
                .sum()
        };
        (0..COUPLED).map(|i| a[i] * row(i)).sum()
    }
}

fn bore_radius(bore: &[(f64, f64)], x: f64) -> f64 {
    bore.windows(2)
        .find(|pair| x <= pair[1].0)
        .map_or(bore[bore.len() - 1].1, |pair| {
            let along = (x - pair[0].0) / (pair[1].0 - pair[0].0);
            pair[0].1 + along * (pair[1].1 - pair[0].1)
        })
}

/// What a head does at one tuning, between the modes of [`HeadTable`].
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct ModeAt {
    pub hz: f32,
    pub nepers: f32,
    /// How much of the mode's stiffness is the tension of the head.
    pub share: f32,
    /// Weights of the two halves of the phasor in the pressure at the microphone.
    pub listen_re: f32,
    pub listen_im: f32,
}

#[derive(Clone, Copy, Debug)]
enum Shape {
    /// No nodal diameter: a mixture of round shapes that changes with the tuning.
    Round,
    /// `diameters`, the zero at the rim and one over the root of the modal mass.
    Split { zero: f32, size: f32 },
}

#[derive(Clone, Copy, Debug, Default)]
struct Step {
    ln_hz: f32,
    /// Of `ln_hz`, for a semitone.
    slope: f32,
    share: f32,
    radiated: f32,
    /// Pressure at the microphone for a unit of acceleration, in phase and a quarter late.
    heard: [f32; 2],
    round: [f32; ROUND],
}

#[derive(Clone, Debug)]
struct Mode {
    diameters: usize,
    shape: Shape,
    steps: [Step; STEPS],
}

/// The modes of an [`OpenHead`] at every tuning, lowest first.
#[derive(Clone, Debug)]
pub(super) struct HeadTable {
    bessel: Arc<Bessel>,
    round: [f32; ROUND],
    modes: Vec<Mode>,
    loss: [f32; 2],
    air: f32,
    /// Logarithm of the tension and its slope for a semitone.
    tension: [(f32, f32); STEPS],
    /// The head's stretch over the energy in it, before the tension is known.
    stretch: f32,
}

/// The place of a tuning among the steps, held inside them.
fn between(semitones: f32) -> (usize, f32) {
    let place = (semitones + REST as f32).clamp(0.0, (STEPS - 1) as f32);
    let step = (place as usize).min(STEPS - 2);
    (step, place - step as f32)
}

impl HeadTable {
    /// Solves `head` and keeps its lowest `modes`. Allocates: only from `prepare`.
    pub(super) fn solve(head: &OpenHead, modes: usize, bessel_table: &Arc<Bessel>) -> Self {
        let zeros: Vec<Vec<f64>> = (0..DIAMETERS)
            .map(|order| bessel_table.zeros(order, CIRCLES))
            .collect();
        let column = Column::new(head, &zeros[0]);
        let axial = head.tension.map(|tension| column.solve(tension));
        let note_share = axial[REST].share[head.note];
        let note_hz = axial[REST].hz[head.note];
        let tension: [(f32, f32); STEPS] = std::array::from_fn(|step| {
            let reached = 12.0 * (axial[step].hz[head.note] / note_hz).log2();
            // Where the air holds the head the note stops short, and the tension runs on along
            // the limit it was given.
            let share = if (reached - (step as f64 - REST as f64)).abs() < 0.02 {
                axial[step].share[head.note]
            } else {
                note_share / 1.35
            };
            (head.tension[step].ln() as f32, (LN_2 / 6.0 / share) as f32)
        });
        let ear = Microphone::new(head, column.length);

        let mut list: Vec<Mode> = Vec::new();
        for index in 0..COUPLED {
            let mut steps = [Step::default(); STEPS];
            let mut turned = [1.0; STEPS];
            let vector = |step: usize| &axial[step].vectors[index * COUPLED..][..COUPLED];
            for step in 1..STEPS {
                turned[step] =
                    turned[step - 1] * column.overlap(vector(step - 1), vector(step)).signum();
            }
            for (step, slot) in steps.iter_mut().enumerate() {
                let own: Vec<f64> = vector(step).iter().map(|v| v * turned[step]).collect();
                let (hz, share) = (axial[step].hz[index], axial[step].share[index]);
                let k = TAU * hz / SOUND;
                let top: f64 = (0..ROUND).map(|s| column.volume[s] * own[s]).sum();
                let bottom = own[COUPLED - 1];
                let span = k * column.length;
                let apart = if span > 1.0e-6 {
                    span.sin() / span
                } else {
                    1.0
                };
                let radiated = head.radiation * AIR * SOUND * k * k / (8.0 * PI)
                    * (top * top + bottom * bottom - 2.0 * top * bottom * apart);
                let radial = |r: f64| -> f64 {
                    (0..ROUND)
                        .map(|s| own[s] * f64::from(bessel_table.at(0, (zeros[0][s] * r) as f32)))
                        .sum()
                };
                *slot = Step {
                    ln_hz: hz.ln() as f32,
                    slope: 0.5 * share as f32 * tension[step].1,
                    share: share as f32,
                    radiated: radiated.min(600.0) as f32,
                    heard: ear.hear(k, 0, radial, bottom),
                    round: std::array::from_fn(|s| own[s] as f32),
                };
            }
            list.push(Mode {
                diameters: 0,
                shape: Shape::Round,
                steps,
            });
        }
        for (diameters, zeros) in zeros.iter().enumerate().skip(1) {
            for (circle, zero) in zeros.iter().copied().enumerate() {
                let carried = CARRIED
                    .iter()
                    .find(|row| (row.0, row.1) == (diameters, circle + 1))
                    .map_or(2.0 * (1.0 + 1.0 / zero) / zero, |row| row.2);
                let density = head.density + AIR * head.radius * carried;
                let area = PI * head.radius * head.radius;
                let mass = 0.5 * density * area * bessel(zero)[diameters + 1].powi(2);
                let size = 1.0 / mass.sqrt();
                let hz = |step: usize| {
                    zero / (TAU * head.radius) * (head.tension[step] / density).sqrt()
                };
                if hz(REST) >= CEILING {
                    continue;
                }
                let steps = std::array::from_fn(|step| {
                    let k = TAU * hz(step) / SOUND;
                    let mut radiated =
                        radiated_aside(bessel_table, (diameters, zero), head.radius, k, mass);
                    if circle == 0 {
                        radiated *=
                            open_back(diameters, k * head.radius, column.length / head.radius);
                    }
                    let radial =
                        |r: f64| size * f64::from(bessel_table.at(diameters, (zero * r) as f32));
                    Step {
                        ln_hz: hz(step).ln() as f32,
                        slope: 0.5 * tension[step].1,
                        share: 1.0,
                        radiated: radiated.min(600.0) as f32,
                        heard: ear.hear(k, diameters, radial, 0.0),
                        round: [0.0; ROUND],
                    }
                });
                list.push(Mode {
                    diameters,
                    shape: Shape::Split {
                        zero: zero as f32,
                        size: size as f32,
                    },
                    steps,
                });
            }
        }
        list.retain(|mode| f64::from(mode.steps[REST].ln_hz) < CEILING.ln());
        list.sort_by(|a, b| a.steps[REST].ln_hz.total_cmp(&b.steps[REST].ln_hz));
        list.truncate(modes);
        Self {
            bessel: bessel_table.clone(),
            round: std::array::from_fn(|s| zeros[0][s] as f32),
            modes: list,
            loss: head.loss.map(|loss| loss as f32),
            air: decay_rate(head.air_seconds as f32),
            tension,
            stretch: (head.stretch / (TAU * head.radius * head.radius)) as f32,
        }
    }

    pub(super) fn len(&self) -> usize {
        self.modes.len()
    }

    /// Mode `mode` with the head tuned by `semitones`, held to what the table has.
    pub(super) fn at(&self, mode: usize, semitones: f32) -> ModeAt {
        let (step, x) = between(semitones);
        let (a, b) = (
            &self.modes[mode].steps[step],
            &self.modes[mode].steps[step + 1],
        );
        let mix = |a: f32, b: f32| a + (b - a) * x;
        let hz = hermite(x, (a.ln_hz, b.ln_hz), (a.slope, b.slope)).exp();
        let share = mix(a.share, b.share);
        let inside = share * decay_rate(1.0) * (self.loss[0] + self.loss[1] * hz * hz);
        let omega = std::f32::consts::TAU * hz;
        ModeAt {
            hz,
            nepers: inside + (1.0 - share) * self.air + mix(a.radiated, b.radiated),
            share,
            listen_re: -omega * mix(a.heard[1], b.heard[1]),
            listen_im: -omega * mix(a.heard[0], b.heard[0]),
        }
    }

    /// Hands `take` how far each of the lowest `count` modes moves at `radius` (of the head's)
    /// and `angle`.
    pub(super) fn shapes(
        &self,
        semitones: f32,
        radius: f32,
        angle: f32,
        count: usize,
        mut take: impl FnMut(usize, f32),
    ) {
        let (step, x) = between(semitones);
        let round = self.round.map(|zero| self.bessel.at(0, zero * radius));
        let turns: [f32; DIAMETERS] = std::array::from_fn(|n| (n as f32 * angle).cos());
        for (index, mode) in self.modes.iter().enumerate().take(count) {
            let shape = match mode.shape {
                Shape::Round => {
                    let (a, b) = (&mode.steps[step].round, &mode.steps[step + 1].round);
                    (0..ROUND)
                        .map(|s| (a[s] + (b[s] - a[s]) * x) * round[s])
                        .sum()
                }
                Shape::Split { zero, size } => {
                    size * self.bessel.at(mode.diameters, zero * radius) * turns[mode.diameters]
                }
            };
            take(index, shape);
        }
    }

    /// How much tighter each joule in the head makes it, as a fraction of its tension.
    pub(super) fn glide(&self, semitones: f32) -> f32 {
        let (step, x) = between(semitones);
        let (a, b) = (self.tension[step], self.tension[step + 1]);
        self.stretch * (-2.0 * hermite(x, (a.0, b.0), (a.1, b.1))).exp()
    }
}

/// Sound carried off by a mode with nodal diameters, in nepers per second: the power that leaves
/// a baffled disc of that shape.
fn radiated_aside(
    bessel_table: &Bessel,
    (order, zero): (usize, f64),
    radius: f64,
    k: f64,
    mass: f64,
) -> f64 {
    const PARTS: usize = 24;
    let slope = bessel(zero)[order - 1];
    let width = 0.5 * PI / PARTS as f64;
    let sum: f64 = (0..PARTS)
        .map(|part| {
            let sine = ((part as f64 + 0.5) * width).sin();
            let x = k * radius * sine;
            let gap = x * x - zero * zero;
            let gap = if gap.abs() < 1.0e-9 { 1.0e-9 } else { gap };
            let reach =
                radius * radius * zero * slope * f64::from(bessel_table.at(order, x as f32)) / gap;
            reach * reach * k * sine * width
        })
        .sum();
    PI * AIR * k * SOUND * sum / (2.0 * mass) * facing(k * radius)
}

/// How much of a baffled disc's sound a drum without a baffle makes.
fn facing(ka: f64) -> f64 {
    0.5 + 0.5 * ka.min(1.0)
}

/// What is left of a mode's sound when part of its motion comes out below with the other sign.
fn open_back(diameters: usize, ka: f64, depth: f64) -> f64 {
    let cut = DUCT[diameters - 1];
    let inside = (cut * cut - ka.min(0.8 * cut).powi(2)).sqrt() * depth;
    (1.0 - 1.0 / inside.cosh()).powi(2)
}

/// The places on a head as a microphone over it hears them.
struct Microphone {
    /// Distance from each patch less that from the middle, and the patch's area over its
    /// distance.
    patches: Vec<(f64, f64)>,
    rings: usize,
    spokes: usize,
    radius: f64,
    floor: f64,
    /// The same for the mouth.
    mouth: (f64, f64),
}

impl Microphone {
    fn new(head: &OpenHead, length: f64) -> Self {
        Self::fine(head, length, RINGS, SPOKES)
    }

    fn fine(head: &OpenHead, length: f64, rings: usize, spokes: usize) -> Self {
        let [x, y, z] = head.mic;
        let middle = (x * x + y * y + z * z).sqrt();
        let mut patches = Vec::with_capacity(rings * spokes);
        for ring in 0..rings {
            let r = (ring as f64 + 0.5) / rings as f64 * head.radius;
            for spoke in 0..spokes {
                let (sine, cosine) = ((spoke as f64 + 0.5) / spokes as f64 * TAU).sin_cos();
                let far = ((r * cosine - x).powi(2) + (r * sine - y).powi(2) + z * z).sqrt();
                let patch = r * head.radius / rings as f64 * TAU / spokes as f64;
                patches.push((far - middle, patch / far));
            }
        }
        let below = length + z;
        Self {
            patches,
            rings,
            spokes,
            radius: head.radius,
            floor: head.floor,
            mouth: (below - middle, below),
        }
    }

    /// Pressure for a unit of acceleration of a mode with this radial shape and `diameters`,
    /// whose mouth moves `bottom`: in phase, and a quarter turn from it.
    fn hear(&self, k: f64, diameters: usize, radial: impl Fn(f64) -> f64, bottom: f64) -> [f32; 2] {
        let turns: Vec<f64> = (0..self.spokes)
            .map(|spoke| (diameters as f64 * (spoke as f64 + 0.5) / self.spokes as f64 * TAU).cos())
            .collect();
        let (mut real, mut late) = (0.0, 0.0);
        for (ring, row) in self.patches.chunks(self.spokes).enumerate() {
            let shape = radial((ring as f64 + 0.5) / self.rings as f64);
            let (mut across, mut along) = (0.0, 0.0);
            for ((far, patch), turn) in row.iter().zip(&turns) {
                // Single precision is a thousandth of a degree here, and half the time.
                let (sine, cosine) = ((k * far) as f32).sin_cos();
                across += patch * turn * f64::from(cosine);
                along -= patch * turn * f64::from(sine);
            }
            real += shape * across;
            late += shape * along;
        }
        let disc = -AIR / TAU * facing(k * self.radius);
        let (sine, cosine) = (k * self.mouth.0).sin_cos();
        let mouth = self.floor * AIR * bottom / (4.0 * PI * self.mouth.1);
        [
            (disc * real + mouth * cosine) as f32,
            (disc * late - mouth * sine) as f32,
        ]
    }
}

// ---------------------------------------------------------------------------------------------
// Two skins on one closed shell.

/// Shapes without a nodal diameter of each head.
const SIDE: usize = 12;
const PAIR: usize = 2 * SIDE;

/// A head at each end of a closed shell: the one that is struck, then the one below.
#[derive(Debug)]
pub(super) struct ClosedShell {
    /// Metres.
    pub radius: f64,
    pub depth: f64,
    /// Kilograms per square metre of the two heads.
    pub density: [f64; 2],
    /// Newtons per metre in the two heads.
    pub tension: [f64; 2],
    /// Hertz below which modes are solved: those that take the stick, and those of the lower
    /// head that nothing but wires can reach.
    pub ceiling: [f64; 2],
    /// Lowest and highest tuning in semitones, and how many are solved.
    pub tuning: (f64, f64, usize),
}

/// How the two halves of a head move in a mode, which decides what wires under it feel.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(super) enum Reach {
    /// The lower head moves alike on both sides of the middle.
    Even,
    /// It moves against itself.
    Odd,
    /// It stands still.
    Above,
}

#[derive(Clone, Copy, Debug)]
struct PairStep {
    ln_hz: f32,
    /// Of `ln_hz`, for one step of the table.
    slope: f32,
    share: f32,
    /// The upper head's shapes, then the lower's, for unit modal mass.
    parts: [f32; PAIR],
}

#[derive(Clone, Debug)]
enum PairShape {
    /// Both heads, joined by the air between them.
    Both(Vec<PairStep>),
    Upper {
        zero: f32,
        size: f32,
    },
    Lower {
        zero: f32,
        size: f32,
    },
}

#[derive(Clone, Debug)]
struct PairMode {
    hz: f32,
    diameters: usize,
    shape: PairShape,
}

/// The modes of a [`ClosedShell`] at every tuning: those that move the lower head evenly, oddly
/// and not at all, each lowest first. The list is the same at every tuning.
#[derive(Clone, Debug)]
pub(super) struct PairTable {
    bessel: Arc<Bessel>,
    round: [f32; SIDE],
    modes: Vec<PairMode>,
    lowest: f32,
    width: f32,
}

impl PairTable {
    /// Allocates: only from `prepare`.
    pub(super) fn solve(shell: &ClosedShell, bessel_table: &Arc<Bessel>) -> Self {
        let zeros = bessel_table.zeros(0, SIDE);
        let (lowest, highest, steps) = shell.tuning;
        let width = (highest - lowest) / (steps - 1) as f64;
        let solved: Vec<_> = (0..steps)
            .map(|step| solve_pair(shell, &zeros, lowest + step as f64 * width))
            .collect();
        let (rest, _, _) = solve_pair(shell, &zeros, 0.0);
        let speed = |side: usize| (shell.tension[side] / shell.density[side]).sqrt();
        let size = |zero: f64, order: usize, side: usize, half: f64| {
            1.0 / ((half * PI * shell.density[side]).sqrt()
                * shell.radius
                * bessel(zero)[order + 1].abs())
        };
        let mut modes = Vec::new();
        for (index, rest) in rest.iter().enumerate() {
            if *rest >= shell.ceiling[0] {
                continue;
            }
            let mut before: Option<Vec<f64>> = None;
            let table = solved
                .iter()
                .map(|(hz, vectors, share)| {
                    let mut own = vectors[index * PAIR..][..PAIR].to_vec();
                    // Positive under the stick at the first step, and the same way round after.
                    let along: f64 = match &before {
                        Some(before) => own.iter().zip(before).map(|(a, b)| a * b).sum(),
                        None => own[..SIDE].iter().sum(),
                    };
                    if along < 0.0 {
                        own.iter_mut().for_each(|value| *value = -*value);
                    }
                    before = Some(own.clone());
                    PairStep {
                        ln_hz: hz[index].ln() as f32,
                        slope: (share[index] * LN_2 / 12.0 * width) as f32,
                        share: own[..SIDE].iter().map(|v| (v * v) as f32).sum(),
                        parts: std::array::from_fn(|part| {
                            let (side, zero) = (part / SIDE, zeros[part % SIDE]);
                            (own[part] * size(zero, 0, side, 1.0)) as f32
                        }),
                    }
                })
                .collect();
            modes.push(PairMode {
                hz: *rest as f32,
                diameters: 0,
                shape: PairShape::Both(table),
            });
        }
        for diameters in 1..ORDERS - 1 {
            for zero in bessel_table.zeros(diameters, CIRCLES) {
                for side in 0..2 {
                    let hz = speed(side) * zero / (TAU * shell.radius);
                    if hz >= shell.ceiling[side] {
                        continue;
                    }
                    let (zero, size) = (zero as f32, size(zero, diameters, side, 0.5) as f32);
                    modes.push(PairMode {
                        hz: hz as f32,
                        diameters,
                        shape: if side == 0 {
                            PairShape::Upper { zero, size }
                        } else {
                            PairShape::Lower { zero, size }
                        },
                    });
                }
            }
        }
        let mut table = Self {
            bessel: bessel_table.clone(),
            round: std::array::from_fn(|s| zeros[s] as f32),
            modes,
            lowest: lowest as f32,
            width: width as f32,
        };
        table
            .modes
            .sort_by(|a, b| a.reach().cmp(&b.reach()).then(a.hz.total_cmp(&b.hz)));
        table
    }

    pub(super) fn len(&self) -> usize {
        self.modes.len()
    }

    pub(super) fn reach(&self, mode: usize) -> Reach {
        self.modes[mode].reach()
    }

    pub(super) fn diameters(&self, mode: usize) -> usize {
        self.modes[mode].diameters
    }

    /// Frequency of a mode, and how much of its motion is in the upper head.
    pub(super) fn at(&self, mode: usize, semitones: f32) -> (f32, f32) {
        let mode = &self.modes[mode];
        match &mode.shape {
            PairShape::Both(steps) => {
                let (step, x) = self.between(steps.len(), semitones);
                let (a, b) = (&steps[step], &steps[step + 1]);
                let ln_hz = hermite(x, (a.ln_hz, b.ln_hz), (a.slope, b.slope));
                (ln_hz.exp(), a.share + (b.share - a.share) * x)
            }
            PairShape::Upper { .. } => (mode.hz * (semitones / 12.0).exp2(), 1.0),
            PairShape::Lower { .. } => (mode.hz * (semitones / 12.0).exp2(), 0.0),
        }
    }

    /// How far a mode moves the upper head at `radius` (of the head's) under the stick.
    pub(super) fn struck(&self, mode: usize, semitones: f32, radius: f32) -> f32 {
        let own = &self.modes[mode];
        match &own.shape {
            PairShape::Both(steps) => self.round(steps, semitones, radius, 0),
            PairShape::Upper { zero, size } => size * self.bessel.at(own.diameters, zero * radius),
            PairShape::Lower { .. } => 0.0,
        }
    }

    /// How far it moves the lower head there, on the same side of the middle.
    pub(super) fn under(&self, mode: usize, semitones: f32, radius: f32) -> f32 {
        let own = &self.modes[mode];
        match &own.shape {
            PairShape::Both(steps) => self.round(steps, semitones, radius, SIDE),
            PairShape::Upper { .. } => 0.0,
            PairShape::Lower { zero, size } => size * self.bessel.at(own.diameters, zero * radius),
        }
    }

    fn round(&self, steps: &[PairStep], semitones: f32, radius: f32, side: usize) -> f32 {
        let (step, x) = self.between(steps.len(), semitones);
        let (a, b) = (&steps[step].parts, &steps[step + 1].parts);
        (0..SIDE)
            .map(|s| {
                let part = a[side + s] + (b[side + s] - a[side + s]) * x;
                part * self.bessel.at(0, self.round[s] * radius)
            })
            .sum()
    }

    fn between(&self, steps: usize, semitones: f32) -> (usize, f32) {
        let place = ((semitones - self.lowest) / self.width).clamp(0.0, (steps - 1) as f32);
        let step = (place as usize).min(steps - 2);
        (step, place - step as f32)
    }
}

impl PairMode {
    fn reach(&self) -> Reach {
        match self.shape {
            PairShape::Both(_) => Reach::Even,
            PairShape::Upper { .. } => Reach::Above,
            PairShape::Lower { .. } if self.diameters.is_multiple_of(2) => Reach::Even,
            PairShape::Lower { .. } => Reach::Odd,
        }
    }
}

/// Frequencies, unit vectors and the share of the stiffness that is tension, of the modes
/// without a nodal diameter.
fn solve_pair(
    shell: &ClosedShell,
    zeros: &[f64],
    semitones: f64,
) -> (Vec<f64>, Vec<f64>, Vec<f64>) {
    let tighter = (semitones / 6.0).exp2();
    let spring = CLOSED_AIR / (PI * shell.radius * shell.radius * shell.depth);
    let taut: [f64; PAIR] = std::array::from_fn(|part| {
        let (side, zero) = (part / SIDE, zeros[part % SIDE]);
        tighter * shell.tension[side] / shell.density[side] * (zero / shell.radius).powi(2)
    });
    // Volume of each unit-mass shape, outward at one head and inward at the other.
    let volume: [f64; PAIR] = std::array::from_fn(|part| {
        let (side, zero) = (part / SIDE, zeros[part % SIDE]);
        let way = if side == 0 { 1.0 } else { -1.0 } * bessel(zero)[1].signum();
        way * 2.0 * PI.sqrt() * shell.radius / zero / shell.density[side].sqrt()
    });
    let mut stiffness = vec![0.0; PAIR * PAIR];
    for i in 0..PAIR {
        for j in 0..PAIR {
            stiffness[i * PAIR + j] = spring * volume[i] * volume[j];
        }
        stiffness[i * PAIR + i] += taut[i];
    }
    let (values, vectors) = eigen(stiffness, PAIR);
    let share = values
        .iter()
        .zip(vectors.chunks(PAIR))
        .map(|(value, own)| own.iter().zip(&taut).map(|(v, t)| v * v * t).sum::<f64>() / value)
        .collect();
    (
        values.iter().map(|w| w.max(0.0).sqrt() / TAU).collect(),
        vectors,
        share,
    )
}

#[cfg(test)]
mod tests {
    use super::super::{field, open};
    use super::*;

    fn cents(a: f64, b: f64) -> f64 {
        1200.0 * (a / b).log2()
    }

    #[test]
    fn the_table_holds_the_bessel_functions_and_their_zeros() {
        let table = Bessel::new();
        let first = [2.404_825_6, 5.520_078_1, 8.653_727_9, 11.791_534_4];
        for (found, known) in table.zeros(0, 4).iter().zip(first) {
            assert!((found - known).abs() < 1.0e-6, "{found} for {known}");
        }
        assert!((table.zeros(11, 1)[0] - 15.589_847_9).abs() < 1.0e-6);
        for order in 0..DIAMETERS {
            for zero in table.zeros(order, CIRCLES) {
                assert!(
                    table.at(order, zero as f32).abs() < 1.0e-4,
                    "J{order}({zero})"
                );
            }
        }
    }

    /// Two heads of a published drum with one skin over air, which only the mouth tells apart.
    #[test]
    fn a_published_drum_has_the_modes_it_was_measured_with() {
        const BORE: [(f64, f64); 9] = [
            (0.0, 0.23),
            (0.0775, 0.241_48),
            (0.155, 0.251_213),
            (0.2325, 0.257_716),
            (0.31, 0.26),
            (0.3875, 0.257_716),
            (0.465, 0.251_213),
            (0.5425, 0.241_48),
            (0.62, 0.23),
        ];
        let table = Bessel::new();
        let lowest = |mouth: f64, tension: f64| {
            let drum = OpenHead {
                radius: 0.23,
                density: 1.5,
                bore: &BORE,
                mouth,
                ..open::DJEMBE
            };
            let hz = Column::new(&drum, &table.zeros(0, ROUND)).solve(tension).hz;
            let first = hz.iter().position(|hz| *hz > 15.0).unwrap();
            [hz[first], hz[first + 1]]
        };
        let (mut low, mut high) = (1.0e3, 5.0e4);
        for _ in 0..40 {
            let middle = 0.5 * (low + high);
            if lowest(1.0e6, middle)[0] < 126.9 {
                low = middle;
            } else {
                high = middle;
            }
        }
        for (mouth, known, within) in [
            (1.0e6, [126.9, 287.5], [0.1, 4.3]),
            (2.16, [69.0, 133.5], [4.0, 2.0]),
            (0.82, [87.0, 142.4], [4.0, 2.0]),
        ] {
            let found = lowest(mouth, low);
            println!("mouth {mouth}: {found:.1?} for {known:?}");
            for mode in 0..2 {
                assert!(
                    (found[mode] - known[mode]).abs() < within[mode],
                    "{mouth} {found:?}"
                );
            }
        }
    }

    #[test]
    fn the_three_open_heads_have_their_modes() {
        let bessel_table = Bessel::new();
        let clock = std::time::Instant::now();
        let heads = [
            (&open::TIMBALE_HIGH, 128),
            (&open::TIMBALE_LOW, 128),
            (&open::DJEMBE, 128),
        ]
        .map(|(head, modes)| HeadTable::solve(head, modes, &bessel_table));
        println!("solved in {:?}", clock.elapsed());
        // Diameters, hertz, seconds in which it falls 60 dB.
        let known: [&[(usize, f32, f32)]; 3] = [
            &[
                (0, 180.0, 0.36),
                (1, 364.9, 0.99),
                (0, 393.9, 0.01),
                (2, 518.3, 1.01),
                (0, 595.2, 0.01),
                (3, 662.6, 1.36),
                (1, 727.5, 0.17),
            ],
            &[
                (0, 127.0, 1.17),
                (1, 250.1, 1.65),
                (0, 349.8, 0.01),
                (2, 356.2, 1.90),
                (0, 438.1, 0.01),
                (3, 456.0, 2.07),
            ],
            &[
                (0, 76.8, 0.99),
                (0, 343.0, 0.13),
                (0, 425.3, 0.05),
                (1, 539.5, 0.14),
                (0, 698.6, 0.06),
                (2, 748.8, 0.17),
                (0, 827.2, 0.07),
            ],
        ];
        for ((head, known), top) in heads.iter().zip(known).zip([4848.0, 3373.0, 6102.0]) {
            for (mode, (diameters, hz, seconds)) in known.iter().enumerate() {
                let own = head.at(mode, 0.0);
                let t60 = decay_rate(1.0) / own.nepers;
                println!(
                    "n {} {:.1} Hz {t60:.3} s",
                    head.modes[mode].diameters, own.hz
                );
                assert_eq!(head.modes[mode].diameters, *diameters);
                assert!((own.hz / hz - 1.0).abs() < 0.01, "{} for {hz}", own.hz);
                // The table is rounded to a hundredth of a second.
                assert!(
                    (t60 - seconds).abs() < 0.05 * seconds + 0.006,
                    "{t60} for {seconds}"
                );
            }
            let last = head.at(head.len() - 1, 0.0).hz;
            assert!((last / top - 1.0).abs() < 0.01, "top of the bank {last}");
            assert!(head.modes.iter().all(|mode| mode.diameters < DIAMETERS));
        }
        for (head, glide) in heads.iter().zip([0.173, 0.508, 0.040]) {
            assert!((head.glide(0.0) / glide - 1.0).abs() < 0.02);
        }
    }

    #[test]
    fn an_open_head_follows_its_tuning() {
        let bessel_table = Bessel::new();
        for (name, head, note, top) in [
            ("high", &open::TIMBALE_HIGH, 0, 5.0),
            ("low", &open::TIMBALE_LOW, 0, 5.0),
            ("djembe", &open::DJEMBE, 1, 3.25),
        ] {
            let table = HeadTable::solve(head, 128, &bessel_table);
            let rest = f64::from(table.at(note, 0.0).hz);
            let mut worst: f64 = 0.0;
            for quarter in -20..=(top * 4.0) as i32 {
                let st = f64::from(quarter) / 4.0;
                let off = cents(f64::from(table.at(note, st as f32).hz), rest) - 100.0 * st;
                worst = worst.max(off.abs());
                let limit = if name == "djembe" && st > 2.0 {
                    10.0
                } else {
                    3.0
                };
                assert!(off.abs() < limit, "{name} at {st}: {off} cents");
            }
            println!("{name}: {worst:.2} cents");
        }
    }

    #[test]
    fn the_microphone_grid_is_fine_enough() {
        let bessel_table = Bessel::new();
        for head in [&open::TIMBALE_HIGH, &open::TIMBALE_LOW, &open::DJEMBE] {
            let table = HeadTable::solve(head, 128, &bessel_table);
            let ear = Microphone::fine(head, head.bore.last().unwrap().0, 64, 256);
            let mut both = Vec::new();
            for (index, mode) in table.modes.iter().enumerate() {
                let hz = f64::from(table.at(index, 0.0).hz);
                // The mouth is no part of the grid.
                let Shape::Split { zero, size } = mode.shape else {
                    continue;
                };
                let radial =
                    |r: f64| f64::from(size * bessel_table.at(mode.diameters, zero * r as f32));
                let fine = ear.hear(TAU * hz / SOUND, mode.diameters, radial, 0.0);
                let own = mode.steps[REST].heard;
                both.push((
                    hz,
                    hz as f32 * own[0].hypot(own[1]),
                    hz as f32 * fine[0].hypot(fine[1]),
                ));
            }
            let loudest = both.iter().fold(0.0, |top: f32, row| top.max(row.2));
            for (hz, own, fine) in both {
                if hz < 3_000.0 && fine > 0.1 * loudest {
                    let off = 20.0 * (own / fine).log10();
                    assert!(off.abs() < 3.5, "{hz}: {off} dB");
                }
            }
        }
    }

    #[test]
    fn vectors_have_unit_mass() {
        let bessel_table = Bessel::new();
        let column = Column::new(&open::DJEMBE, &bessel_table.zeros(0, ROUND));
        let own = column.solve(14_909.0);
        for a in 0..COUPLED {
            for b in 0..COUPLED {
                let product = column.overlap(
                    &own.vectors[a * COUPLED..][..COUPLED],
                    &own.vectors[b * COUPLED..][..COUPLED],
                );
                let known = f64::from(u8::from(a == b));
                assert!((product - known).abs() < 1.0e-6, "{a} {b}: {product}");
            }
        }
    }

    #[test]
    fn two_heads_on_a_shell_have_their_modes_at_every_tuning() {
        let bessel_table = Bessel::new();
        let known: [(&ClosedShell, [usize; 3], &[f32]); 2] = [
            (
                &field::FIELD_SHELL,
                [31, 17, 74],
                &[55.1, 86.2, 89.3, 114.7, 115.6, 119.6],
            ),
            (
                &field::TENOR_SHELL,
                [0, 0, 0],
                &[121.5, 202.5, 226.5, 271.5, 277.6],
            ),
        ];
        for (shell, counts, lowest) in known {
            let table = PairTable::solve(shell, &bessel_table);
            if counts[0] > 0 {
                let count = |reach| {
                    (0..table.len())
                        .filter(|m| table.reach(*m) == reach)
                        .count()
                };
                assert_eq!([Reach::Even, Reach::Odd, Reach::Above].map(count), counts);
            } else {
                assert_eq!(table.len(), 49);
            }
            let mut hz: Vec<f32> = (0..table.len()).map(|mode| table.at(mode, 0.0).0).collect();
            hz.sort_by(f32::total_cmp);
            println!("{:.1?}", &hz[..6]);
            for (found, known) in hz.iter().zip(lowest) {
                assert!((found - known).abs() < 0.1, "{found} for {known}");
            }
            let zeros = bessel_table.zeros(0, SIDE);
            let mut worst: f64 = 0.0;
            for st in [-5.0, -3.3, -1.0, 1.7, 5.0, 7.0, 11.0, 12.0] {
                if st > shell.tuning.1 {
                    continue;
                }
                let (direct, _, _) = solve_pair(shell, &zeros, st);
                let both = (0..table.len())
                    .filter(|mode| matches!(table.modes[*mode].shape, PairShape::Both(_)));
                for (mode, direct) in both.zip(direct) {
                    let off = cents(f64::from(table.at(mode, st as f32).0), direct);
                    worst = worst.max(off.abs());
                }
            }
            println!("worst {worst:.2} cents");
            assert!(worst < 4.0, "{worst} cents");
        }
    }
}
