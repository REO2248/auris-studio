//! A striker with mass and a springy face against a body made of modes: the modes that are
//! heard also move the point the striker feels, and the body throws it back.
//!
//! One contact is one [`CoupledHammer`]. Each sample its owner turns the body freely, says where
//! the struck point was, where it would now be, and how far a unit force held over the sample
//! would move it; [`CoupledHammer::step`] answers with the force, which the owner then gives to
//! every mode. [`Rotors::ring_contact`](super::rotors::Rotors::ring_contact) does all that for a
//! bank of rotors; a body with a loop of its own calls `step` directly.
//!
//! Contacts shorter than about a sample want a finer step than the output's, or
//! [`Impact`](super::bars::Impact) and a contact spectrum instead.

use std::f32::consts::TAU;

use super::hammer::Blow;

/// One mode's contribution to the contact displacement and response to a held force.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct ContactMode {
    /// The mode's shape at the struck point, over the size its phasor is carried at.
    pub(super) projection: f32,
    /// What a unit force does to the phasor's velocity half over one sample.
    pub(super) drive: f32,
    /// Displacement of the struck point per unit of the phasor's displacement half.
    pub(super) reach: f32,
    /// What a unit force held over one sample adds to the two halves of the phasor.
    pub(super) push_re: f32,
    pub(super) push_im: f32,
}

impl ContactMode {
    /// Fills in `reach` and the pushes from `projection` and `drive` for a mode at `hz`.
    pub(super) fn tune(&mut self, hz: f32, rate: f32) {
        self.reach = 0.0;
        self.push_re = 0.0;
        self.push_im = 0.0;
        if hz <= 0.0 || hz >= rate * 0.49 {
            return;
        }
        // Integrate the force over a sample. Neglect damping in this small forcing term;
        // the homogeneous rotation still applies the full measured decay.
        let omega = TAU * hz;
        let angle = omega / rate;
        self.reach = self.projection / omega;
        self.push_re = self.drive * angle.sin() / angle;
        self.push_im = self.drive * 2.0 * (0.5 * angle).sin().powi(2) / angle;
    }
}

/// How the striker's face answers being pressed. `u` is its compression, never under zero.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Law {
    /// `K (u^a - weight * memory) (1 + loss * u')` at the middle of the step: the law the piano
    /// was calibrated with. It can make energy when the contact is only a few samples long.
    Midpoint {
        /// Time constant of the felt's memory of `u^a`; zero for a face without one.
        seconds: f32,
        /// How much of what it remembers the face no longer gives back.
        weight: f32,
    },
    /// `K u^a (1 + loss * u')` as the change of the stored energy over the change of `u`, so that
    /// a face without loss neither makes nor loses energy at any stiffness, exponent or rate.
    Stored,
    /// `K (u^2 - weight * memory)` with `u^2` averaged over the step, whose root has a closed
    /// form. The exponent is two and the loss is all in the memory; the blow's own two are not
    /// read. The elastic part never makes energy, and loses a little only in the step in which
    /// the two first touch.
    Square {
        /// Time constant of the felt's memory of `u^2`.
        seconds: f32,
        /// How much of what it remembers the felt no longer gives back.
        weight: f32,
    },
}

/// Everything about a contact that is not in the [`Blow`]: its law, and when it is over.
#[derive(Clone, Copy, Debug)]
pub(super) struct Contact {
    /// Longest contact, in seconds.
    pub(super) limit: f32,
    /// How far the returning striker must stand clear of the body, in metres.
    pub(super) clear: f32,
    /// Most steps of the search for the force: halvings under [`Law::Midpoint`], secant steps
    /// before it falls back on halving under [`Law::Stored`]. [`Law::Square`] does not search.
    pub(super) steps: u32,
    pub(super) law: Law,
}

/// The residual that ends the search under [`Law::Stored`], as a share of the force against a
/// body that does not give.
const CLOSE: f32 = 3.0e-6;
/// Halvings that finish a search the secant steps did not.
const HALVINGS: u32 = 16;

/// One striker in flight, in contact or at rest.
#[derive(Clone, Debug, Default)]
pub(super) struct CoupledHammer {
    pub(super) modes: Vec<ContactMode>,
    blow: Option<(Blow, Contact)>,
    dt: f32,
    place: f32,
    speed: f32,
    elapsed: f32,
    met: bool,
    memory: f32,
    memory_step: f32,
}

/// `x^a` without the general power for the exponents most faces have.
fn power(x: f32, a: f32) -> f32 {
    if a == 2.0 {
        x * x
    } else if a == 1.5 {
        x * x.sqrt()
    } else if a == 2.5 {
        x * x * x.sqrt()
    } else {
        x.powf(a)
    }
}

impl CoupledHammer {
    /// Allocates room for `capacity` modes. The only method that allocates.
    pub(super) fn prepare(&mut self, capacity: usize) {
        self.modes.resize(capacity, ContactMode::default());
    }

    /// Sends the striker off from `start`, where the struck point of the body is now: a body
    /// already moving is met where it is. Empties `modes`, which are set afterwards. `rate` is
    /// that of the steps to come.
    pub(super) fn throw(&mut self, blow: Blow, contact: Contact, start: f32, rate: f32) {
        self.blow = Some((blow, contact));
        self.dt = 1.0 / rate;
        self.place = start;
        self.speed = blow.speed;
        self.elapsed = 0.0;
        self.met = false;
        self.memory = 0.0;
        // A single exponential relaxation in the felt's compression history.
        self.memory_step = match contact.law {
            Law::Midpoint { seconds, .. } | Law::Square { seconds, .. } if seconds > 0.0 => {
                -(-self.dt / seconds).exp_m1()
            }
            _ => 0.0,
        };
        self.modes.fill(ContactMode::default());
    }

    pub(super) fn rest(&mut self) {
        self.blow = None;
    }

    pub(super) fn is_striking(&self) -> bool {
        self.blow.is_some()
    }

    /// Speed of the striker, in metres per second, positive toward the body: once the contact is
    /// over, minus the speed it was thrown back at.
    #[cfg(test)]
    pub(super) fn exit_speed(&self) -> f32 {
        self.speed
    }

    #[cfg(test)]
    pub(super) fn modal_mass(&self) -> Option<f32> {
        // For an ideal string of wave impedance Z and period P, its mass is ZP/2.
        // A sine mode normalised to unit antinode displacement carries half that mass.
        self.blow
            .map(|(blow, _)| blow.impedance * blow.period / 4.0)
    }

    /// Advances the striker by one step and returns the force held over it. `body` is where the
    /// struck point was, `free_body` where it would be with no force, and `compliance` how much
    /// further a unit force held over the step moves it.
    pub(super) fn step(&mut self, body: f32, free_body: f32, compliance: f32) -> f32 {
        let Some((blow, contact)) = self.blow else {
            return 0.0;
        };
        let dt = self.dt;
        let hammer_compliance = 0.5 * dt * dt / blow.mass;
        let compliance = compliance + hammer_compliance;
        let start = self.place - body;
        let free_end = self.place + dt * self.speed - free_body;
        let force = match contact.law {
            Law::Midpoint { weight, .. } => {
                self.midpoint_force(&blow, weight, contact.steps, start, free_end, compliance)
            }
            Law::Stored => stored_force(&blow, contact.steps, start, free_end, compliance, dt),
            Law::Square { weight, .. } => {
                let kept = weight * self.memory;
                let pressed = square_root(start, free_end, compliance * blow.stiffness, kept);
                self.memory += self.memory_step * (pressed - self.memory);
                if pressed <= kept {
                    0.0
                } else {
                    blow.stiffness * (pressed - kept)
                }
            }
        };
        if !force.is_finite() {
            // A fault upstream: let go of the body rather than hand it on.
            self.rest();
            return 0.0;
        }
        let end = free_end - compliance * force;
        self.place += dt * self.speed - hammer_compliance * force;
        self.speed -= dt * force / blow.mass;
        self.elapsed += dt;
        self.met |= force > 0.0;
        if (self.met && self.speed < 0.0 && end < -contact.clear) || self.elapsed >= contact.limit {
            self.rest();
        }
        force
    }

    fn midpoint_force(
        &mut self,
        blow: &Blow,
        weight: f32,
        steps: u32,
        start: f32,
        free_end: f32,
        compliance: f32,
    ) -> f32 {
        let free_mid = 0.5 * (start + free_end);
        let pressure = |force: f32| {
            let end = free_end - compliance * force;
            let compression = (0.5 * (start + end)).max(0.0).powf(blow.exponent);
            let closing = (end - start) / self.dt;
            let spring = (compression - weight * self.memory).max(0.0);
            blow.stiffness * spring * (1.0 + blow.loss * closing).max(0.0)
        };
        // Both the spring and the nonnegative velocity multiplier decrease with force.
        // At the upper bracket the midpoint compression has fallen to zero.
        let mut low = 0.0;
        let mut high = pressure(0.0).min(2.0 * free_mid.max(0.0) / compliance);
        if high > 0.0 {
            for _ in 0..steps {
                let force = 0.5 * (low + high);
                if force < pressure(force) {
                    low = force;
                } else {
                    high = force;
                }
            }
        }
        let force = 0.5 * (low + high);
        let end = free_end - compliance * force;
        let compression = (0.5 * (start + end)).max(0.0).powf(blow.exponent);
        self.memory += self.memory_step * (compression - self.memory);
        force
    }
}

/// The force, held over the step, that takes from the striker and the body exactly what the face
/// stores: the change of its energy over the change of its compression.
fn stored_force(
    blow: &Blow,
    steps: u32,
    start: f32,
    free_end: f32,
    compliance: f32,
    dt: f32,
) -> f32 {
    let (a, pressed) = (blow.exponent, start.max(0.0));
    let scale = blow.stiffness / (a + 1.0);
    let before = scale * power(pressed, a) * pressed;
    let answer = |held: f32| {
        let end = free_end - compliance * held;
        let (rest, travel) = (end.max(0.0), end - start);
        let spring = if rest <= 0.0 && pressed <= 0.0 {
            0.0
        } else if travel.abs() < 0.01 * pressed {
            // The quotient would be nothing over nothing; its middle value is as good here.
            blow.stiffness * power(0.5 * (pressed + rest), a)
        } else {
            (scale * power(rest, a) * rest - before) / travel
        };
        spring * (1.0 + blow.loss * travel / dt).max(0.0)
    };
    let top = answer(0.0);
    if top <= 0.0 || !top.is_finite() {
        return top;
    }
    // `answer(held) - held` falls all the way from `top`, so the one root is between the two.
    let (mut low, mut above) = (0.0, top);
    let (mut high, mut below) = (top, answer(top) - top);
    if below >= 0.0 {
        return top;
    }
    let mut last = 0;
    for _ in 0..steps {
        let mut held = (low * below - high * above) / (below - above);
        if !(held > low && held < high) {
            held = 0.5 * (low + high);
        }
        let miss = answer(held) - held;
        if miss.abs() <= CLOSE * top {
            return held;
        }
        // An end that stays put twice counts half, or it would hold the secant back.
        if miss > 0.0 {
            (low, above) = (held, miss);
            if last > 0 {
                below *= 0.5;
            }
            last = 1;
        } else {
            (high, below) = (held, miss);
            if last < 0 {
                above *= 0.5;
            }
            last = -1;
        }
    }
    for _ in 0..HALVINGS {
        let held = 0.5 * (low + high);
        if held < answer(held) {
            low = held;
        } else {
            high = held;
        }
    }
    0.5 * (low + high)
}

/// The mean of `u^2` over a step in which the compression runs straight from `from` to `to`.
fn mean_square(from: f32, to: f32) -> f32 {
    if to > 0.0 {
        let from = from.max(0.0);
        (from * from + from * to + to * to) / 3.0
    } else if from > 0.0 {
        // The felt opens during the step.
        from * from * from / (3.0 * (from - to))
    } else {
        0.0
    }
}

/// The mean of `u^2` over the step once the force `K (y - kept)` has moved the end of the step
/// back from `free` by `give = compliance * K` of itself: the one root of
/// `y = mean_square(from, free - give * (y - kept))`, written so that nothing cancels.
fn square_root(from: f32, free: f32, give: f32, kept: f32) -> f32 {
    let untouched = mean_square(from, free);
    if untouched <= kept {
        return untouched;
    }
    let from = from.max(0.0);
    let s = free + give * kept;
    let b = 1.0 + give * (2.0 * s + from) / 3.0;
    let inside = 1.0 + 2.0 * give * (2.0 * s + from) / 3.0 - give * give * from * from / 3.0;
    if inside >= 0.0 && b > 0.0 {
        let y = 2.0 * (s * s + s * from + from * from) / 3.0 / (b + inside.sqrt());
        if from == 0.0 || s - give * y >= 0.0 {
            return y;
        }
    }
    let (cube, gap) = (from * from * from / 3.0, from - s);
    let root = (gap * gap + 4.0 * give * cube).sqrt();
    if gap > 0.0 {
        2.0 * cube / (gap + root)
    } else {
        (root - gap) / (2.0 * give)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::physical::body::seeded;
    use crate::physical::rotors::{Rotor, Rotors, pole};

    const RATE: f32 = 48_000.0;
    const BLOW: Blow = Blow {
        speed: 3.0,
        mass: 0.008,
        stiffness: 2.0e9,
        exponent: 2.5,
        loss: 0.1,
        impedance: 8.0,
        period: 1.0 / 261.6,
        position: 0.12,
    };

    /// The piano's contact, with or without its felt's memory.
    fn piano(history: bool) -> Contact {
        Contact {
            limit: 0.014,
            clear: 0.000_2,
            steps: 14,
            law: Law::Midpoint {
                seconds: if history { 0.000_35 } else { 0.0 },
                weight: 0.5,
            },
        }
    }

    const STORED: Contact = Contact {
        limit: 0.02,
        clear: 0.000_2,
        steps: 12,
        law: Law::Stored,
    };

    fn square(weight: f32) -> Contact {
        Contact {
            limit: 0.02,
            clear: 2.0e-6,
            steps: 0,
            law: Law::Square {
                seconds: 250.0e-6,
                weight,
            },
        }
    }

    /// A small steel body: hertz, modal mass in kilograms, shape at the struck point.
    const STEEL: [(f32, f32, f32); 4] = [
        (261.63, 0.000_295, 0.050_7),
        (1_923.0, 0.000_282, -0.318_7),
        (5_170.0, 0.000_195, 0.548_3),
        (9_418.7, 0.000_158, -0.574_7),
    ];

    /// What came of a blow on lossless steel.
    struct Outcome {
        /// Energy of steel and striker after the blow over that before.
        kept: f64,
        seconds: f64,
        exit: f32,
    }

    /// Strikes [`STEEL`] with eleven grams. `moving` is the speed its modes start at.
    fn strike(
        contact: Contact,
        (stiffness, exponent, loss): (f32, f32, f32),
        speed: f32,
        moving: f32,
        rate: f32,
    ) -> Outcome {
        let (mass, mut hammer, mut rotors) = (0.011, CoupledHammer::default(), Rotors::default());
        hammer.prepare(8);
        rotors.prepare(8);
        rotors.set_len(4);
        let energy = |rotors: &Rotors, speed: f32| -> f64 {
            let steel: f64 = (0..4)
                .map(|at| {
                    let (re, im) = rotors.at(at);
                    f64::from(STEEL[at].1) * (f64::from(re).powi(2) + f64::from(im).powi(2))
                })
                .sum();
            0.5 * (steel + f64::from(mass) * f64::from(speed).powi(2))
        };
        let mut start = 0.0;
        for (at, (hz, _, shape)) in STEEL.into_iter().enumerate() {
            let (cosine, sine) = pole(hz, 0.0, rate);
            rotors.set(
                at,
                Rotor {
                    cosine,
                    sine,
                    ..Rotor::default()
                },
            );
            let (im, re) = (2.3 * at as f32).sin_cos();
            rotors.place(at, moving * re, moving * im);
            start += shape / (TAU * hz) * moving * im;
        }
        let blow = Blow {
            speed,
            mass,
            stiffness,
            exponent,
            loss,
            impedance: 0.0,
            period: 0.0,
            position: 0.0,
        };
        hammer.throw(blow, contact, start, rate);
        for (at, (hz, modal, shape)) in STEEL.into_iter().enumerate() {
            hammer.modes[at] = ContactMode {
                projection: shape,
                drive: shape / (modal * rate),
                ..ContactMode::default()
            };
            hammer.modes[at].tune(hz, rate);
        }
        let before = energy(&rotors, speed);
        let mut touching = 0;
        while hammer.is_striking() {
            touching += usize::from(rotors.ring_contact(&mut hammer, &mut 0.0, |_| 0.0).0 > 0.0);
        }
        Outcome {
            kept: energy(&rotors, hammer.exit_speed()) / before,
            seconds: touching as f64 / f64::from(rate),
            exit: hammer.exit_speed(),
        }
    }

    #[test]
    fn the_same_mode_changes_contact_and_drives_the_bridge() {
        let mut hammer = CoupledHammer::default();
        hammer.prepare(1);
        hammer.throw(BLOW, piano(false), 0.0, RATE);
        hammer.modes[0] = ContactMode {
            drive: 60.0 / RATE,
            projection: 1.0 / (60.0 * hammer.modal_mass().unwrap()),
            ..ContactMode::default()
        };
        hammer.modes[0].tune(261.6, RATE);
        let mut rotors = Rotors::default();
        rotors.prepare(1);
        let (cosine, sine) = pole(261.6, 0.0, RATE);
        rotors.set(
            0,
            Rotor {
                cosine,
                sine,
                listen_im: 1.0,
                ..Rotor::default()
            },
        );
        rotors.set_len(1);

        let mut fixed = CoupledHammer::default();
        fixed.throw(BLOW, piano(false), 0.0, RATE);
        let mut bridge = 0.0;
        let (force, string) = rotors.ring_contact(&mut hammer, &mut bridge, |_| 0.0);
        assert!(force > 0.0);
        assert!(string > 0.0 && bridge > 0.0);
        assert!((string - bridge * hammer.modes[0].reach).abs() < 1.0e-12);
        assert_eq!(bridge, rotors.at(0).1);

        let (mut coupled_impulse, mut fixed_impulse) = (force, fixed.step(0.0, 0.0, 0.0));
        // Feedback during compression is larger than the force solver's rounding error.
        for _ in 0..23 {
            coupled_impulse += rotors.ring_contact(&mut hammer, &mut 0.0, |_| 0.0).0;
            fixed_impulse += fixed.step(0.0, 0.0, 0.0);
        }
        assert!(coupled_impulse < fixed_impulse * 0.95);
    }

    #[test]
    fn history_softens_the_unloading_and_the_hammer_detaches() {
        let mut elastic = CoupledHammer::default();
        let mut history = CoupledHammer::default();
        elastic.throw(BLOW, piano(false), 0.0, RATE);
        history.throw(BLOW, piano(true), 0.0, RATE);
        let (mut elastic_peak, mut history_peak) = (0.0_f32, 0.0_f32);
        for _ in 0..(RATE * 0.015) as usize {
            let a = elastic.step(0.0, 0.0, 0.0);
            let b = history.step(0.0, 0.0, 0.0);
            assert!(a.is_finite() && a >= 0.0);
            assert!(b.is_finite() && b >= 0.0);
            elastic_peak = elastic_peak.max(a);
            history_peak = history_peak.max(b);
        }
        assert!(history_peak > 0.0 && history_peak < elastic_peak);
        assert!(elastic.elapsed < 0.014 && history.elapsed < 0.014);
        assert!(!elastic.is_striking() && !history.is_striking());
    }

    #[test]
    fn a_face_without_loss_keeps_energy_and_no_face_makes_any() {
        for rate in [44_100.0, 48_000.0, 96_000.0, 192_000.0] {
            for speed in [0.05, 0.5, 4.0] {
                for moving in [0.0, 0.3] {
                    // The first is a steel triangle beater, the stiffest contact in the crate.
                    for (stiffness, exponent) in [
                        (9.9e9, 1.5),
                        (9.9e9, 2.0),
                        (1.6e9, 2.5),
                        (1.0e8, 2.3),
                        (3.6e7, 2.0),
                    ] {
                        let what = format!("{rate} {speed} {moving} {stiffness} {exponent}");
                        let blow =
                            |loss| strike(STORED, (stiffness, exponent, loss), speed, moving, rate);
                        let kept = blow(0.0).kept;
                        assert!((kept - 1.0).abs() < 0.01, "{what}: {kept}");
                        let kept = blow(0.15).kept;
                        assert!(kept < 1.001, "{what}, lossy: {kept}");
                    }
                    for stiffness in [7.7e7, 1.0e9, 1.0e11] {
                        let what = format!("{rate} {speed} {moving} {stiffness}, square");
                        let blow = |weight| {
                            strike(square(weight), (stiffness, 2.0, 0.0), speed, moving, rate)
                        };
                        let kept = blow(0.0).kept;
                        // Only the stiffest shows what the step of the first touch costs.
                        let least = if stiffness < 1.0e10 { 0.999 } else { 0.94 };
                        assert!((least..1.0001).contains(&kept), "{what}: {kept}");
                        let kept = blow(0.69).kept;
                        assert!(kept < 1.0001, "{what}, felt: {kept}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_soft_blow_does_not_depend_on_the_rate() {
        for contact in [STORED, square(0.69)] {
            for speed in [0.5, 4.0] {
                let blow = |rate| strike(contact, (3.6e7, 2.0, 0.15), speed, 0.0, rate);
                let fine = blow(192_000.0);
                assert!(fine.exit < 0.0, "thrown back: {}", fine.exit);
                for rate in [44_100.0, 48_000.0, 96_000.0] {
                    let coarse = blow(rate);
                    // A sample either way is the most the count of samples can tell.
                    let slack = 0.02 * fine.seconds + 1.0 / f64::from(rate);
                    assert!(
                        (coarse.seconds - fine.seconds).abs() < slack,
                        "{rate} {speed}"
                    );
                    assert!(
                        (coarse.exit / fine.exit - 1.0).abs() < 0.02,
                        "{rate} {speed}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_body_already_out_of_place_is_met_where_it_is() {
        for contact in [piano(false), STORED, square(0.69)] {
            let mut hammer = CoupledHammer::default();
            hammer.throw(BLOW, contact, 0.003, RATE);
            let first = hammer.step(0.003, 0.003, 0.0);
            let mut peak = first;
            while hammer.is_striking() {
                peak = peak.max(hammer.step(0.003, 0.003, 0.0));
            }
            assert!(first < 0.05 * peak, "{first} {peak}");
        }
    }

    #[test]
    fn a_fault_in_the_body_ends_the_contact() {
        for contact in [piano(true), STORED, square(0.69)] {
            let mut hammer = CoupledHammer::default();
            hammer.throw(BLOW, contact, 0.0, RATE);
            assert_eq!(hammer.step(0.0, f32::NEG_INFINITY, 0.0), 0.0);
            assert!(!hammer.is_striking());
        }
    }

    #[test]
    fn the_closed_root_is_the_root() {
        let mut pressed = 0;
        for index in 0..1000 {
            let u = |j: u32| seeded(7, 8 * index + j);
            // Compressions up to a tenth of a millimetre, giving from nothing to all of it.
            let from = (u(0) - 0.4) * 1.0e-4;
            let free = from + (u(1) - 0.5) * 1.0e-4;
            let give = 10.0_f32.powf(8.0 * u(2));
            let kept = 0.5 * u(3) * mean_square(from, free);
            if mean_square(from, free) <= kept {
                continue;
            }
            pressed += 1;
            let found = square_root(from, free, give, kept);
            let (mut low, mut high) = (f64::from(kept), f64::from(mean_square(from, free)));
            let (from, free, give, kept) = (
                f64::from(from.max(0.0)),
                f64::from(free),
                f64::from(give),
                f64::from(kept),
            );
            for _ in 0..60 {
                let y = 0.5 * (low + high);
                let to = free - give * (y - kept);
                let mean = if to > 0.0 {
                    (from * from + from * to + to * to) / 3.0
                } else {
                    from.powi(3) / (3.0 * (from - to))
                };
                if y < mean {
                    low = y;
                } else {
                    high = y;
                }
            }
            let root = 0.5 * (low + high);
            assert!(
                (f64::from(found) - root).abs() < 1.0e-5 * root,
                "{index}: {found} against {root}"
            );
        }
        assert!(pressed > 400, "{pressed}");
    }
}
