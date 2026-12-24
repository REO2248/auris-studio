//! One instrument of the section: a bank of modes, whatever drives it, and its seat.

use auris_core::motion::MotionVoice;

use super::loose::Loose;
use super::scrape::{Guiro, Ratchet};
use super::strike::{Pulse, Solver};
use super::tables::HAMMER;
use super::vessel::Vessel;
use crate::physical::bars::contact_spectrum;
use crate::physical::rotors::{Rotor, Rotors, pole};
use crate::physical::{TICK, blow_scope};

/// Modes at or above this share of the sample rate are left out.
const BAND: f32 = 0.45;
/// The most modes a body has, the hammer's click with them.
pub(super) const MODES: usize = 18;
/// Heard sum, after the trim, below which a body is put to rest: 94 dB under full scale.
const ASLEEP: f32 = 2.0e-5;
/// Sum of a group of eight phasors below which it is not worth turning.
const STILL: f32 = 1.0e-8;
/// Seconds an ordered silence takes.
const FADE: f32 = 0.002;
/// Seconds in which the seat follows the width control.
const GLIDE: f32 = 0.010;
/// Size of the picture against full scale.
const DISPLAY: f32 = 4.0;
/// Modes that take impulses directly; the bodies that are scraped or rattled have no more.
pub(super) const RUNG: usize = 8;

/// One mode, of unit mass, as it is built.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Mode {
    pub hz: f32,
    /// Its whole loss, in nepers a second.
    pub nepers: f32,
    /// Its shape at the struck point.
    pub push: f32,
    /// Pascals at a metre for each unit of its phasor.
    pub hear: f32,
}

/// What sets a body going besides a solved strike.
pub(super) enum Drive {
    Struck,
    Rattled(Loose),
    Clapped(Vessel),
    Scraped(Guiro),
    Turned(Ratchet),
}

pub(super) struct Body {
    rate: f32,
    rotors: Rotors,
    /// As built, for the strokes to begin from.
    built: Vec<Mode>,
    /// As it is tuned, damped and struck now.
    modes: [Mode; MODES],
    count: usize,
    /// The hammer's own sound, a phasor of its own past the last mode.
    clicks: bool,
    /// What a unit impulse leaves in the output at rest, which is not sound.
    direct: f32,
    /// Ratio the body is tuned by, and how far it is muffled.
    tuning: f32,
    damping: f32,
    pub pulse: Pulse,
    pub drive: Drive,
    trim: f32,
    seat: f32,
    seat_now: f32,
    glide: f32,
    pub awake: bool,
    /// A stroke has begun that the last measurement did not hear.
    pub fresh: bool,
    pub moving: f32,
    pub loudest: f32,
    /// Samples left of an ordered silence, of how many.
    pub closing: usize,
    fade: usize,
    /// The last stroke's length and strength, for the picture.
    pub blow: (f32, f32),
}

impl Body {
    pub(super) fn new(built: Vec<Mode>, drive: Drive, clicks: bool, trim: f32, seat: f32) -> Self {
        let mut modes = [Mode::default(); MODES];
        modes[..built.len()].copy_from_slice(&built);
        Self {
            rate: 48_000.0,
            rotors: Rotors::default(),
            count: built.len(),
            built,
            modes,
            clicks,
            direct: 0.0,
            tuning: 1.0,
            damping: 0.0,
            pulse: Pulse::default(),
            drive,
            trim,
            seat,
            seat_now: seat,
            glide: 1.0,
            awake: false,
            fresh: false,
            moving: 0.0,
            loudest: 0.0,
            closing: 0,
            fade: 1,
            blow: (0.0, 0.0),
        }
    }

    /// The only method that allocates.
    pub(super) fn prepare(&mut self, rate: f32) {
        self.rate = rate;
        let phasors = self.count + usize::from(self.clicks);
        self.rotors.prepare(phasors);
        self.rotors.set_len(phasors);
        if matches!(self.drive, Drive::Struck) {
            self.pulse.prepare(rate);
        }
        match &mut self.drive {
            Drive::Struck => {}
            Drive::Rattled(loose) => loose.prepare(rate),
            Drive::Clapped(vessel) => vessel.prepare(rate),
            Drive::Scraped(guiro) => guiro.prepare(rate),
            Drive::Turned(ratchet) => ratchet.prepare(rate),
        }
        self.fade = (FADE * rate).ceil().max(1.0) as usize;
        self.glide = 1.0 - (-1.0 / (GLIDE * rate)).exp();
        self.rebuild();
    }

    pub(super) fn reset(&mut self) {
        self.clear();
        self.closing = 0;
        match &mut self.drive {
            Drive::Struck => {}
            Drive::Rattled(loose) => loose.reset(),
            Drive::Clapped(vessel) => vessel.rest(),
            Drive::Scraped(guiro) => guiro.rest(),
            Drive::Turned(ratchet) => ratchet.rest(),
        }
    }

    /// Stops everything where it is. Loose pins stay where they lie.
    fn clear(&mut self) {
        self.rotors.rest();
        self.pulse.clear();
        match &mut self.drive {
            Drive::Struck => {}
            Drive::Rattled(loose) => loose.stop(),
            Drive::Clapped(vessel) => vessel.rest(),
            Drive::Scraped(guiro) => guiro.rest(),
            Drive::Turned(ratchet) => ratchet.rest(),
        }
        self.awake = false;
        self.fresh = false;
        self.moving = 0.0;
        self.loudest = 0.0;
    }

    pub(super) fn close(&mut self) {
        if self.awake && self.closing == 0 {
            self.closing = self.fade;
        }
    }

    /// Whether something is still to come that the bank does not hold.
    pub(super) fn is_driven(&self) -> bool {
        self.pulse.is_playing()
            || match &self.drive {
                Drive::Struck => false,
                Drive::Rattled(loose) => loose.is_moving(),
                Drive::Clapped(vessel) => vessel.is_awake(),
                Drive::Scraped(guiro) => guiro.is_moving(),
                Drive::Turned(ratchet) => ratchet.is_moving(),
            }
    }

    pub(super) fn modes(&self) -> &[Mode] {
        &self.modes[..self.count]
    }

    /// Tunes the body by `tuning` and muffles it by `damping`, ringing or not.
    pub(super) fn tune(&mut self, tuning: f32, damping: f32) {
        if (tuning, damping) != (self.tuning, self.damping) {
            (self.tuning, self.damping) = (tuning, damping);
            if let Drive::Clapped(vessel) = &mut self.drive {
                vessel.tune(tuning);
            }
            self.rebuild();
        }
    }

    /// Takes the losses of `built` as well as its shapes: a body struck from rest.
    pub(super) fn lay(&mut self, built: &[Mode]) {
        self.built.copy_from_slice(built);
        for (mode, built) in self.modes.iter_mut().zip(&self.built) {
            mode.push = built.push;
        }
        self.rebuild();
    }

    /// Sets the shapes of the next stroke to `share` times the body's own.
    pub(super) fn strike_again(&mut self, share: impl Fn(usize) -> f32) {
        for (index, (mode, built)) in self.modes.iter_mut().zip(&self.built).enumerate() {
            mode.push = built.push * share(index);
        }
        self.set();
    }

    /// Sets the shapes of the next stroke to `share` times those of `built`: another spot.
    pub(super) fn strike_at(&mut self, built: &[Mode], share: impl Fn(usize) -> f32) {
        for (index, (mode, built)) in self.modes.iter_mut().zip(built).enumerate() {
            mode.push = built.push * share(index);
        }
        self.set();
    }

    /// Recomputes frequencies and losses from what was built.
    fn rebuild(&mut self) {
        for (mode, built) in self.modes.iter_mut().zip(&self.built) {
            mode.hz = built.hz * self.tuning;
            mode.nepers = built.nepers * (1.0 + 4.0 * self.damping) + 30.0 * self.damping;
            mode.hear = built.hear;
        }
        self.set();
        if self.clicks {
            let (radius, mass) = HAMMER;
            let turn = 343.0 / radius;
            let (cosine, sine) = pole(turn / std::f32::consts::TAU, turn, self.rate);
            let gain = click_gain(radius, mass);
            self.rotors.set(
                self.count,
                Rotor {
                    cosine,
                    sine,
                    drive: 1.0,
                    listen_re: gain,
                    listen_im: -gain,
                },
            );
        }
    }

    /// Hands the modes to the bank.
    fn set(&mut self) {
        let mut direct = 0.0;
        for (index, mode) in self.modes.iter().enumerate().take(self.count) {
            if mode.hz >= BAND * self.rate {
                self.rotors.set(index, Rotor::default());
                self.rotors.place(index, 0.0, 0.0);
                continue;
            }
            let (cosine, sine) = pole(mode.hz, mode.nepers, self.rate);
            // The force is shared between neighbouring samples, which softens the top.
            let turn = std::f32::consts::PI * mode.hz / self.rate;
            let drive = mode.push * (turn / turn.sin()).powi(2);
            self.rotors.set(
                index,
                Rotor {
                    cosine,
                    sine,
                    drive,
                    listen_re: 0.0,
                    listen_im: mode.hear,
                },
            );
            direct += mode.hear * drive * sine / ((1.0 - cosine).powi(2) + sine * sine);
        }
        self.direct = direct;
    }

    /// Solves a stroke against the body as it moves now and starts playing its force.
    pub(super) fn hit(
        &mut self,
        solver: &mut Solver,
        beater: &super::strike::Beater,
        speed: f32,
        stiffness: f32,
    ) {
        let (rotors, modes) = (&self.rotors, &self.modes[..self.count]);
        if solver.solve(beater, speed, stiffness, modes, |index| rotors.at(index)) {
            self.pulse.add(solver, self.rate);
            self.blow.0 = solver.seconds();
        }
    }

    /// Wakes the body for a stroke.
    pub(super) fn wake(&mut self, width: f32) {
        if !self.awake {
            self.awake = true;
            self.seat_now = self.seat * width;
        }
    }

    /// Gives every mode an impulse of its own.
    pub(super) fn knock(&mut self, impulses: &[f32; RUNG]) {
        knock(&mut self.rotors, impulses, self.count);
    }

    /// How much of a contact `seconds` long each mode takes.
    pub(super) fn spectrum(&self, seconds: f32) -> [f32; RUNG] {
        std::array::from_fn(|index| contact_spectrum(self.modes[index].hz, seconds))
    }

    /// The work of the control clock: how loud the body is, and whether it has stopped.
    pub(super) fn tick(&mut self, waiting: bool) {
        if !self.awake {
            return;
        }
        self.rotors.settle(STILL);
        let mut heard = 0.0;
        for index in 0..self.count {
            let (re, im) = self.rotors.at(index);
            heard += self.modes[index].hear.abs() * (re.abs() + im.abs());
        }
        if self.clicks {
            let (re, im) = self.rotors.at(self.count);
            heard += click_gain(HAMMER.0, HAMMER.1) * (re.abs() + im.abs());
        }
        self.moving = heard * self.trim;
        self.loudest = self.loudest.max(self.moving);
        let driven = self.is_driven();
        if !waiting && !self.pulse.is_playing() {
            self.fresh = false;
        }
        if self.moving < ASLEEP && !driven && !waiting && self.closing == 0 {
            self.clear();
        }
        if let Drive::Turned(ratchet) = &mut self.drive {
            ratchet.tick();
        }
    }

    /// Adds the next samples to `mid` and `side`.
    pub(super) fn render(&mut self, mid: &mut [f32], side: &mut [f32], width: f32) {
        if !self.awake {
            return;
        }
        let mut count = mid.len().min(TICK);
        if self.closing > 0 {
            // Not a sample further, or what is loose in the body would move on.
            count = count.min(self.closing);
        }
        let mut heard = [0.0_f32; TICK];
        let heard = &mut heard[..count];
        self.sound(heard);
        let target = self.seat * width;
        for ((sample, mid), side) in heard.iter().zip(mid).zip(side) {
            self.seat_now += (target - self.seat_now) * self.glide;
            let mut sample = sample * self.trim;
            if self.closing > 0 {
                self.closing -= 1;
                sample *= self.closing as f32 / self.fade as f32;
                if self.closing == 0 {
                    // Nothing after this sample is heard, and the bank is cleared.
                    self.awake = false;
                }
            }
            *mid += sample;
            *side += sample * self.seat_now;
        }
        if !self.awake {
            self.clear();
        }
    }

    /// Fills in the picture: the blow, how far each mode swings, and the first of them as the
    /// bulge of a skin seen from above.
    pub(super) fn observe(&self, picture: &mut MotionVoice) {
        picture.contact = 0.5;
        picture.excitation = f32::from(u8::from(self.is_driven()));
        blow_scope(self.blow.0, self.blow.1, &mut picture.scope);
        let scale = self.trim * DISPLAY;
        let swing = |index: usize| {
            let (re, im) = self.rotors.at(index);
            let size = scale * self.modes[index].hear.abs();
            (size * im, size * re.hypot(im))
        };
        for (index, size) in picture.partials.iter_mut().enumerate() {
            *size = if index < self.count {
                swing(index).1
            } else {
                0.0
            };
        }
        let partials = picture.partials;
        for (mode, size) in picture.modes.iter_mut().zip(partials) {
            *mode = size;
        }
        let middle: f32 = (0..self.count).map(|index| swing(index).0).sum();
        let side = (picture.points.len() as f32).sqrt().round().max(1.0) as usize;
        for (at, point) in picture.points.iter_mut().enumerate() {
            let across = |place: usize| (place as f32 + 0.5) / side as f32 * 2.0 - 1.0;
            let (x, y) = (across(at % side), across(at / side));
            *point = middle * (1.0 - x * x - y * y).max(0.0);
        }
    }

    fn sound(&mut self, out: &mut [f32]) {
        let count = self.count;
        let mut impulses = [0.0_f32; TICK];
        let impulses = &mut impulses[..out.len()];
        let modes = &self.modes[..count.min(RUNG)];
        match &mut self.drive {
            Drive::Struck if self.pulse.is_playing() => self.pulse.take(impulses),
            Drive::Clapped(vessel) if vessel.is_awake() => vessel.close(out, impulses),
            Drive::Rattled(loose) if loose.is_moving() => {
                return ring_knocked(&mut self.rotors, out, count, |given| {
                    loose.step(modes, given)
                });
            }
            Drive::Scraped(guiro) if guiro.is_moving() => {
                return ring_knocked(&mut self.rotors, out, count, |given| {
                    guiro.step(modes, given)
                });
            }
            Drive::Turned(ratchet) if ratchet.is_moving() => {
                return ring_knocked(&mut self.rotors, out, count, |given| {
                    ratchet.step(modes, given)
                });
            }
            _ => return self.rotors.ring(out),
        }
        self.rotors.ring_driven(impulses, out);
        for (sample, impulse) in out.iter_mut().zip(impulses) {
            *sample -= self.direct * *impulse;
        }
    }

    #[cfg(test)]
    pub(super) fn phasor(&self, index: usize) -> (f32, f32) {
        self.rotors.at(index)
    }

    #[cfg(test)]
    pub(super) fn place(&mut self, index: usize, re: f32, im: f32) {
        self.rotors.place(index, re, im);
    }
}

/// Pascals at a metre from a sphere of `radius` and `mass` that takes a unit impulse.
fn click_gain(radius: f32, mass: f32) -> f32 {
    1.204 * 343.0 * radius / mass
}

fn knock(rotors: &mut Rotors, impulses: &[f32; RUNG], count: usize) {
    for (index, impulse) in impulses.iter().enumerate().take(count) {
        let (re, im) = rotors.at(index);
        rotors.place(index, re + impulse, im);
    }
}

/// Rings the bank through `out`, asking `step` before every sample what the modes are given.
fn ring_knocked(
    rotors: &mut Rotors,
    out: &mut [f32],
    count: usize,
    mut step: impl FnMut(&mut [f32; RUNG]) -> bool,
) {
    let mut from = 0;
    for at in 0..out.len() {
        let mut given = [0.0; RUNG];
        if step(&mut given) {
            rotors.ring(&mut out[from..at]);
            knock(rotors, &given, count);
            from = at;
        }
    }
    rotors.ring(&mut out[from..]);
}
