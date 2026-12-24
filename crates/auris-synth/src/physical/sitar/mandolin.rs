//! The mandolin: four courses of two steel strings over a small stiff box, and the hand that
//! keeps one plectrum going across all of them.
//!
//! The losses, the corner of the pick, the noise, the levels of the body and the unevenness of
//! the hand were set until renders measured as two recorded mandolins and twenty-two recorded
//! tremolos do. The tuning is the instrument's, the resonances are from published measurements,
//! and the rest is plausible and no more: above all the few cents between the strings of a
//! course, the pull of the open courses and the time from one course to the next.

use super::super::TICK;
use super::super::body::{BodySpec, Crowd, Signature, seeded};
use super::{Build, MANDOLIN, Resonant, Voice};

const fn mode(hz: f32, q: f32, db: f32, lean: f32) -> Signature {
    Signature { hz, q, db, lean }
}

/// A small box: the air at 205 Hz, the top at 615, and what the plates do above them.
const BODY: BodySpec = BodySpec {
    signature: &[
        mode(205.0, 30.0, 2.0, 0.0),
        mode(398.0, 25.0, -12.0, 0.1),
        mode(615.0, 15.0, -2.0, -0.1),
        mode(775.0, 35.0, -6.0, 0.2),
        mode(918.0, 22.0, -8.0, -0.2),
        mode(1_040.0, 22.0, -9.0, 0.25),
        mode(1_149.0, 35.0, -10.0, -0.25),
        mode(1_260.0, 25.0, -8.0, 0.3),
        mode(1_430.0, 25.0, -10.0, -0.3),
    ],
    crowd: Crowd {
        span: (1_500.0, 7_000.0),
        spacing: (60.0, 60.0),
        q: (30.0, 30.0),
        lean: 0.5,
        seed: 0x0A1A_4D0E,
        variation: 0.0,
    },
    tilt: &[
        (200.0, -6.0),
        (1_000.0, -5.0),
        (1_800.0, -4.0),
        (3_000.0, -5.0),
        (5_000.0, -10.0),
        (8_000.0, -17.0),
    ],
    direct_db: -15.0,
    direct_span: (200.0, 4_000.0),
    floor_hz: 90.0,
    ceiling_hz: 0.0,
    reference: (200.0, 3_500.0),
};

/// Four courses in steel, G3 D4 A4 E5, picked 56 mm from the bridge.
pub(super) const BUILD: Build = Build {
    body: &BODY,
    strings: &[55, 62, 69, 76],
    // The open courses themselves.
    resonant: Resonant {
        strings: &[0.0, 7.0, 14.0, 21.0],
        tonic: 55.0,
        sustain: 0.35,
        coupling: 1.4,
    },
    stiffness: 5.2e-5,
    sustain: 0.53,
    tracking: 0.2,
    friction: 1.8,
    bending: 0.1,
    viscous: 1.2,
    decays: (1.0, 0.6),
    fellow: 1.0,
    bridge: 0.008,
    split: (2.1, 3.9),
    angle: 0.74,
    place: 0.8,
    corner: (2_500.0, 8.0),
    edge: 0.12,
    leave: 0.000_5,
    scrape: (3.0, (150.0, 1_500.0), 0.006),
    thump: (1.5, 0.002_8),
    tremolo: (11.5, 12.5),
    glide: 2.5,
    press: 0.010,
    gain: 1.011,
};

/// Hardness and noise of an up stroke, as shares of a down stroke's: a plectrum is the same on
/// both sides.
pub(super) const UP: (f32, f32) = (1.0, 1.0);
/// How much longer than the mean the gap after a down stroke is, and how far each gap wanders.
const UNEVEN: f32 = 0.099;
const WANDER: f32 = 0.173;
/// Seconds the plectrum takes from one course to the next.
const CROSSING: f32 = 0.002_5;

/// One hand, one plectrum: every held note of a tremolo takes its strokes from this clock, so
/// that a double stop stays together.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Hand {
    /// Samples to the next stroke, while the hand is going.
    wait: Option<f32>,
    strokes: u32,
    seed: u32,
}

fn held(voice: &Voice) -> bool {
    voice.kind == MANDOLIN && voice.sounding && voice.held
}

impl Hand {
    /// Samples from the last stroke to the next.
    fn gap(&self, rate: f32) -> f32 {
        let (slow, fast) = BUILD.tremolo;
        let uneven = if self.strokes.is_multiple_of(2) {
            1.0 + UNEVEN
        } else {
            1.0 - UNEVEN
        };
        let wander = 1.0 + WANDER * (2.0 * seeded(self.seed, 300 + self.strokes) - 1.0);
        rate / (slow + (fast - slow) * seeded(self.seed, 299)) * uneven * wander
    }

    /// Once a control tick: tells each held note when the plectrum reaches it.
    pub(super) fn tick(&mut self, voices: &mut [Voice], picking: bool, rate: f32) {
        let Some(first) = voices.iter().find(|voice| picking && held(voice)) else {
            self.wait = None;
            return;
        };
        let Some(wait) = self.wait else {
            *self = Self {
                seed: first.seed,
                ..Self::default()
            };
            self.wait = Some(self.gap(rate));
            return;
        };
        let wait = wait - TICK as f32;
        if wait > 0.0 {
            self.wait = Some(wait);
            return;
        }
        self.strokes = self.strokes.wrapping_add(1);
        let gap = self.gap(rate);
        self.wait = Some(wait + gap);
        let up = !self.strokes.is_multiple_of(2);
        for index in 0..voices.len() {
            // A note that has only just been picked waits for the stroke after this one.
            if !held(&voices[index]) || (voices[index].since as f32) < 0.5 * gap {
                continue;
            }
            let pitch = voices[index].pitch;
            let before = voices
                .iter()
                .filter(|other| held(other) && (other.pitch < pitch) != up && other.pitch != pitch)
                .count();
            voices[index].next_stroke = before as f32 * CROSSING * rate;
            voices[index].strokes = self.strokes.wrapping_sub(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::f32::consts::TAU;

    use super::super::super::body::Radiator;
    use super::super::super::{Model, Physical};
    use super::*;
    use crate::test_support::{Rig, goertzel, rms};
    use auris_core::{NoteEvent, Parameterized};
    use auris_dsp::{Biquad, BiquadCoefficients};

    const RATE: f32 = 48_000.0;

    fn rig(params: &[(&str, f32)]) -> Rig {
        let mut instrument = Physical::new(Model::Sitar);
        assert!(instrument.set_param_by_key("instrument", MANDOLIN as f32));
        for (key, value) in params {
            assert!(instrument.set_param_by_key(key, *value), "{key}");
        }
        Rig::new(Box::new(instrument), f64::from(RATE), 256, 2)
    }

    fn db(ratio: f32) -> f32 {
        20.0 * ratio.max(1.0e-12).log10()
    }

    fn median(mut of: Vec<f32>) -> f32 {
        of.sort_by(f32::total_cmp);
        of[of.len() / 2]
    }

    /// Seconds the octave round `hz` takes to lose sixty decibels, from the first fifteen after
    /// the first one of what is left to come.
    fn t60(audio: &[f32], hz: f32) -> f32 {
        let rate = f64::from(RATE);
        let mut octave = audio.to_vec();
        for _ in 0..2 {
            for corner in [
                BiquadCoefficients::highpass(rate, hz / 1.41, 0.707),
                BiquadCoefficients::lowpass(rate, hz * 1.41, 0.707),
            ] {
                Biquad::new(corner).process_block(&mut octave);
            }
        }
        let mut left = 0.0_f64;
        let mut to_come: Vec<f64> = octave
            .iter()
            .rev()
            .map(|sample| {
                left += f64::from(*sample).powi(2);
                left
            })
            .collect();
        to_come.reverse();
        let under = |db: f64| {
            to_come
                .iter()
                .position(|left| *left < to_come[0] * 10.0_f64.powf(-0.1 * db))
                .unwrap() as f32
        };
        (under(16.0) - under(1.0)) / RATE * 60.0 / 15.0
    }

    /// Mean frequency of the power in the first fifty milliseconds.
    fn centroid(audio: &[f32]) -> f32 {
        let window = TAU / 2_400.0;
        let start: Vec<f32> = audio[..2_400]
            .iter()
            .enumerate()
            .map(|(at, sample)| sample * (0.5 - 0.5 * (window * at as f32).cos()))
            .collect();
        let (mut power, mut moment) = (0.0, 0.0);
        for bin in 3..700 {
            let hz = 20.0 * f64::from(bin);
            let here = goertzel(&start, f64::from(RATE), hz).powi(2);
            power += here;
            moment += here * hz;
        }
        (moment / power) as f32
    }

    #[test]
    fn a_note_falls_and_shines_as_recorded_mandolins_do() {
        // The recorded ranges are of medians over every fret from G3 to C#5, and so are these.
        let notes: Vec<Vec<f32>> = (55..=73)
            .map(|key| rig(&[]).render(144_000, &[NoteEvent::note_on(0, key, 0.8)]))
            .collect();
        let each = |of: &dyn Fn(&[f32]) -> f32| median(notes.iter().map(|note| of(note)).collect());
        let mut last = f32::INFINITY;
        for (hz, range) in [
            (500.0, 1.6..5.0),
            (1_000.0, 1.5..4.0),
            (2_000.0, 0.8..2.0),
            (4_000.0, 0.3..1.3),
        ] {
            let seconds = each(&|note| t60(note, hz));
            println!("{hz} Hz dies in {seconds:.2} s");
            assert!(range.contains(&seconds), "{hz} Hz: {seconds} s");
            assert!(seconds < last, "{hz} Hz outlasts the octave under it");
            last = seconds;
        }
        for (at, range) in [(0.25, 3.0..11.0), (0.5, 5.0..16.0)] {
            let fell = each(&|note| {
                let levels: Vec<f32> = note.chunks(1_440).map(rms).collect();
                let top = levels.iter().copied().fold(0.0, f32::max);
                let from = (at * RATE) as usize - 720;
                db(top / rms(&note[from..from + 1_440]))
            });
            println!("{fell:.1} dB down after {at} s");
            assert!(range.contains(&fell), "{fell} dB after {at} s");
        }
        let bright = each(&centroid);
        println!("centroid {bright:.0} Hz");
        assert!((900.0..1_700.0).contains(&bright), "{bright} Hz");
    }

    #[test]
    fn the_box_speaks_at_its_air_and_at_its_top() {
        let mut body = Radiator::default();
        body.prepare(&BODY, 1.0, RATE);
        for (range, near) in [(120..450, 195..=295), (450..900, 570..=830)] {
            let peak = range
                .max_by(|a, b| {
                    let at = |hz: i32| body.response_db(hz as f32);
                    at(*a).total_cmp(&at(*b))
                })
                .unwrap();
            println!("the box peaks at {peak} Hz");
            assert!(near.contains(&peak), "{peak} Hz");
        }
    }

    #[test]
    fn every_fret_is_in_tune_and_speaks_at_every_touch() {
        for key in 55..=93_u8 {
            let hz = 440.0 * ((f64::from(key) - 69.0) / 12.0).exp2();
            for velocity in [0.05, 0.6, 1.0] {
                let audio = rig(&[]).render(67_200, &[NoteEvent::note_on(0, key, velocity)]);
                let at = |c: i32| {
                    let hz = hz * (f64::from(c) / 4_800.0).exp2();
                    goertzel(&audio[9_600..], f64::from(RATE), hz)
                };
                let heard = (-40..=40).max_by(|a, b| at(*a).total_cmp(&at(*b))).unwrap();
                let cents = f64::from(heard) * 0.25;
                println!("{key} at {velocity}: {cents:+.2} cents");
                assert!(cents.abs() <= 3.5, "{key} at {velocity}: {cents} cents");
                assert!(at(heard) > 1.0e-4, "{key} is silent at {velocity}");
            }
        }
    }

    #[test]
    fn a_chop_is_over_when_the_fingers_lift() {
        // A closed chord of G: every string is stopped, so letting go damps all of them.
        for key in [62, 67, 71, 79] {
            let audio = rig(&[("release", 0.09), ("sympathy", 0.0)]).render(
                9_600,
                &[
                    NoteEvent::note_on(0, key, 0.9),
                    NoteEvent::NoteOff { frame: 1_680, key },
                ],
            );
            let fell = db(rms(&audio[4_560..5_040])) - db(rms(&audio[1_200..1_680]));
            println!("{key}: {fell:.1} dB");
            assert!(fell < -20.0, "{key}: {fell} dB");
        }
    }

    #[test]
    fn a_note_leaves_the_other_strings_alone_and_no_two_strokes_are_one() {
        let hold = |more: &[NoteEvent]| {
            let mut events = vec![NoteEvent::note_on(0, 62, 0.8)];
            events.extend(more);
            let audio = rig(&[]).render(72_000, &events);
            goertzel(&audio[30_000..], f64::from(RATE), 293.665) as f32
        };
        let change = db(hold(&[NoteEvent::note_on(24_000, 71, 0.8)]) / hold(&[]));
        println!("held note changes by {change:.2} dB");
        assert!(change.abs() < 1.0, "{change} dB");
        let mut rig = rig(&[]);
        let mut stroke = || {
            let audio = rig.render(24_000, &[NoteEvent::note_on(0, 69, 0.8)]);
            rig.render(960_000, &[NoteEvent::NoteOff { frame: 0, key: 69 }]);
            audio
        };
        let (first, second) = (stroke(), stroke());
        let rest: Vec<f32> = first.iter().zip(&second).map(|(a, b)| a - b).collect();
        let null = db(rms(&rest) / rms(&first));
        println!("two strokes null to {null:.1} dB");
        assert!(null > -20.0, "{null} dB");
    }

    fn note(pitch: f32, seed: u32) -> Voice {
        Voice {
            kind: MANDOLIN,
            sounding: true,
            held: true,
            pitch,
            seed,
            next_stroke: f32::INFINITY,
            ..Voice::default()
        }
    }

    /// Samples at which each note is picked over `seconds`, a third note joining halfway.
    fn picked(seconds: f32) -> [Vec<f32>; 3] {
        let mut voices = vec![note(71.0, 3), note(64.0, 9), note(76.0, 5)];
        voices[2].sounding = false;
        let (mut hand, mut at) = (Hand::default(), [const { Vec::new() }; 3]);
        let ticks = (seconds * RATE) as usize / TICK;
        for tick in 0..ticks {
            if tick == ticks / 2 {
                voices[2] = note(76.0, 5);
            }
            hand.tick(&mut voices, true, RATE);
            for (voice, at) in voices.iter_mut().zip(&mut at) {
                voice.since += TICK as u32;
                if voice.next_stroke.is_finite() {
                    at.push((tick * TICK) as f32 + voice.next_stroke);
                    voice.next_stroke = f32::INFINITY;
                    voice.since = 0;
                }
            }
        }
        at
    }

    #[test]
    fn one_plectrum_picks_every_held_note() {
        let [high, low, late] = picked(6.0);
        assert_eq!(high.len(), low.len());
        for (stroke, (high, low)) in high.iter().zip(&low).enumerate() {
            // The first stroke of the hand is an up stroke: the note itself was the down stroke.
            let ahead = if stroke % 2 == 0 {
                low - high
            } else {
                high - low
            };
            assert!(
                (ahead - CROSSING * RATE).abs() < 1.0,
                "stroke {stroke}: {ahead}"
            );
        }
        assert!(
            late.len() * 2 + 2 >= low.len(),
            "{} of {}",
            late.len(),
            low.len()
        );
        for at in &late {
            let nearest = low
                .iter()
                .map(|low| (low - at).abs())
                .fold(f32::MAX, f32::min);
            assert!(nearest <= 2.0 * CROSSING * RATE + 1.0, "{nearest}");
        }
        let speed = low.len() as f32 / 6.0;
        assert!((10.0..13.5).contains(&speed), "{speed} strokes a second");
    }

    #[test]
    fn letting_go_stops_the_hand() {
        let mut voices = [note(64.0, 9)];
        let mut hand = Hand::default();
        hand.tick(&mut voices, true, RATE);
        assert!(hand.wait.is_some());
        voices[0].held = false;
        hand.tick(&mut voices, true, RATE);
        assert!(hand.wait.is_none());
    }
}
