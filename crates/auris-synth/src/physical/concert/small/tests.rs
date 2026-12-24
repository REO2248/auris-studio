//! What each instrument of the section does, against the numbers it was built to.

use std::ops::RangeInclusive;

use auris_core::{AudioBuffer, Instrument, NoteEvent, PrepareContext, ProcessContext};
use auris_dsp::spectrum::SpectrumAnalyzer;

use super::super::{SMALL, controls, instrument};
use super::*;
use crate::physical::TICK;
use crate::physical::body::seeded;
use crate::test_support::{Rig, count_allocations, goertzel, max_step, peak, rms};
use auris_core::Parameterized;

const RATE: f32 = 48_000.0;
const RATES: [f32; 4] = [44_100.0, 48_000.0, 96_000.0, 192_000.0];
/// The pads whose contact is solved.
const SOLVED: [u8; 8] = [88, 89, 90, 91, 92, 93, 94, 102];

/// The section by itself, heard before the shell's gain.
struct Bench {
    small: Small,
    params: ParamBank,
    clock: usize,
}

impl Bench {
    fn new(rate: f32, settings: &[(&str, f32)]) -> Self {
        let mut params = ParamBank::new(controls(&[SMALL]));
        for (key, value) in settings {
            let id = params.descriptors().iter().find(|d| d.key == *key);
            let id = id.unwrap_or_else(|| panic!("no control `{key}`")).id;
            params.set(id, *value);
        }
        let mut small = Small::new();
        small.prepare(rate);
        small.configure(&params, 3);
        small.perform(&Performance::default());
        Self {
            small,
            params,
            clock: 0,
        }
    }

    fn set(&mut self, key: &str, value: f32) {
        let id = self.params.descriptors().iter().find(|d| d.key == key);
        self.params.set(id.unwrap().id, value);
        self.small.configure(&self.params, 3);
    }

    fn strike(&mut self, key: u8, velocity: f32, seed: u32) {
        self.press(key, velocity, seed, false);
    }

    fn press(&mut self, key: u8, velocity: f32, seed: u32, goes_on: bool) {
        let pad = pad_at(key);
        let note = Note {
            key,
            pitch: f32::from(key),
            velocity,
            pan: 0.0,
            touch: None,
            stolen: false,
            seed,
        };
        self.small.strike(pad, &note, goes_on, Quality::Standard);
        assert!(self.small.level(usize::from(pad.body)) > 0.0);
    }

    fn run(&mut self, samples: usize) -> Vec<f32> {
        let (mut mid, mut side) = (vec![0.0; samples], vec![0.0; samples]);
        let mut at = 0;
        while at < samples {
            let phase = self.clock % TICK;
            let count = (samples - at).min(TICK - phase);
            let (mid, side) = (&mut mid[at..at + count], &mut side[at..at + count]);
            self.small.render(mid, side, phase == 0);
            self.clock += count;
            at += count;
        }
        mid
    }

    fn body(&self, key: u8) -> &Body {
        &self.small.bodies[usize::from(pad_at(key).body)]
    }

    /// Hits of a pin, a ridge or a tooth so far.
    fn hits(&self, key: u8) -> u32 {
        match &self.body(key).drive {
            Drive::Rattled(loose) => loose.hits(),
            Drive::Scraped(guiro) => guiro.hits(),
            Drive::Turned(ratchet) => ratchet.hits(),
            _ => 0,
        }
    }

    /// Runs for `samples` and says at which of them something was hit.
    fn hit_times(&mut self, key: u8, samples: usize) -> Vec<f64> {
        let mut times = Vec::new();
        for sample in 0..samples {
            let before = self.hits(key);
            self.run(1);
            if self.hits(key) > before {
                times.push(sample as f64 / f64::from(self.small.rate));
            }
        }
        times
    }
}

fn pad_at(key: u8) -> &'static Pad {
    PADS.iter().find(|pad| pad.key == key).unwrap()
}

/// `seconds` of one stroke at 48 kHz.
fn stroke(key: u8, velocity: f32, seed: u32, seconds: f32) -> Vec<f32> {
    let mut bench = Bench::new(RATE, &[]);
    bench.strike(key, velocity, seed);
    bench.run((seconds * RATE) as usize)
}

fn db(ratio: f64) -> f64 {
    20.0 * ratio.max(1.0e-30).log10()
}

fn peak_level(samples: &[f32]) -> f64 {
    db(f64::from(peak(samples)))
}

/// Hertz and power of every bin of `samples`.
fn spectrum(samples: &[f32], rate: f32) -> Vec<(f64, f64)> {
    let size = samples.len().next_power_of_two().max(32_768);
    let mut analyzer = SpectrumAnalyzer::new(size);
    let mut power = vec![0.0; size / 2 + 1];
    assert!(analyzer.mean_square_bins(samples, &vec![1.0; samples.len()], &mut power));
    let bin = f64::from(rate) / size as f64;
    power
        .into_iter()
        .enumerate()
        .map(|(index, power)| (index as f64 * bin, power))
        .collect()
}

/// Mean frequency of the power between 500 Hz and 20 kHz.
fn centroid(samples: &[f32], rate: f32) -> f64 {
    centroid_from(500.0, samples, rate)
}

fn centroid_from(lowest: f64, samples: &[f32], rate: f32) -> f64 {
    let (mut along, mut total) = (0.0, 0.0);
    for (hz, power) in spectrum(samples, rate) {
        if (lowest..20_000.0).contains(&hz) {
            along += hz * power;
            total += power;
        }
    }
    along / total
}

/// Levels of the sixteen third octaves from 500 Hz, in decibels.
fn thirds(samples: &[f32]) -> Vec<f64> {
    let bins = spectrum(samples, RATE);
    (0..16)
        .map(|index| {
            let centre = 500.0 * (f64::from(index) / 3.0).exp2();
            let band = centre / 6.0_f64.recip().exp2()..centre * 6.0_f64.recip().exp2();
            let power: f64 = bins
                .iter()
                .filter(|(hz, _)| band.contains(hz))
                .map(|(_, power)| power)
                .sum();
            10.0 * (power + 1.0e-24).log10()
        })
        .collect()
}

/// Milliseconds from the loudest millisecond until `fall` decibels of the energy are left.
fn fall_ms(samples: &[f32], rate: f32, fall: f64) -> f64 {
    let width = (rate / 1_000.0) as usize;
    let energy: Vec<f64> = samples
        .chunks(width)
        .map(|chunk| chunk.iter().map(|s| f64::from(*s).powi(2)).sum())
        .collect();
    let loudest = (0..energy.len())
        .max_by(|a, b| energy[*a].total_cmp(&energy[*b]))
        .unwrap();
    let whole: f64 = energy[loudest..].iter().sum();
    let mut left = whole;
    for (index, slice) in energy[loudest..].iter().enumerate() {
        if 10.0 * (left / whole).log10() < -fall {
            return index as f64;
        }
        left -= slice;
    }
    f64::INFINITY
}

/// Cents from `hz` at which `samples` are strongest, within `range`.
fn cents(samples: &[f32], rate: f32, hz: f64, range: RangeInclusive<i32>) -> f64 {
    let strength = |cents: f64| goertzel(samples, f64::from(rate), hz * (cents / 1_200.0).exp2());
    range
        .map(f64::from)
        .max_by(|a, b| strength(*a).total_cmp(&strength(*b)))
        .unwrap()
}

/// The strongest bin between 500 Hz and 20 kHz.
fn strongest(samples: &[f32]) -> f64 {
    spectrum(samples, RATE)
        .into_iter()
        .filter(|(hz, _)| (500.0..20_000.0).contains(hz))
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .unwrap()
        .0
}

// --- Contacts ----------------------------------------------------------------------------

/// Solves `key`'s stroke at `speed` with the middle beater on a body at rest.
fn solved(key: u8, speed: f32) -> (Solver, Vec<Mode>) {
    let pad = pad_at(key);
    let beater = tables::beater(pad.body).unwrap();
    let modes = if pad.body == ANVIL {
        tables::anvil(usize::from(pad.stroke))
    } else {
        tables::modes(pad.body)
    };
    let mut solver = Solver::default();
    solver.prepare();
    assert!(
        solver.solve(&beater, speed, beater.stiffness(0.5), &modes, |_| (
            0.0, 0.0
        ))
    );
    (solver, modes)
}

/// How far mode `index` was set going, without what it lost during the contact.
fn given(solver: &Solver, modes: &[Mode], index: usize) -> f64 {
    let (curve, step) = solver.curve();
    let (re, im) = solver.left(index);
    let contact = curve.len() as f32 * step;
    f64::from(re.hypot(im) * (modes[index].nepers * contact).exp())
}

#[test]
fn a_solved_strike_matches_a_far_finer_one() {
    // Solved at 3.07 MHz in the prototype: roots of joules after one metre per second.
    for (key, expected) in [
        (88, &[0.05974, 0.04480, 0.00852, 0.00368][..]),
        (
            93,
            &[
                0.02763, 0.02772, 0.00660, 0.00649, 0.01634, 0.01410, 0.02856, 0.02876, 0.00497,
                0.00463, 0.01106, 0.01383,
            ],
        ),
    ] {
        let (solver, modes) = solved(key, 1.0);
        for (index, expected) in expected.iter().enumerate() {
            let off = db(given(&solver, &modes, index) / expected);
            assert!(off.abs() < 1.0, "key {key}, mode {index}: {off:.2} dB");
        }
    }
}

#[test]
fn the_replay_gives_the_body_what_was_solved() {
    for rate in RATES {
        for key in SOLVED {
            for velocity in [0.05, 0.3, 1.0] {
                let body = pad_at(key).body;
                let speed = tables::beater(body).unwrap().speed * soft(velocity, 1.3);
                let (solver, modes) = solved(key, speed);
                let mut played = Body::new(modes.clone(), Drive::Struck, false, 1.0, 0.0);
                played.prepare(rate);
                played.wake(0.0);
                played.pulse.add(&solver, rate);
                let mut samples = 0;
                while played.pulse.is_playing() {
                    played.render(&mut [0.0], &mut [0.0], 0.0);
                    samples += 1;
                }
                let (mut wrong, mut weight) = (0.0, 0.0);
                for (index, mode) in modes.iter().enumerate() {
                    let (re, im) = played.phasor(index);
                    let lost = (mode.nepers * samples as f32 / rate).exp();
                    let expected = given(&solver, &modes, index);
                    let off = db(f64::from(re.hypot(im) * lost) / expected);
                    let heard = (expected * f64::from(mode.hear)).powi(2);
                    wrong += heard * off * off;
                    weight += heard;
                }
                let wrong = (wrong / weight).sqrt();
                assert!(wrong < 0.5, "{rate} body {body} at {speed}: {wrong:.2} dB");
            }
        }
    }
}

#[test]
fn strokes_never_add_energy_and_no_force_ends_on_a_step() {
    let mut solver = Solver::default();
    solver.prepare();
    let mut most_steps = 0;
    for key in SOLVED {
        let pad = pad_at(key);
        let beater = tables::beater(pad.body).unwrap();
        let modes = if pad.body == ANVIL {
            tables::anvil(usize::from(pad.stroke))
        } else {
            tables::modes(pad.body)
        };
        for trial in 0..500_u32 {
            let random = |index: u32| seeded(trial.wrapping_mul(7_919) + u32::from(key), index);
            let moving = 10.0_f32.powf(random(0) * 2.5 - 3.0);
            let at = |index: usize| {
                let place = 10 + 2 * index as u32;
                (
                    moving * (4.0 * random(place) - 2.0),
                    moving * (4.0 * random(place + 1) - 2.0),
                )
            };
            let speed = beater.speed * soft(random(1), 1.3);
            let energy = |modal: &dyn Fn(usize) -> (f32, f32), speed: f32| {
                let modal: f64 = (0..modes.len())
                    .map(|index| {
                        let (re, im) = modal(index);
                        f64::from(re).powi(2) + f64::from(im).powi(2)
                    })
                    .sum();
                0.5 * (modal + f64::from(beater.mass) * f64::from(speed).powi(2))
            };
            let before = energy(&at, speed);
            if !solver.solve(&beater, speed, beater.stiffness(random(2)), &modes, at) {
                continue;
            }
            let after = energy(&|index| solver.left(index), solver.exit_speed());
            assert!(
                after <= 1.001 * before,
                "key {key}, trial {trial}: {}",
                after / before
            );
            let (curve, _) = solver.curve();
            most_steps = most_steps.max(curve.len());
            let last = curve[curve.len() - 1];
            assert!(last <= 0.01 * curve.iter().copied().fold(0.0, f32::max));
        }
    }
    assert!(most_steps <= 770, "{most_steps}");
}

#[test]
fn no_mode_is_heard_better_than_it_loses() {
    for body in 0..BODIES as u8 {
        let tables = [tables::modes(body), tables::anvil(1)];
        for modes in &tables[..if body == ANVIL { 2 } else { 1 }] {
            assert!(modes.len() < body::MODES);
            for mode in modes {
                let radiated = (mode.hear / tables::HEARD).powi(2);
                assert!(radiated <= mode.nepers, "body {body}, {} Hz", mode.hz);
            }
        }
    }
}

// --- Every pad ---------------------------------------------------------------------------

#[test]
fn every_pad_speaks_softly() {
    for pad in PADS {
        let level = |velocity| peak_level(&stroke(pad.key, velocity, 7, 1.0));
        let under = level(1.0) - level(0.05);
        println!("{}: {under:.1} dB", pad.name);
        assert!((3.0..45.0).contains(&under) || pad.held, "{under}");
        assert!(under < 45.0);
    }
}

#[test]
fn louder_is_louder_with_any_beater() {
    for key in SOLVED {
        let mut bright = Vec::new();
        for hardness in [0.0, 0.25, 0.5, 1.0] {
            let mut bench = Bench::new(RATE, &[("hardness", hardness)]);
            let mut last = f64::NEG_INFINITY;
            for velocity in [0.05, 0.1, 0.2, 0.3, 0.5, 0.65, 0.8, 1.0] {
                bench.small.reset();
                bench.clock = 0;
                bench.strike(key, velocity, 3);
                let heard = bench.run(7_200);
                let level = peak_level(&heard);
                assert!(level > last, "key {key}, {hardness}, {velocity}: {level}");
                last = level;
                if velocity == 0.65 {
                    bright.push(centroid_from(100.0, &heard, RATE));
                }
            }
        }
        assert!(bright[3] > bright[0], "key {key}: {bright:?}");
    }
}

#[test]
fn strokes_vary_but_modes_do_not() {
    let spread = |key: u8| {
        let takes: Vec<Vec<f64>> = (0..8)
            .map(|seed| {
                let heard = stroke(key, 0.7, 1_000 + 77 * seed, 1.0);
                // The rattle rather than the blow, and otherwise the stroke.
                let from = if key == 58 { 2_400 } else { 0 };
                thirds(&heard[from..from + 7_200])
            })
            .collect();
        let mean = |values: &mut dyn Iterator<Item = f64>| {
            let values: Vec<f64> = values.collect();
            values.iter().sum::<f64>() / values.len() as f64
        };
        let average: Vec<f64> = (0..16)
            .map(|band| mean(&mut takes.iter().map(|take| take[band])))
            .collect();
        let top = average.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let bands: Vec<usize> = (0..16).filter(|band| average[*band] > top - 30.0).collect();
        // Without the overall level of each take.
        let shape: Vec<Vec<f64>> = takes
            .iter()
            .map(|take| {
                let level = mean(&mut bands.iter().map(|band| take[*band]));
                bands.iter().map(|band| take[*band] - level).collect()
            })
            .collect();
        let variances = (0..bands.len()).map(|band| {
            let centre = mean(&mut shape.iter().map(|take| take[band]));
            shape
                .iter()
                .map(|take| (take[band] - centre).powi(2))
                .sum::<f64>()
                / 7.0
        });
        mean(&mut variances.into_iter()).sqrt()
    };
    for (keys, least) in [
        (&[88, 89, 90, 91, 92, 95][..], 1.2),
        (&[93, 94, 102], 1.8),
        (&[73, 58], 0.7),
    ] {
        for key in keys {
            let spread = spread(*key);
            println!("key {key}: {spread:.2} dB");
            assert!((least..6.0).contains(&spread), "key {key}: {spread:.2} dB");
        }
    }
    let lines: Vec<f64> = (0..8)
        .map(|seed| cents(&stroke(88, 0.7, 50 + seed, 0.3), RATE, 425.0, -20..=20))
        .collect();
    assert!(lines.iter().all(|line| line.abs() < 5.0), "{lines:?}");
}

#[test]
fn a_second_stroke_adds() {
    for key in [93, 94] {
        let mut twice = Bench::new(RATE, &[]);
        let mut once = Bench::new(RATE, &[]);
        for bench in [&mut once, &mut twice] {
            bench.strike(key, 1.0, 5);
        }
        let before = once.run(24_000);
        twice.run(24_000);
        twice.strike(key, 0.2, 6);
        let (alone, both) = (once.run(960), twice.run(960));
        let gained = db(f64::from(rms(&both[240..480]) / rms(&alone[240..480])));
        assert!(gained > -0.2, "key {key}: {gained:.2} dB");
        let own = max_step(&before[19_000..]);
        let at_once = max_step(&both[..10]) / own;
        println!("key {key}: {gained:+.2} dB, largest step {at_once:.2} of its own");
        // The anvil has fallen so far by then that the new stroke is the louder of the two.
        assert!(
            at_once < if key == 93 { 1.5 } else { 2.0 },
            "key {key}: {at_once:.2}"
        );
        // No more than the two sounds have between them, so nothing jumps.
        let new = max_step(&stroke(key, 0.2, 6, 0.01));
        assert!(max_step(&both) < 1.3 * (own + new));
    }
}

#[test]
fn a_finished_body_sleeps() {
    for (key, seconds) in [
        (88, 1.0),
        (92, 1.0),
        (93, 8.0),
        (94, 3.0),
        (102, 3.0),
        (95, 0.5),
        (73, 1.0),
        (58, 5.0),
    ] {
        let mut bench = Bench::new(RATE, &[]);
        bench.strike(key, 1.0, 9);
        let body = usize::from(pad_at(key).body);
        let mut ticks = 0;
        while bench.small.level(body) > 0.0 {
            assert!(bench.small.level(body) >= 1.0e-6);
            bench.run(TICK);
            ticks += 1;
            assert!(ticks < 48_000, "key {key} never sleeps");
        }
        let took = (ticks * TICK) as f32 / RATE;
        println!("key {key}: asleep after {took:.2} s");
        assert!(took < seconds, "key {key}: {took:.2} s");
        assert_eq!(peak(&bench.run(480)), 0.0);
    }
}

// --- Temple blocks -----------------------------------------------------------------------

#[test]
fn temple_blocks_speak_at_their_pitch() {
    for (index, (hz, nepers)) in tables::TEMPLE_BLOCKS.into_iter().enumerate() {
        for rate in RATES {
            let mut bench = Bench::new(rate, &[]);
            let key = 88 + index as u8;
            bench.strike(key, 0.7, 11);
            let heard = bench.run((0.15 * rate) as usize);
            let off = cents(&heard, rate, f64::from(hz), -40..=40);
            assert!(off.abs() <= 5.0, "block {index} at {rate}: {off} cents");
            // The first mode's loss, from its phasor.
            let mut size = || {
                let (re, im) = bench.body(key).phasor(0);
                let size = f64::from(re.hypot(im));
                bench.run((0.02 * rate) as usize);
                size
            };
            let fell = db(size() / size()) / 0.02;
            let built = 8.686 * f64::from(nepers);
            assert!((fell / built - 1.0).abs() < 0.05, "{fell} against {built}");
        }
    }
}

#[test]
fn wood_and_metal_are_tuned_apart() {
    for (key, control, hz) in [(88, "wood_tune", 425.0), (93, "metal_tune", 3_077.0)] {
        let mut bench = Bench::new(RATE, &[(control, 7.0)]);
        bench.strike(key, 0.7, 11);
        let heard = bench.run(24_000);
        let off = cents(&heard, RATE, hz * (7.0_f64 / 12.0).exp2(), -40..=40);
        assert!(off.abs() <= 8.0, "{control}: {off} cents");
    }
}

// --- Finger cymbals and anvil ------------------------------------------------------------

#[test]
fn finger_cymbals_beat() {
    let heard = stroke(93, 0.8, 21, 2.0);
    for hz in [3_077.0, 3_094.0, 3_171.0, 3_186.0] {
        let off = cents(&heard, RATE, hz, -6..=6);
        assert!(off.abs() <= 5.0, "{hz} Hz: {off} cents");
        let strength = goertzel(&heard, 48_000.0, hz);
        assert!(strength > 3.0 * goertzel(&heard, 48_000.0, 3_133.0));
    }
    // The second group stands a little over an octave above the first.
    let bins = spectrum(&heard, RATE);
    let middle = |low: f64, high: f64| {
        let group = bins.iter().filter(|(hz, _)| (low..high).contains(hz));
        let (along, total) = group.fold((0.0, 0.0), |sum, (hz, power)| {
            (sum.0 + hz * power, sum.1 + power)
        });
        along / total
    };
    let ratio = middle(6_400.0, 7_200.0) / middle(2_900.0, 3_400.0);
    assert!((ratio / 2.17 - 1.0).abs() < 0.05, "{ratio}");
}

#[test]
fn metal_on_metal_speaks_at_once() {
    for (key, most) in [(93, 0.5), (94, 0.5)] {
        let heard = stroke(key, 1.0, 21, 0.05);
        let top = peak(&heard);
        let first = heard.iter().position(|s| s.abs() > 0.1 * top).unwrap();
        let last = heard.iter().position(|s| s.abs() > 0.9 * top).unwrap();
        let rise = (last - first) as f32 / 48.0;
        println!("key {key}: {rise:.2} ms");
        assert!(rise <= most, "key {key} rises in {rise:.2} ms");
    }
}

#[test]
fn damping_mutes_the_metal() {
    for (key, expected) in [
        (93, [1_554.0, 174.0, 37.0]),
        (94, [439.0, 117.0, 36.0]),
        (102, [393.0, 116.0, 37.0]),
    ] {
        for (damping, expected) in [0.0, 0.25, 1.0].into_iter().zip(expected) {
            let mut bench = Bench::new(RATE, &[("damping", damping)]);
            // The mean of a few strokes: each weighs the modes its own way.
            let mut took = 0.0;
            for seed in 0..6 {
                bench.small.reset();
                bench.clock = 0;
                bench.strike(key, 1.0, 300 + seed);
                let heard = bench.run(if damping == 0.0 { 6 * 48_000 } else { 48_000 });
                took += fall_ms(&heard, RATE, 20.0) / 6.0;
            }
            println!("key {key}, damping {damping}: {took:.0} ms ({expected})");
            assert!(
                (took / expected - 1.0).abs() < 0.2,
                "{key}, {damping}: {took}"
            );
        }
    }
    // A hand laid on a ringing cymbal, by automation.
    let mut bench = Bench::new(RATE, &[]);
    bench.strike(93, 0.9, 1);
    bench.run(9_600);
    bench.set("damping", 1.0);
    let heard = bench.run(9_600);
    assert!(db(f64::from(rms(&heard[..480]) / rms(&heard[4_800..5_280]))) > 25.0);
}

#[test]
fn the_anvil_has_two_spots() {
    for (key, hz) in [(94, 6_093.0), (102, 2_904.0)] {
        let mut right = 0;
        for seed in 0..5 {
            let heard = stroke(key, 1.0, 40 + seed, 3.0);
            right += u32::from((strongest(&heard) - hz).abs() < 15.0);
            let fell = fall_ms(&heard, RATE, 20.0);
            println!("key {key}: {} Hz, {fell} ms", strongest(&heard));
            assert!((218.0..=462.0).contains(&fell), "key {key}: {fell} ms");
        }
        assert!(right >= 4, "key {key} led with {hz} Hz {right} times of 5");
    }
}

// --- Whip --------------------------------------------------------------------------------

#[test]
fn a_faster_whip_is_brighter() {
    let bright = |velocity| centroid(&stroke(95, velocity, 3, 0.1), RATE);
    let (slow, fast) = (bright(0.3), bright(1.0));
    println!("whip centroid {slow:.0} to {fast:.0} Hz");
    assert!((1_000.0..2_200.0).contains(&(fast - slow)), "{slow} {fast}");
    assert!(fall_ms(&stroke(95, 1.0, 3, 0.2), RATE, 20.0) <= 77.0);
    let energy = |rate: f32| {
        let mut bench = Bench::new(rate, &[]);
        bench.strike(95, 1.0, 3);
        let heard = bench.run((0.2 * rate) as usize);
        heard.iter().map(|s| f64::from(*s).powi(2)).sum::<f64>() / f64::from(rate)
    };
    let apart = 10.0 * (energy(192_000.0) / energy(48_000.0)).log10();
    println!("192 against 48 kHz: {apart:.2} dB");
    assert!(apart.abs() < 1.0, "{apart:.2} dB");
}

#[test]
fn a_whip_struck_again_at_once_claps_again() {
    let mut bench = Bench::new(RATE, &[]);
    bench.strike(95, 1.0, 3);
    let first = bench.run(240);
    bench.strike(95, 1.0, 4);
    let second = bench.run(2_400);
    let apart = peak_level(&second[144..]) - peak_level(&first);
    assert!(apart.abs() < 6.0, "{apart}");
    // Where the second closing begins there is no step beyond the first clap's own ringing.
    let seam = max_step(&second[232..256]);
    let own = max_step(&stroke(95, 1.0, 3, 0.02)[440..520]);
    assert!(seam < 1.5 * own, "{seam} against {own}");
}

// --- Ratchet -----------------------------------------------------------------------------

#[test]
fn the_ratchet_turns_until_released() {
    let mut bench = Bench::new(RATE, &[]);
    bench.strike(96, 1.0, 3);
    let times = bench.hit_times(96, 96_000);
    println!("first click after {:.0} ms", 1_000.0 * times[0]);
    for quarter in 0..8 {
        let span = 0.25 * f64::from(quarter)..0.25 * f64::from(quarter + 1);
        assert!(times.iter().any(|time| span.contains(time)), "{span:?}");
    }
    let steady = times.iter().filter(|time| **time > 0.4).count() as f64 / 1.6;
    assert!((52.0..64.0).contains(&steady), "{steady} a second");
    bench.small.release(usize::from(RATCHET));
    let after = bench.hit_times(96, 24_000);
    println!("{steady:.1} a second; after key-up {after:?}");
    assert!(after.iter().all(|time| *time <= 0.15), "{after:?}");
    assert_eq!(bench.small.level(usize::from(RATCHET)), 0.0);

    let mut fast = Bench::new(RATE, &[("roll_rate", 2.0)]);
    fast.strike(96, 1.0, 3);
    let times = fast.hit_times(96, 96_000);
    let doubled = times.iter().filter(|time| **time > 0.4).count() as f64 / 1.6;
    assert!((doubled / steady - 2.0).abs() < 0.2, "{doubled}");
}

#[test]
fn the_ratchet_wheel_repeats() {
    let mut bench = Bench::new(RATE, &[]);
    bench.strike(96, 1.0, 3);
    bench.run(24_000);
    let (mut sizes, mut sound) = (Vec::new(), Vec::new());
    let mut from = None;
    for _ in 0..96_000 {
        let before = bench.hits(96);
        sound.extend(bench.run(1));
        if bench.hits(96) > before {
            from = Some(sound.len());
        }
        // The two milliseconds of each click.
        if let Some(at) = from
            && sound.len() == at + 96
        {
            sizes.push(f64::from(rms(&sound[at..])));
            from = None;
        }
    }
    let related = |lag: usize| {
        let (a, b) = (&sizes[..sizes.len() - lag], &sizes[lag..]);
        let mean = |x: &[f64]| x.iter().sum::<f64>() / x.len() as f64;
        let (ma, mb) = (mean(a), mean(b));
        let sum = |f: &dyn Fn(f64, f64) -> f64| {
            a.iter().zip(b).map(|(a, b)| f(a - ma, b - mb)).sum::<f64>()
        };
        sum(&|a, b| a * b) / (sum(&|a, _| a * a) * sum(&|_, b| b * b)).sqrt()
    };
    println!("{} clicks, {:.2} a turn apart", sizes.len(), related(12));
    assert!(related(12) > 0.8, "{}", related(12));
    assert!(related(7) < 0.5, "{}", related(7));
    let bright = centroid(&sound, RATE);
    println!("ratchet centroid {bright:.0} Hz");
    assert!((6_000.0..8_900.0).contains(&bright), "{bright}");
}

// --- Guiro -------------------------------------------------------------------------------

#[test]
fn the_guiro_follows_the_hand() {
    for (key, ridges) in [(73, 20), (74, 50)] {
        let mut bench = Bench::new(RATE, &[]);
        bench.strike(key, 0.65, 3);
        let times = bench.hit_times(key, 72_000);
        assert!(
            (2 * ridges - 2..=2 * ridges).contains(&times.len()),
            "{}",
            times.len()
        );
        // From ridge to ridge, which is every other impulse.
        let gaps: Vec<f64> = times
            .windows(3)
            .step_by(2)
            .map(|times| times[2] - times[0])
            .collect();
        let (least, most) = gaps.iter().fold((f64::INFINITY, 0.0_f64), |(a, b), gap| {
            (a.min(*gap), b.max(*gap))
        });
        println!(
            "key {key}: ridges {:.1} to {:.1} ms",
            least * 1e3,
            most * 1e3
        );
        assert!(most / least > 1.5);
        let heard = stroke(key, 0.65, 3, 1.4);
        // The ridges make a comb of every mode, so a mode is weighed whole.
        let bins = spectrum(&heard, RATE);
        let weigh = |hz: f64| {
            let near = bins.iter().filter(|(at, _)| (at / hz - 1.0).abs() < 0.1);
            10.0 * near.map(|(_, power)| power).sum::<f64>().log10()
        };
        let line = weigh(1_785.0);
        for other in [1_190.0, 2_700.0, 3_600.0, 5_200.0] {
            println!("key {key}: {other} Hz {:+.1} dB", weigh(other) - line);
            assert!(weigh(other) < line, "key {key}: {other} Hz");
        }
        let bright = centroid(&heard, RATE);
        assert!(
            (1_700.0..3_100.0).contains(&bright),
            "key {key}: {bright} Hz"
        );
    }
}

// --- Vibraslap ---------------------------------------------------------------------------

/// Level of each `ms` of `samples`, in decibels.
fn envelope(samples: &[f32], ms: f32) -> Vec<f64> {
    samples
        .chunks_exact((ms * RATE / 1_000.0) as usize)
        .map(|chunk| db(f64::from(rms(chunk))))
        .collect()
}

/// Milliseconds after which the loudness of `samples` best repeats itself, from 12 to 26.
fn period(samples: &[f32]) -> f64 {
    let quarter = (RATE / 4_000.0) as usize;
    let level: Vec<f64> = samples
        .chunks_exact(quarter)
        .map(|chunk| f64::from(rms(chunk)))
        .collect();
    let mean = level.iter().sum::<f64>() / level.len() as f64;
    let related = |lag: usize| {
        level
            .iter()
            .zip(&level[lag..])
            .map(|(a, b)| (a - mean) * (b - mean))
            .sum::<f64>()
    };
    (48..104)
        .max_by(|a, b| related(*a).total_cmp(&related(*b)))
        .unwrap() as f64
        * 0.25
}

#[test]
fn the_vibraslap_keeps_time() {
    let heard = stroke(58, 0.65, 3, 4.0);
    let (early, late) = (
        period(&heard[4_800..28_800]),
        period(&heard[38_400..62_400]),
    );
    println!("clacks {early} then {late} ms apart");
    assert!((17.0..=20.0).contains(&early) && (17.0..=20.0).contains(&late));
    assert!((late / early - 1.0).abs() <= 0.03);
    for velocity in [0.65, 1.0] {
        let heard = stroke(58, velocity, 3, 4.0);
        let level = envelope(&heard, 20.0);
        let top = level.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let active = 0.02 * (level.iter().rposition(|l| *l > top - 30.0).unwrap() + 1) as f64;
        let slap = peak_level(&heard[..480]) - db(f64::from(rms(&heard[4_800..24_000])));
        let slope = (level[5] - level[(active / 0.02) as usize - 1]) / (active - 0.12);
        let bright = centroid(&heard[..24_000], RATE);
        println!(
            "{velocity}: -30 dB at {active:.2} s, {slope:.1} dB/s, first {slap:.1} dB over, {bright:.0} Hz"
        );
        assert!((1.3..=2.7).contains(&active), "{velocity}: {active} s");
        assert!(
            (3_800.0..5_300.0).contains(&bright),
            "{velocity}: {bright} Hz"
        );
    }
}

// --- The section as a whole --------------------------------------------------------------

#[test]
fn strokes_wait_in_line() {
    for rate in RATES {
        let mut bench = Bench::new(rate, &[]);
        for (index, key) in SOLVED.into_iter().enumerate() {
            bench.strike(key, 1.0, 60 + index as u32);
        }
        let spacing = (rate / 1_500.0).ceil() as usize;
        // The anvil has two strokes on one body: each begins when its turn comes.
        let mut begun = Vec::new();
        for sample in 0..spacing * SOLVED.len() {
            let before = bench.small.waiting.iter().flatten().count();
            bench.run(1);
            let after = bench.small.waiting.iter().flatten().count();
            begun.extend((after..before).map(|_| sample));
        }
        let expected: Vec<usize> = (0..SOLVED.len()).map(|n| n * spacing).collect();
        assert_eq!(begun, expected, "{rate}");
        for key in SOLVED {
            assert!(bench.small.level(usize::from(pad_at(key).body)) > 0.0);
        }
    }
    // Twice within the wait: once, with the later velocity.
    let mut twice = Bench::new(RATE, &[]);
    let mut once = Bench::new(RATE, &[]);
    for bench in [&mut once, &mut twice] {
        bench.strike(93, 0.5, 1);
        bench.run(1);
    }
    twice.strike(94, 0.3, 2);
    twice.strike(94, 0.9, 3);
    once.strike(94, 0.9, 3);
    assert_eq!(twice.run(4_800), once.run(4_800));
}

fn on(frame: u32, key: u8, velocity: f32) -> NoteEvent {
    NoteEvent::note_on(frame, key, velocity)
}

fn off(frame: u32, key: u8) -> NoteEvent {
    NoteEvent::NoteOff { frame, key }
}

/// Every pad over and over, with the ratchet held, let go and taken again.
fn busy() -> Vec<NoteEvent> {
    let mut events = vec![on(3, 96, 0.4)];
    for n in 0..48_u32 {
        let pad = &PADS[(n * 5) as usize % PADS.len()];
        if !pad.held {
            events.push(on(n * 211, pad.key, seeded(n, 3).max(0.05)));
        }
        match n % 12 {
            5 => events.push(off(n * 211 + 40, 96)),
            8 => events.push(on(n * 211 + 77, 96, 0.9)),
            _ => {}
        }
    }
    // A chord on one sample.
    events.extend(SOLVED.map(|key| on(11_000, key, 1.0)));
    events.sort_by_key(NoteEvent::frame);
    events
}

#[test]
fn any_block_and_a_reset_play_the_same_samples() {
    let events = busy();
    let render = |block: usize| {
        let mut rig = Rig::new(Box::new(instrument(&[SMALL])), 48_000.0, block, 2);
        rig.render_stereo(24_000, &events)
    };
    let mut rig = Rig::new(Box::new(instrument(&[SMALL])), 48_000.0, 256, 2);
    let reference = rig.render_stereo(24_000, &events);
    assert!(peak(&reference.0) > 0.01);
    rig.instrument.reset();
    assert!(
        rig.render_stereo(24_000, &events) == reference,
        "after a reset"
    );
    for block in [1, 64, 250, 333, 1024] {
        assert!(render(block) == reference, "in blocks of {block}");
    }
}

#[test]
fn a_ratchet_taken_again_in_time_never_stopped() {
    let render = |events: &[NoteEvent]| {
        let mut rig = Rig::new(Box::new(instrument(&[SMALL])), 48_000.0, 256, 2);
        rig.render(48_000, events)
    };
    let unbroken = render(&[on(0, 96, 0.8)]);
    let taken = render(&[on(0, 96, 0.8), off(20_000, 96), on(20_960, 96, 0.8)]);
    assert!(unbroken == taken);
}

#[test]
fn every_control_at_both_ends_stays_finite_and_bounded() {
    for rate in [44_100.0, 48_000.0, 88_200.0, 96_000.0, 192_000.0] {
        for end in [0.0, 1.0] {
            let mut kit = instrument(&[SMALL]);
            for key in [
                "hardness",
                "damping",
                "roll_rate",
                "wood_tune",
                "metal_tune",
                "width",
            ] {
                let span = kit.descriptor_for_key(key).unwrap();
                let value = span.min + end * (span.max - span.min);
                assert!(kit.set_param_by_key(key, value));
            }
            let mut rig = Rig::new(Box::new(kit), rate, 256, 2);
            let (left, right) = rig.render_stereo(rate as usize, &busy());
            for channel in [left, right] {
                assert!(channel.iter().all(|sample| sample.is_finite()));
                let top = peak(&channel);
                assert!(top < 4.0 && top > 1.0e-3, "{rate}, {end}: {top}");
            }
        }
    }
}

#[test]
fn no_width_is_exactly_mono_and_each_pad_has_a_seat() {
    for pad in PADS {
        let mut rig = Rig::new(Box::new(instrument(&[SMALL])), 48_000.0, 256, 2);
        let (left, right) = rig.render_stereo(4_800, &[on(0, pad.key, 0.8)]);
        let side = f64::from(rms(&right)) / f64::from(rms(&left));
        let seat = f64::from(tables::seat(pad.body));
        assert!(
            (side - (1.0 + seat) / (1.0 - seat)).abs() < 0.02,
            "{}",
            pad.name
        );
        rig.instrument.reset();
        rig.set_param("width", 0.0);
        rig.instrument.reset();
        let (left, right) = rig.render_stereo(4_800, &[on(0, pad.key, 0.8)]);
        assert!(left == right, "{}", pad.name);
    }
}

#[test]
fn a_silenced_body_fades_and_can_be_struck_at_once() {
    for pad in PADS {
        let body = usize::from(pad.body);
        let mut bench = Bench::new(RATE, &[]);
        bench.strike(pad.key, 1.0, 3);
        let ringing = bench.run(2_400);
        bench.small.silence(body);
        let fading = bench.run(480);
        assert!(
            max_step(&fading) <= 1.2 * max_step(&ringing),
            "{}",
            pad.name
        );
        assert_eq!(peak(&fading[97..]), 0.0, "{}", pad.name);
        assert_eq!(bench.small.level(body), 0.0);
        bench.strike(pad.key, 1.0, 3);
        bench.run(2_400);
        bench.small.silence(body);
        bench.strike(pad.key, 1.0, 3);
        assert!(
            peak(&bench.run(4_800)[96..]) > 0.3 * peak(&ringing),
            "{}",
            pad.name
        );
    }
}

#[test]
fn playing_allocates_nothing() {
    let mut kit = instrument(&[SMALL]);
    kit.prepare(&PrepareContext::new(48_000.0, 256, 2));
    let mut buffer = AudioBuffer::stereo(256, 48_000.0);
    let ctx = ProcessContext::realtime(48_000.0, 256, 0, 120.0, true);
    // More strokes than voices, on every pad.
    let events: Vec<NoteEvent> = (0..40)
        .map(|n| on(n * 5, PADS[n as usize % PADS.len()].key, 1.0))
        .collect();
    let controls: Vec<_> = kit.parameters().iter().map(|p| (p.id, p.max)).collect();
    let allocations = count_allocations(|| {
        for round in 0..40 {
            kit.process(
                if round % 4 == 0 { &events } else { &[] },
                &mut buffer,
                &ctx,
            );
            let (id, most) = controls[round % controls.len()];
            kit.set_param(id, most);
        }
    });
    assert_eq!(allocations, 0);
}

/// Prints what the trims are set from, over eight strokes: `trim += aim - printed peak`.
#[test]
#[ignore = "a measurement, not a check"]
fn print_levels() {
    for pad in PADS {
        let (mut top, mut loudest) = (0.0, 0.0);
        for seed in 0..8 {
            let heard = stroke(pad.key, 1.0, 500 + seed, 2.0);
            top += peak_level(&heard) / 8.0;
            let most = heard
                .windows(6_000)
                .step_by(480)
                .map(|window| f64::from(rms(window)))
                .fold(0.0, f64::max);
            loudest += db(most) / 8.0;
        }
        println!(
            "{:18} peak {top:6.1} dB, loudest 125 ms {loudest:6.1} dB, trim {:6.1}",
            pad.name,
            tables::trim_db(pad.body)
        );
    }
}

/// Prints how long the dearest blocks of 128 frames take, in microseconds.
#[test]
#[ignore = "a measurement, not a check"]
fn print_worst_blocks() {
    use std::time::Instant;
    for rate in [48_000.0, 192_000.0] {
        for hardness in [0.0, 0.25, 0.5, 1.0] {
            let mut worst = [0.0_f64; 3];
            for velocity in [0.05, 0.2, 0.5, 0.8, 1.0] {
                // The four dearest, every solved pad in a row, and one pair of cymbals.
                for (row, keys) in [&[93, 94, 102, 88][..], &SOLVED, &[93]].iter().enumerate() {
                    let mut bench = Bench::new(rate, &[("hardness", hardness)]);
                    let mut least = f64::INFINITY;
                    for take in 0..15 {
                        bench.run(TICK - bench.clock % TICK);
                        for key in keys.iter() {
                            bench.strike(*key, velocity, 7 + take);
                        }
                        let frames = if row == 1 { 256 } else { 128 };
                        let (mut mid, mut side) = ([0.0; TICK], [0.0; TICK]);
                        let started = Instant::now();
                        for _ in 0..frames / TICK {
                            bench.small.render(&mut mid, &mut side, true);
                        }
                        least = least.min(started.elapsed().as_secs_f64() * 1.0e6);
                        bench.run(9_600);
                    }
                    worst[row] = worst[row].max(least);
                }
            }
            let [four, all, one] = worst;
            println!(
                "{rate} Hz, hardness {hardness}: four {four:.0} us, all eight in 256 frames \
                 {all:.0} us, cymbals {one:.0} us"
            );
        }
    }
}
