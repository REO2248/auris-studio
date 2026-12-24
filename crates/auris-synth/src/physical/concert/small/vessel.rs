//! The whip's crack: two boards on a hinge, and the air that has to be out of the way before
//! they meet.
//!
//! The wedge of air between the boards is a spring and the air in the gap round it a mass, so
//! the closing boards excite a resonance that does not move as they close: both shrink together.
//! What is heard is how fast the outflow changes. At the speeds of a loud stroke the air in the
//! gap moves at a third of the speed of sound and the pressure swings by half an atmosphere, so
//! neither the spring nor the loss of the jet is taken as linear.

use std::f64::consts::PI;

const DENSITY: f64 = 1.204;
const SOUND: f64 = 343.0;
const VISCOSITY: f64 = 1.5e-5;
const PRESSURE: f64 = 101_325.0;
const GAMMA: f64 = 1.4;
/// Width and length of the boards, in metres, and the kilograms one of them swings.
const WIDTH: f64 = 0.045;
const LENGTH: f64 = 0.25;
const MASS: f64 = 0.1;
/// The angle at which the boards bottom out, and the one the spring returns them to.
const CLOSED: f64 = 0.000_8 / LENGTH;
const OPEN: f64 = 0.12;
/// How much of its speed a board keeps, and the rate at which the spring takes it back.
const BOUNCE: f64 = 0.15;
const SPRING: f64 = 60.0;
/// Seconds of the closing before the boards touch, and after they part until the air is still.
const LEAD: f64 = 0.001;
const STILL: f64 = 0.020;
/// Seconds in which the sound of one closing gives way to that of the next, and comes and goes.
const SEAM: f64 = 0.000_5;
/// Seconds after which another closing cuts off nothing that can be heard.
pub(super) const AGAIN: f32 = 0.010;

/// The boards' angle through one stroke.
#[derive(Clone, Copy, Default)]
struct Swing {
    /// Closing speed, in radians per second, and the length of the contact.
    speed: f64,
    contact: f64,
    /// How far the boards are pressed past the angle at which they touch.
    depth: f64,
}

impl Swing {
    fn new(speed: f64, contact: f64) -> Self {
        let turn = (1.0 - 2.0 / (1.0 + BOUNCE)).acos() / PI;
        Self {
            speed,
            contact,
            depth: speed
                * contact
                * (turn - 0.5 * (1.0 + BOUNCE) * (turn - (PI * turn).sin() / PI)),
        }
    }

    /// The angle `seconds` into the stroke. It never has to be held at a limit: a clamp would
    /// be a step of speed, whose crack doubles with the sample rate.
    fn angle(&self, seconds: f64) -> f64 {
        let Self {
            speed,
            contact,
            depth,
        } = *self;
        let touch = seconds - LEAD;
        let lowest = CLOSED + depth;
        if touch <= 0.0 {
            return lowest - speed * touch;
        }
        if touch < contact {
            let along = touch / contact;
            return lowest - speed * touch
                + 0.5 * (1.0 + BOUNCE) * speed * contact * (along - (PI * along).sin() / PI);
        }
        let after = touch - contact;
        let left = lowest - 0.5 * speed * contact * (1.0 - BOUNCE) - OPEN;
        OPEN + (left + (BOUNCE * speed + SPRING * left) * after) * (-SPRING * after).exp()
    }
}

pub(super) struct Vessel {
    rate: f64,
    /// Length of the mass of air in the gap.
    neck: f64,
    /// Angular frequency of the wedge, what turning by whole samples does to it, and the loss
    /// that does not depend on the angle: the sound that leaves.
    hertz: f64,
    warp: f64,
    leaves: f64,
    rubs: f64,
    swing: Swing,
    clock: usize,
    end: usize,
    angle: f64,
    turning: f64,
    /// Air beyond what the wedge would hold at rest, and the speed of the air in the gap.
    excess: f64,
    flow: f64,
    outflow: f64,
    /// What the air last sounded, and what of that the closing under way began from.
    last: f64,
    seam: f64,
}

/// Volume of the wedge, and area of the gap round it, for each radian.
const VOLUME: f64 = 0.5 * WIDTH * LENGTH * LENGTH;
const AREA: f64 = (WIDTH + LENGTH) * LENGTH;

impl Vessel {
    pub(super) fn new() -> Self {
        let mut vessel = Self {
            rate: 48_000.0,
            neck: 0.5 * WIDTH,
            hertz: 0.0,
            warp: 1.0,
            leaves: 0.0,
            rubs: 0.0,
            swing: Swing::default(),
            clock: 0,
            end: 0,
            angle: 0.0,
            turning: 0.0,
            excess: 0.0,
            flow: 0.0,
            outflow: 0.0,
            last: 0.0,
            seam: 0.0,
        };
        vessel.tune(1.0);
        vessel
    }

    pub(super) fn prepare(&mut self, rate: f32) {
        self.rate = f64::from(rate);
        self.rest();
        self.fit();
    }

    /// Moves the wedge's resonance by `ratio`.
    pub(super) fn tune(&mut self, ratio: f32) {
        self.neck = 0.5 * WIDTH / f64::from(ratio).powi(2);
        self.fit();
    }

    fn fit(&mut self) {
        self.hertz = SOUND * (AREA / (VOLUME * self.neck)).sqrt();
        let turn = self.hertz / self.rate;
        self.warp = (2.0 * (0.5 * turn).sin() / turn).powi(2);
        self.leaves = self.hertz * self.hertz * AREA / (8.0 * PI * SOUND * self.neck);
        self.rubs = (2.0 * VISCOSITY * self.hertz).sqrt() / LENGTH;
    }

    pub(super) fn rest(&mut self) {
        self.clock = 0;
        self.end = 0;
        self.last = 0.0;
    }

    pub(super) fn is_awake(&self) -> bool {
        self.clock < self.end
    }

    /// Starts closing at `speed` radians per second, wherever the boards were, to a contact of
    /// `contact` seconds. The air is already flowing.
    pub(super) fn strike(&mut self, speed: f32, contact: f32) {
        self.swing = Swing::new(f64::from(speed), f64::from(contact));
        self.clock = 0;
        self.end = ((LEAD + self.swing.contact + STILL) * self.rate).ceil() as usize;
        self.angle = self.swing.angle(0.0);
        self.turning = -self.swing.speed;
        let (volume, area) = (VOLUME * self.angle, AREA * self.angle);
        self.flow = VOLUME * self.swing.speed / area;
        let pressure = 0.5 * DENSITY * self.flow * self.flow.abs();
        self.excess = volume * ((pressure / PRESSURE).ln_1p() / GAMMA).exp_m1();
        self.outflow = 0.0;
        self.seam = self.last;
    }

    /// The next samples of the closing: adds the sound of the air to `out`, and puts what the
    /// boards give each other into `impulses`.
    pub(super) fn close(&mut self, out: &mut [f32], impulses: &mut [f32]) {
        let step = self.rate.recip();
        for (sample, impulse) in out.iter_mut().zip(impulses) {
            if !self.is_awake() {
                return;
            }
            self.clock += 1;
            let seconds = self.clock as f64 * step;
            let angle = self.swing.angle(seconds);
            // The mean speed over the sample, so that no volume is lost between samples.
            let turning = (angle - self.angle) * self.rate;
            let (volume, area) = (VOLUME * angle, AREA * angle);
            self.excess -= VOLUME * (angle - self.angle);
            let share = (self.excess / volume).max(-0.9);
            let pressure = PRESSURE * (GAMMA * share.ln_1p()).exp_m1();
            let loss = self.leaves * angle + self.rubs / angle;
            self.flow = (self.flow + step * self.warp * pressure / (DENSITY * self.neck))
                / (1.0 + 2.0 * loss * step + step * self.flow.abs() / (2.0 * self.neck));
            let through = area * self.flow;
            self.excess -= step * through;
            let outflow = through + VOLUME * turning;
            // The closing begins with the boards already moving and is cut off while the air
            // still stirs: neither may be a step.
            let sound = DENSITY * (outflow - self.outflow) * self.rate / (4.0 * PI);
            let along = |samples: usize| (samples as f64 * step / SEAM).min(1.0);
            let begun = 0.5 - 0.5 * (PI * along(self.clock)).cos();
            self.last = (sound * begun + self.seam * (1.0 - begun)) * along(self.end - self.clock);
            *sample += self.last as f32;
            self.outflow = outflow;
            let touch = seconds - LEAD;
            if touch > 0.0 && touch <= self.swing.contact + step {
                *impulse = (MASS * 0.5 * LENGTH * (turning - self.turning)) as f32;
            }
            (self.angle, self.turning) = (angle, turning);
        }
    }
}
