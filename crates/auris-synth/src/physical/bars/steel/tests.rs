//! What makes it a celesta, in numbers read off two recorded instruments: rings of seconds from
//! a box twenty decibels louder than its plate, a ping that is gone in a third of a second, and a
//! touch that brightens faster than it gets loud.

use auris_core::NoteEvent;

use super::*;
use crate::test_support::{Rig, count_allocations, peak};
use crate::{Model, Physical};

const RATE: f64 = 48_000.0;

fn celesta_in_blocks(rate: f64, block: usize) -> Rig {
    let mut rig = Rig::new(Box::new(Physical::new(Model::Mallet)), rate, block, 2);
    rig.set_param("bar", 6.0);
    rig
}

fn celesta(rate: f64) -> Rig {
    celesta_in_blocks(rate, 256)
}

/// The plates alone, without the action's knocks.
fn plates(rate: f64) -> Rig {
    let mut rig = celesta(rate);
    rig.set_param("key_noise", 0.0);
    rig.set_param("pedal_noise", 0.0);
    rig
}

fn on(pitch: u8, velocity: f32) -> NoteEvent {
    NoteEvent::note_on(0, pitch, velocity)
}

fn off(frame: usize, key: u8) -> NoteEvent {
    NoteEvent::NoteOff {
        frame: frame as u32,
        key,
    }
}

fn pedal(frame: usize, value: f32) -> NoteEvent {
    NoteEvent::Controller {
        frame: frame as u32,
        number: 64,
        value,
    }
}

fn hz(key: u8) -> f64 {
    440.0 * ((f64::from(key) - 69.0) / 12.0).exp2()
}

fn db(ratio: f64) -> f64 {
    20.0 * ratio.max(1.0e-12).log10()
}

fn median(mut values: Vec<f64>) -> f64 {
    values.sort_by(f64::total_cmp);
    values[values.len() / 2]
}

/// Amplitude of the line at `hz`, in dB, through a window whose skirts are under -90.
fn line_db(samples: &[f32], rate: f64, hz: f64) -> f64 {
    let (mut re, mut im, mut weight) = (0.0, 0.0, 0.0);
    for (n, sample) in samples.iter().enumerate() {
        let x = TAU * n as f64 / samples.len() as f64;
        let w =
            0.358_75 - 0.488_29 * x.cos() + 0.141_28 * (2.0 * x).cos() - 0.011_68 * (3.0 * x).cos();
        let (sine, cosine) = (TAU * hz * n as f64 / rate).sin_cos();
        re += w * f64::from(*sample) * cosine;
        im += w * f64::from(*sample) * sine;
        weight += w;
    }
    db(2.0 * re.hypot(im) / weight)
}

fn span(samples: &[f32], rate: f64, from: f64, to: f64) -> &[f32] {
    &samples[(from * rate) as usize..(to * rate) as usize]
}

/// Cents off `key`, from the turn of the fundamental's phase between two windows.
fn cents(samples: &[f32], rate: f64, key: u8) -> f64 {
    let near = |cents: i32| {
        let hz = hz(key) * (f64::from(cents) / 12_000.0).exp2();
        (line_db(span(samples, rate, 0.1, 0.9), rate, hz), cents)
    };
    let best = (-100..=100)
        .map(near)
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .unwrap();
    f64::from(best.1) / 10.0
}

/// The fundamental and the other partials of a note, 4 to 254 ms after its stroke, in dB.
struct Heard {
    fundamental: f64,
    /// Ratio to the fundamental, and level against it.
    others: Vec<(f64, f64)>,
}

impl Heard {
    fn of(samples: &[f32], rate: f64, key: u8) -> Self {
        let early = span(samples, rate, 0.004, 0.254);
        let fundamental = line_db(early, rate, hz(key));
        let others = (1..MOTIONS.len())
            .map(|mode| row(mode, f64::from(key))[0])
            .filter(|ratio| ratio * hz(key) < (0.45 * rate).min(20_000.0))
            .map(|ratio| (ratio, line_db(early, rate, ratio * hz(key)) - fundamental))
            .collect();
        Self {
            fundamental,
            others,
        }
    }

    fn note(key: u8, velocity: f32, rate: f64) -> Self {
        let samples = plates(rate).render((0.26 * rate) as usize, &[on(key, velocity)]);
        Self::of(&samples, rate, key)
    }

    /// The strongest partial that is an overtone rather than the slow first twist.
    fn strongest(&self) -> f64 {
        self.others
            .iter()
            .filter(|(ratio, _)| *ratio > 2.6)
            .map(|(_, level)| *level)
            .fold(f64::NEG_INFINITY, f64::max)
    }

    /// All of the partials together.
    fn energy(&self) -> f64 {
        let sum: f64 = self
            .others
            .iter()
            .map(|(_, level)| 10.0_f64.powf(level / 10.0))
            .sum();
        10.0 * sum.log10()
    }
}

/// Seconds the fundamental takes to fall 60 dB, from windows centred on `from` and `to`.
fn t60(samples: &[f32], rate: f64, key: u8, from: f64, to: f64) -> f64 {
    let level = |at: f64| line_db(span(samples, rate, at - 0.1, at + 0.1), rate, hz(key));
    60.0 * (to - from) / (level(from) - level(to))
}

fn held_t60(rig: &mut Rig, rate: f64, key: u8) -> f64 {
    t60(
        &rig.render((1.6 * rate) as usize, &[on(key, 0.6)]),
        rate,
        key,
        0.4,
        1.4,
    )
}

/// How many of `keys` pass, of how many: at least nine in ten have to.
fn most(keys: impl Iterator<Item = u8>, what: &str, pass: impl Fn(u8) -> Result<(), String>) {
    let (mut count, mut failed) = (0, Vec::new());
    for key in keys {
        count += 1;
        if let Err(why) = pass(key) {
            failed.push(format!("{key}: {why}"));
        }
    }
    println!("{what}: {} of {count}; {failed:?}", count - failed.len());
    assert!(failed.len() * 10 <= count, "{what}: {failed:?}");
}

fn within(value: f64, low: f64, high: f64) -> Result<(), String> {
    if (low..=high).contains(&value) {
        Ok(())
    } else {
        Err(format!("{value:.1}"))
    }
}

#[test]
fn every_key_speaks_at_once_and_in_tune() {
    for frame in [0, 32] {
        for velocity in [0.05, 0.9] {
            let samples = plates(RATE).render(256, &[NoteEvent::note_on(frame, 60, velocity)]);
            assert!(peak(&samples) > 0.0, "frame {frame}, velocity {velocity}");
        }
    }
    for key in (48..=113).step_by(5) {
        for velocity in [0.05, 0.3, 0.6, 0.95] {
            let samples = plates(RATE).render(44_000, &[on(key, velocity)]);
            let cents = cents(&samples, RATE, key);
            assert!(cents.abs() < 3.0, "key {key} at {velocity}: {cents} cents");
        }
    }
}

#[test]
fn a_plate_rings_for_seconds_and_no_two_quite_alike() {
    for (key, low, high) in [
        (48, 6.0, 12.0),
        (60, 5.5, 10.0),
        (72, 5.0, 9.0),
        (84, 3.5, 6.5),
        (96, 2.2, 3.5),
        (108, 1.2, 2.2),
    ] {
        let seconds = held_t60(&mut plates(RATE), RATE, key);
        println!("key {key}: {seconds:.2} s");
        assert!(
            (low..=high).contains(&seconds),
            "key {key} rings {seconds} s"
        );
    }
    let rings: Vec<f64> = (48..=104)
        .map(|key| held_t60(&mut plates(RATE), RATE, key))
        .collect();
    let apart: Vec<f64> = rings
        .windows(2)
        .map(|pair| (pair[0] / pair[1]).max(pair[1] / pair[0]))
        .collect();
    assert!(apart.iter().all(|ratio| *ratio < 2.0), "{apart:?}");
    let middle = median(apart);
    assert!((1.03..1.3).contains(&middle), "neighbours differ {middle}");
}

#[test]
fn no_overtone_comes_near_the_note() {
    for key in 48..=113 {
        let strongest = Heard::note(key, 1.0, RATE).strongest();
        assert!(strongest < -23.0, "key {key}: {strongest:.1} dB");
    }
}

#[test]
fn a_harder_touch_is_louder_and_brighter_faster_than_louder() {
    for key in (48..=113).step_by(3) {
        let rise =
            Heard::note(key, 0.9, RATE).fundamental - Heard::note(key, 0.3, RATE).fundamental;
        assert!((11.0..24.0).contains(&rise), "key {key}: {rise:.1} dB");
    }
    most(60..=104, "growth of the ping", |key| {
        let grown = |velocity| Heard::note(key, velocity, RATE).strongest();
        within(grown(0.9) - grown(0.3), 7.0, 21.0)
    });
}

#[test]
fn it_is_nearly_a_pure_tone() {
    most(60..=104, "hard", |key| {
        within(Heard::note(key, 0.9, RATE).energy(), -52.0, -24.0)
    });
    most(60..=104, "soft", |key| {
        within(Heard::note(key, 0.3, RATE).energy(), -61.0, -41.0)
    });
    most(48..=59, "bottom octave", |key| {
        within(Heard::note(key, 0.6, RATE).energy(), -40.0, -16.0)
    });
    most(48..=59, "its ringer", |key| {
        let twist = Heard::note(key, 0.6, RATE).others[2].1;
        within(twist, -45.0, -23.0)
    });
}

#[test]
fn the_keyboard_is_level() {
    let octaves: Vec<f64> = (48..=96)
        .step_by(12)
        .map(|low| {
            let keys = low..low + 12;
            median(
                keys.map(|key| Heard::note(key, 0.6, RATE).fundamental)
                    .collect(),
            )
        })
        .collect();
    let mean = octaves.iter().sum::<f64>() / octaves.len() as f64;
    println!("{octaves:.1?}");
    assert!(
        octaves.iter().all(|level| (level - mean).abs() < 1.5),
        "{octaves:.1?}"
    );
}

#[test]
fn the_box_makes_the_note_and_shortens_it() {
    let play = |body: f32| {
        let mut rig = plates(RATE);
        rig.set_param("body", body);
        rig.render(96_000, &[on(50, 0.6)])
    };
    let (boxed, bare) = (play(0.7), play(0.0));
    let gain = Heard::of(&boxed, RATE, 50).fundamental - Heard::of(&bare, RATE, 50).fundamental;
    assert!((17.0..23.0).contains(&gain), "{gain} dB");
    let ring = |samples: &[f32]| t60(samples, RATE, 50, 0.4, 1.8);
    let (short, long) = (ring(&boxed), ring(&bare));
    println!("box {gain:.1} dB, {short:.1} s for {long:.1} s");
    assert!(long > 2.0 * short, "{short} s for {long} s");
}

#[test]
fn the_box_takes_a_few_turns_to_fill() {
    for (key, low, high) in [(50_u8, 15.0, 28.0), (72, 4.0, 9.0), (96, 0.6, 2.0)] {
        // The fundamental's envelope, off the state itself: a filter would add its own rise.
        let mut steel = engine(RATE as f32);
        steel.start(0, &note(f32::from(key), 0.6), Quality::Standard, 0.0);
        let mut envelope = Vec::new();
        for _ in 0..4_800 {
            let (mut mid, mut side) = ([0.0], [0.0]);
            steel.render(&mut mid, &mut side, false);
            let voice = &steel.voices[0];
            let ears = voice.coupling.solve(voice.hold.unwrap()).1;
            let sound = [0, 1].map(|i| {
                let (re, im) = voice.rotors.at(i);
                mul(
                    ears[i],
                    div((f64::from(re), f64::from(im)), voice.pair.scale[i]),
                )
            });
            envelope.push(size(add(sound[0], sound[1])));
        }
        let top = envelope.iter().copied().fold(0.0, f64::max);
        let at = envelope.iter().position(|level| *level > 0.5 * top);
        let milliseconds = at.unwrap() as f64 / RATE * 1.0e3;
        println!("key {key}: {milliseconds:.1} ms");
        assert!(
            (low..high).contains(&milliseconds),
            "key {key}: {milliseconds} ms"
        );
    }
}

#[test]
fn no_stroke_is_a_copy_of_the_last() {
    for key in [52.0, 64.0, 76.0, 88.0, 100.0, 110.0] {
        for velocity in [0.4, 0.9] {
            // Two fresh instruments: the ring of a first stroke would hide a copy.
            let play = |seed: u32| {
                let mut steel = engine(RATE as f32);
                let blow = Note {
                    seed,
                    ..note(key, velocity)
                };
                steel.start(0, &blow, Quality::Standard, 0.0);
                run(&mut steel, 12_000)
            };
            let (first, second) = (play(1), play(2));
            let apart = energy(first.iter().zip(&second).map(|(a, b)| a - b));
            let null = 10.0 * (apart / energy(first.iter().copied())).log10();
            println!("key {key} at {velocity}: {null:.0} dB");
            assert!((-75.0..-20.0).contains(&null), "key {key}: {null:.0} dB");
        }
    }
}

fn energy(samples: impl Iterator<Item = f32>) -> f64 {
    samples.map(|x| f64::from(x).powi(2)).sum()
}

/// What `steel` plays over `frames`, before the shell's gains.
fn run(steel: &mut Steel, frames: usize) -> Vec<f32> {
    let mut out = Vec::new();
    while out.len() < frames {
        let (mut mid, mut side) = ([0.0; TICK], [0.0; TICK]);
        steel.render(&mut mid, &mut side, true);
        out.extend(mid);
    }
    out
}

/// An engine by itself, as the family sets it up.
fn engine(rate: f32) -> Steel {
    let mut steel = Steel::default();
    steel.prepare(rate, 24);
    steel.configure(DEFAULTS);
    steel
}

const DEFAULTS: Settings = Settings {
    hardness: 0.35,
    position: 0.42,
    decay: 1.5,
    damping: 0.0,
    body: 0.7,
    release: 0.35,
    key_noise: 0.0,
    pedal_noise: 0.0,
    playing: true,
};

fn note(pitch: f32, velocity: f32) -> Note {
    Note {
        key: pitch.round() as u8,
        pitch,
        velocity,
        pan: 0.0,
        touch: None,
        stolen: false,
        seed: 1,
    }
}

/// Joules in a voice's plate and box.
fn joules(voice: &Voice, rate: f32) -> f64 {
    // The pushes are those of the last blow's steps, whether or not it is over.
    let pace = f64::from(rate) * voice.steps as f64;
    let w = voice.coupling.w;
    let amplitude = [0, 1].map(|i| {
        let (re, im) = voice.rotors.at(i);
        div((f64::from(re), f64::from(im)), voice.pair.scale[i])
    });
    let whole = |s: [C; 2]| size(add(mul(s[0], amplitude[0]), mul(s[1], amplitude[1])));
    let pair = 2.0 * w * w * (whole(voice.pair.plate).powi(2) + whole(voice.pair.air).powi(2));
    let others: f64 = (2..voice.modes)
        .map(|i| {
            let (z, contact) = ((-voice.loss[i], TAU * voice.hz[i]), voice.hammer.modes[i]);
            let radius = (z.0 / pace).exp();
            let (sine, cosine) = (z.1 / pace).sin_cos();
            let held = size(div((radius * cosine - 1.0, radius * sine), z));
            let scale = f64::from(contact.push_re).hypot(f64::from(contact.push_im)) / held;
            let (re, im) = voice.rotors.at(i);
            let state = f64::from(re).powi(2) + f64::from(im).powi(2);
            z.1 * f64::from(contact.reach.abs()) * state / (2.0 * scale)
        })
        .sum();
    pair + others
}

#[test]
fn a_blow_never_makes_energy() {
    let mut most = 0.0_f64;
    for case in 0..2_000_u32 {
        let u = |j: u32| seeded(case, 90 + j);
        let rate = [44_100.0, 48_000.0, 88_200.0, 96_000.0, 192_000.0][case as usize % 5];
        let quality = [Quality::Draft, Quality::Standard, Quality::High][case as usize % 3];
        let mut steel = Steel::default();
        steel.prepare(rate, 1);
        steel.configure(Settings {
            hardness: u(0),
            body: u(1),
            position: 0.05 + 0.45 * u(2),
            ..DEFAULTS
        });
        let mut blow = note((41.0 + 72.0 * u(3)).round(), 0.02 + 0.98 * u(4));
        blow.seed = case;
        let (mut mid, mut side) = ([0.0; TICK], [0.0; TICK]);
        if case % 2 == 0 {
            // Half of the plates are still moving from a blow before.
            steel.start(0, &blow, quality, 0.0);
            for _ in 0..30 + case % 17 {
                steel.render(&mut mid, &mut side, false);
            }
            blow.velocity = 0.02 + 0.98 * u(5);
            blow.seed = case ^ 0xFFFF;
        }
        steel.start(0, &blow, quality, 0.0);
        let voice = &steel.voices[0];
        let mass = 1.0e-3
            * line(
                f64::from(blow.pitch).clamp(48.0, 113.0),
                &[(48.0, 4.1), (72.0, 3.3), (108.0, 1.9)],
            );
        let hammer = |voice: &Voice| 0.5 * mass * f64::from(voice.hammer.exit_speed()).powi(2);
        let before = joules(voice, rate) + hammer(voice);
        while steel.voices[0].hammer.is_striking() {
            steel.render(&mut mid[..1], &mut side[..1], false);
        }
        let voice = &steel.voices[0];
        let kept = (joules(voice, rate) + hammer(voice)) / before;
        most = most.max(kept);
        assert!(kept < 1.000_1, "case {case}, key {}: {kept}", blow.pitch);
    }
    println!("most of the energy kept: {most:.4}");
}

#[test]
fn a_key_struck_again_finds_its_plate_ringing() {
    let mut rig = plates(RATE);
    rig.render(24_000, &[pedal(0, 1.0), on(72, 0.6), off(6_000, 72)]);
    let before = rig.render(200, &[]);
    let after = rig.render(200, &[on(72, 0.6)]);
    let step = (after[0] - 2.0 * before[199] + before[198]).abs();
    assert!(step < 0.01 * peak(&before), "{step} of {}", peak(&before));
    let ring = rig.render(76_800, &[]);
    assert_eq!(rig.instrument.active_voices(), 1);
    let fresh = held_t60(&mut plates(RATE), RATE, 72);
    let again = t60(&ring, RATE, 72, 0.4, 1.4);
    assert!((again / fresh - 1.0).abs() < 0.05, "{again} s for {fresh}");

    // A chord under the pedal is not eaten by a tremolo above it.
    let mut rig = plates(RATE);
    let chord = [48, 55, 60, 64, 67, 71];
    let mut events = vec![pedal(0, 1.0)];
    for key in chord {
        events.extend([on(key, 0.7), off(4_800, key)]);
    }
    for stroke in 0..36 {
        let (at, key) = (9_600 + stroke * 4_000, [84, 88][stroke % 2]);
        events.push(NoteEvent::note_on(at as u32, key, 0.6));
        events.push(off(at + 3_000, key));
    }
    let samples = rig.render(158_000, &events);
    let end = &samples[146_000..];
    for key in chord {
        let level = line_db(end, RATE, hz(key));
        assert!(level > -75.0, "key {key} is at {level:.0} dB");
    }
    assert!(rig.instrument.active_voices() <= 9);
}

#[test]
fn two_notes_on_one_key_have_one_plate_and_the_last_key_up_damps_it() {
    let mut rig = plates(RATE);
    rig.render(9_600, &[on(72, 0.6)]);
    rig.render(9_600, &[on(72, 0.6)]);
    assert_eq!(rig.instrument.active_voices(), 2);
    let level = |samples: &[f32]| line_db(&samples[2_400..], RATE, hz(72));
    let ringing = level(&rig.render(9_600, &[]));
    let first = level(&rig.render(9_600, &[off(0, 72)]));
    assert!(ringing - first < 3.0, "{ringing} to {first} dB");
    assert_eq!(rig.instrument.active_voices(), 1);
    let second = level(&rig.render(9_600, &[off(0, 72)]));
    assert!(first - second > 15.0, "{first} to {second} dB");
}

#[test]
fn the_felt_lands_softly_and_the_pedal_keeps_it_off() {
    let at = |samples: &[f32], key, from: f64| {
        line_db(span(samples, RATE, from, from + 0.05), RATE, hz(key))
    };
    for key in (48..=113).step_by(5) {
        let samples = plates(RATE).render(48_000, &[on(key, 0.6), off(24_000, key)]);
        let fell = at(&samples, key, 0.449) - at(&samples, key, 0.65);
        println!("key {key}: {fell:.0} dB in 150 ms");
        assert!(fell > 20.0, "key {key} fell {fell:.0} dB");
        // The box goes on sounding after the plate of the lowest key is stopped.
        assert!(key != 48 || fell < 35.0, "the box is cut off: {fell:.0} dB");
        // Where the felt meets the plate the note steps by less than a fifth of a decibel.
        let (before, landed) = (&samples[23_500..24_000], &samples[24_000..24_002]);
        let jump = (landed[0] - 2.0 * before[499] + before[498]).abs();
        let own = before
            .windows(3)
            .map(|w| (w[2] - 2.0 * w[1] + w[0]).abs())
            .fold(0.0, f32::max);
        let step = db(f64::from((jump - own).max(0.0) / peak(before)));
        println!("    lands with a step of {step:.0} dB");
        assert!(step < -32.6, "key {key}: {step:.0} dB");
    }
    let released = |lift: f32| {
        let samples = plates(RATE).render(96_000, &[pedal(0, lift), on(72, 0.6), off(9_600, 72)]);
        t60(&samples, RATE, 72, 0.4, 0.8)
    };
    let held = t60(
        &plates(RATE).render(96_000, &[on(72, 0.6)]),
        RATE,
        72,
        0.4,
        0.8,
    );
    let (whole, half, none) = (released(1.0), released(0.5), released(0.0));
    println!("held {held:.2} s; pedal down {whole:.2}, half {half:.2}, up {none:.2}");
    assert!((whole / held - 1.0).abs() < 0.05);
    assert!(half < 0.5 * whole && half > 1.5 * none, "{half}");
}

#[test]
fn the_controls_reach_a_note_already_ringing() {
    let mut rig = plates(RATE);
    let play = rig.render(76_800, &[on(72, 0.6)]);
    let before = t60(&play, RATE, 72, 0.4, 1.4);
    rig.set_param("decay", 6.0);
    let after = t60(&rig.render(192_000, &[]), RATE, 72, 0.4, 3.8);
    let longer = after / before;
    assert!((longer - 4.0).abs() < 0.4, "{longer} times as long");

    let mut rig = plates(RATE);
    let open = rig.render(48_000, &[on(72, 0.6)]);
    rig.set_param("body", 0.0);
    let shut = rig.render(4_800, &[]);
    let level = |samples: &[f32]| f64::from(peak(samples));
    let step = db(level(&shut[..200]) / level(&open[47_800..]));
    assert!(step.abs() < 1.0, "{step} dB");
    let later = line_db(&rig.render(24_000, &[])[4_800..], RATE, hz(72));
    let was = line_db(&open[28_800..], RATE, hz(72));
    assert!(was - later > 10.0, "shut, the box still sounds: {later} dB");
}

#[test]
fn it_is_the_same_instrument_at_every_rate_and_quality() {
    for key in [48, 60, 72, 84, 96, 108] {
        for velocity in [0.3, 0.9] {
            let reference = Heard::note(key, velocity, RATE);
            for rate in [44_100.0, 88_200.0, 96_000.0, 192_000.0] {
                let other = Heard::note(key, velocity, rate);
                let apart = other.fundamental - reference.fundamental;
                assert!(apart.abs() < 0.3, "key {key} at {rate}: {apart:.2} dB");
                for (a, b) in reference.others.iter().zip(&other.others) {
                    // What is this far down is the window, and what is on the edge of the band
                    // is there at one rate and not at another.
                    if a.1 < -60.0 || a.0 * hz(key) > 18_000.0 {
                        continue;
                    }
                    let apart = b.1 - a.1;
                    assert!(
                        apart.abs() < 1.5,
                        "key {key} at {rate}, {:.2}: {apart:.2} dB",
                        a.0
                    );
                }
            }
        }
        let ring = held_t60(&mut plates(RATE), RATE, key);
        for rate in [44_100.0, 96_000.0, 192_000.0] {
            let other = held_t60(&mut plates(rate), rate, key);
            assert!(
                (other / ring - 1.0).abs() < 0.02,
                "{key}: {ring} s, {other}"
            );
        }
    }
}

#[test]
fn a_bend_folds_nothing_down() {
    let mut rig = plates(RATE);
    let bend = NoteEvent::PitchBend {
        frame: 0,
        semitones: 12.0,
    };
    rig.render(4_800, &[on(96, 0.9)]);
    // A second blow while the first plate is bent, so that the contact is too.
    rig.render(2_400, &[bend]);
    let samples = rig.render(24_000, &[on(96, 0.9)]);
    let top = line_db(&samples, RATE, hz(108));
    let mut worst = f64::NEG_INFINITY;
    let mut under = 200.0;
    while under < hz(108) - 100.0 {
        worst = worst.max(line_db(&samples, RATE, under) - top);
        under += 7.0;
    }
    assert!(worst < -60.0, "{worst:.0} dB under the note");
}

#[test]
fn a_draft_note_leaves_a_blow_already_under_way_alone() {
    let play = |other: Option<Quality>| {
        let mut steel = engine(48_000.0);
        steel.start(0, &note(48.0, 0.9), Quality::High, 0.0);
        let (mut mid, mut side) = ([0.0; 16], [0.0; 16]);
        steel.render(&mut mid, &mut side, true);
        if let Some(quality) = other {
            steel.start(1, &note(60.0, 0.5), quality, 0.0);
        }
        steel.render(&mut mid, &mut side, false);
        (0..MODES)
            .map(|i| steel.voices[0].rotors.at(i))
            .collect::<Vec<_>>()
    };
    assert_eq!(play(None), play(Some(Quality::Draft)));
}

/// Loudness of the case, 90 to 350 Hz, off the engine's own bank: its peak in dB.
fn knock_db(samples: &[f32]) -> f64 {
    db(f64::from(peak(samples)))
}

#[test]
fn the_action_is_heard_under_the_notes_and_its_control_silences_it() {
    // The knock by itself: the note with it less the note without, which is the same note.
    let knock = |events: &[NoteEvent]| {
        let with = celesta(RATE).render(24_000, events);
        let without = plates(RATE).render(24_000, events);
        with.iter()
            .zip(&without)
            .map(|(a, b)| a - b)
            .collect::<Vec<f32>>()
    };
    let mut against = [Vec::new(), Vec::new()];
    for key in 80..=108 {
        for (levels, velocity) in against.iter_mut().zip([0.9, 0.3]) {
            let events = [on(key, velocity)];
            let note = Heard::note(key, velocity, RATE).fundamental;
            levels.push(knock_db(&knock(&events)) - note);
        }
    }
    let [hard, soft] = against.map(median);
    println!("knock against the note: hard {hard:.1} dB, soft {soft:.1} dB");
    assert!((-24.0..-11.0).contains(&hard), "{hard}");
    assert!((-17.0..-1.0).contains(&soft), "{soft}");

    // Twelve keys struck on one sample, and let go on one, knock as the sum of the twelve.
    let play = |keys: std::ops::Range<usize>| {
        let mut steel = engine(RATE as f32);
        steel.settings.key_noise = 1.0;
        let mut case = [0.0; 6 * TICK];
        for index in keys.clone() {
            steel.start(
                index,
                &note(60.0 + index as f32, 0.6),
                Quality::Standard,
                0.0,
            );
        }
        let (struck, let_go) = case.split_at_mut(3 * TICK);
        for part in struck.chunks_mut(TICK) {
            steel.render_case(part);
        }
        for index in keys {
            steel.stop(index);
        }
        for part in let_go.chunks_mut(TICK) {
            steel.render_case(part);
        }
        case
    };
    let together = play(0..12);
    let mut sum = [0.0_f32; 6 * TICK];
    for index in 0..12 {
        for (sum, sample) in sum.iter_mut().zip(play(index..index + 1)) {
            *sum += sample;
        }
    }
    let apart = (together.iter().zip(&sum))
        .map(|(a, b)| (a - b).abs())
        .fold(0.0, f32::max);
    assert!(apart < 1.0e-5 * peak(&sum), "{apart} of {}", peak(&sum));
}

#[test]
fn a_chord_knocks_no_louder_against_its_notes_than_one_key() {
    let mut apart = Vec::new();
    for chord in 0..20_u32 {
        let mut keys: Vec<u8> = Vec::new();
        for j in 0..60 {
            let key = 60 + (seeded(chord, j) * 40.0) as u8;
            if !keys.contains(&key) && keys.len() < 10 {
                keys.push(key);
            }
        }
        let ratio = |keys: &[u8]| {
            let events: Vec<NoteEvent> = keys.iter().map(|key| on(*key, 0.6)).collect();
            let with = celesta(RATE).render(4_800, &events);
            let notes = plates(RATE).render(4_800, &events);
            let knock = energy(with.iter().zip(&notes).map(|(a, b)| a - b));
            10.0 * (knock / energy(notes.iter().copied())).log10()
        };
        let single = median(keys.iter().map(|key| ratio(&[*key])).collect());
        apart.push(ratio(&keys) - single);
    }
    let middle = median(apart);
    println!("ten keys against one: {middle:.1} dB");
    assert!(middle.abs() < 3.0, "{middle}");
}

#[test]
fn only_a_foot_makes_the_pedal_knock() {
    let mut rig = celesta(RATE);
    rig.set_param("key_noise", 0.0);
    assert!(peak(&rig.render(4_800, &[pedal(0, 1.0)])) > 1.0e-4);
    rig.render(48_000, &[]);
    let stopped = rig.render(4_800, &[NoteEvent::AllNotesOff { frame: 0 }]);
    assert!(peak(&stopped) < 1.0e-6, "{}", peak(&stopped));
    rig.render(48_000, &[pedal(0, 1.0)]);
    let cut = rig.render(4_800, &[NoteEvent::AllSoundOff { frame: 0 }]);
    assert!(peak(&cut) < 1.0e-6, "{}", peak(&cut));
    rig.render(48_000, &[pedal(0, 1.0)]);
    rig.instrument.reset();
    assert_eq!(peak(&rig.render(4_800, &[])), 0.0);
    assert!(peak(&rig.render(4_800, &[pedal(0, 1.0)])) > 1.0e-4);
    // It is the celesta's pedal, and no other bar's.
    let mut rig = celesta(RATE);
    rig.set_param("bar", 3.0);
    assert_eq!(peak(&rig.render(4_800, &[pedal(0, 1.0)])), 0.0);
}

#[test]
fn all_sound_off_takes_the_case_and_the_next_note_keeps_its_knock() {
    let mut rig = celesta(RATE);
    rig.render(480, &[on(60, 0.9)]);
    let cut = rig.render(2_400, &[NoteEvent::AllSoundOff { frame: 0 }]);
    assert!(peak(&cut[240..]) < 1.0e-6, "{}", peak(&cut[240..]));
    let events = [NoteEvent::AllSoundOff { frame: 0 }, on(96, 0.6)];
    let after = rig.render(4_800, &events);
    let low = line_db(&after[..2_400], RATE, 213.0);
    assert!(low > -70.0, "{low}");
}

/// Everything at once: noises, pedal, a repeat, a stolen voice, a bend and moving controls.
fn busy() -> Vec<NoteEvent> {
    let mut events = vec![pedal(100, 1.0)];
    for index in 0..60_u32 {
        let key = 40 + (index * 7 % 73) as u8;
        events.push(NoteEvent::note_on(
            200 + 91 * index,
            key,
            0.2 + 0.013 * index as f32,
        ));
        events.push(off(200 + 91 * index as usize + 700, key));
    }
    events.push(NoteEvent::PitchBend {
        frame: 3_003,
        semitones: 0.7,
    });
    events.push(pedal(4_100, 0.5));
    events.push(pedal(5_555, 0.0));
    events.push(NoteEvent::note_on(5_800, 47, 0.9));
    events.sort_by_key(NoteEvent::frame);
    events
}

#[test]
fn the_hosts_blocks_and_a_reset_change_nothing() {
    let play = |block: usize| celesta_in_blocks(RATE, block).render_stereo(9_600, &busy());
    let reference = play(256);
    assert!(peak(&reference.0) > 0.01);
    for block in [1, 64, 250, 1_024] {
        assert!(play(block) == reference, "blocks of {block}");
    }
    let mut rig = celesta(RATE);
    rig.render(7_000, &busy());
    rig.render(300, &[pedal(0, 1.0), on(50, 1.0)]);
    rig.instrument.reset();
    assert!(
        rig.render_stereo(9_600, &busy()) == reference,
        "after a reset"
    );
}

#[test]
fn it_stays_finite_with_every_control_at_both_ends() {
    const KEYS: [&str; 9] = [
        "hardness",
        "position",
        "decay",
        "damping",
        "body",
        "release",
        "key_noise",
        "pedal_noise",
        "quality",
    ];
    for rate in [44_100.0, 48_000.0, 88_200.0, 96_000.0, 192_000.0] {
        for ends in 0..2 * KEYS.len() {
            let mut rig = celesta(rate);
            for (index, key) in KEYS.iter().enumerate() {
                let top = (index == ends / 2) == (ends % 2 == 0);
                let descriptor = rig.instrument.parameters().iter().find(|p| p.key == *key);
                let (low, high) = descriptor.map(|p| (p.min, p.max)).unwrap();
                rig.set_param(key, if top { high } else { low });
            }
            let mut events = busy();
            events.push(NoteEvent::note_on(8_000, 0, 1.0));
            events.push(NoteEvent::note_on(8_001, 127, 1.0));
            let samples = rig.render(12_000, &events);
            assert!(samples.iter().all(|x| x.is_finite()));
            // A bound on the plates, whatever level the instrument is trimmed to.
            let peak = peak(&samples) / TRIM as f32;
            assert!(peak < 1.0, "{rate} {ends}: {peak}");
        }
    }
}

#[test]
fn nothing_allocates_with_every_voice_taken_and_every_control_moving() {
    let mut instrument = Physical::new(Model::Mallet);
    use auris_core::{AudioBuffer, Instrument, Parameterized, PrepareContext, ProcessContext};
    instrument.prepare(&PrepareContext::new(RATE, 512, 2));
    let mut out = AudioBuffer::stereo(512, RATE);
    let context = ProcessContext::realtime(RATE, 512, 0, 120.0, true);
    let ids: Vec<_> = instrument
        .parameters()
        .iter()
        .map(|p| (p.id, p.min, p.max))
        .collect();
    let bar = ids[P_BAR_INDEX];
    let blocks: Vec<Vec<NoteEvent>> = (0..24)
        .map(|block| {
            (0..8)
                .map(|i| NoteEvent::note_on(60 * i, (30 + (block * 8 + i) % 90) as u8, 0.7))
                .collect()
        })
        .collect();
    let allocations = count_allocations(|| {
        for (index, events) in blocks.iter().enumerate() {
            for (id, low, high) in &ids {
                instrument.set_param(*id, if index % 2 == 0 { *low } else { *high });
            }
            // Between the celesta and the other bars, so that each takes voices from the other.
            instrument.set_param(bar.0, if index % 5 == 4 { 1.0 } else { 6.0 });
            instrument.process(events, &mut out, &context);
        }
    });
    assert_eq!(allocations, 0);
}

/// Where the `bar` parameter is in the family's list.
const P_BAR_INDEX: usize = super::super::P_BAR as usize;

#[test]
fn a_voice_changes_hands_between_the_celesta_and_another_bar_without_a_click() {
    for (from, to) in [(6.0, 1.0), (1.0, 6.0)] {
        let mut rig = plates(RATE);
        rig.set_param("bar", from);
        let voices = Model::Mallet.voices() as u8;
        let all: Vec<NoteEvent> = (0..voices).map(|n| on(50 + n, 0.5)).collect();
        let before = rig.render(9_600, &all);
        rig.set_param("bar", to);
        let after = rig.render(480, &[on(49, 0.01)]);
        assert_eq!(rig.instrument.active_voices(), usize::from(voices));
        let step = |x: &[f32]| {
            x.windows(2)
                .map(|w| (w[1] - w[0]).abs())
                .fold(0.0, f32::max)
        };
        let joined = [before[9_599], after[0]];
        assert!(
            step(&joined) <= 1.2 * step(&before[4_800..]),
            "{from} to {to}"
        );
        assert!(
            step(&after) <= 1.3 * step(&before[4_800..]),
            "{from} to {to}"
        );
    }
}

#[test]
fn a_dead_plate_under_a_held_key_still_has_its_release_to_be_heard() {
    let mut rig = celesta(RATE);
    rig.set_param("decay", 0.1);
    rig.set_param("damping", 1.0);
    let end = &rig.render(192_000, &[on(100, 0.6)])[190_000..];
    assert_eq!(peak(end), 0.0);
    assert!(peak(&rig.render(4_800, &[off(0, 100)])) > 1.0e-4);
    rig.render(192_000, &[]);
    assert_eq!(rig.instrument.active_voices(), 0);
}

#[test]
fn it_stands_at_the_level_of_the_rest_of_the_pack() {
    use crate::level_reference::{REFERENCE_LUFS, phrase, phrase_loudness, render};
    let instrument = &mut *celesta(RATE).instrument;
    let phrase = phrase("auris.physical.mallet");
    let lufs = phrase_loudness(instrument, &phrase).unwrap();
    let out = render(instrument, &phrase);
    let peak = db(f64::from(peak(out.channel(0)).max(peak(out.channel(1)))));
    println!("{lufs:.2} LUFS, peak {peak:.1} dBFS");
    assert!((lufs - REFERENCE_LUFS).abs() < 1.0, "{lufs} LUFS");
    assert!(peak < -1.0, "{peak} dBFS");
}

#[test]
fn a_glissando_under_the_pedal_keeps_every_plate() {
    let mut rig = plates(RATE);
    let mut events = vec![pedal(0, 1.0)];
    for index in 0..28 {
        let (at, key) = (index * 1_714, 60 + index as u8);
        events.push(NoteEvent::note_on(at as u32, key, 0.6));
        events.push(off(at + 1_600, key));
    }
    rig.render(48_000, &events);
    assert_eq!(rig.instrument.active_voices(), 28);
    let after = rig.render(24_000, &[]);
    for key in 60..88 {
        let level = line_db(&after, RATE, hz(key));
        assert!(level > -50.0, "key {key}: {level:.0} dB");
    }
}

/// The loudest 50 ms of `samples` as the ear weighs it, in dB(A).
fn loudest_dba(samples: &[f32]) -> f64 {
    let weight = |hz: f64| {
        let (f, low, high) = (hz * hz, 20.6_f64.powi(2), 12_194.0_f64.powi(2));
        let bends = ((f + 107.7_f64.powi(2)) * (f + 737.9_f64.powi(2))).sqrt();
        1.259 * high * f * f / ((f + low) * bends * (f + high))
    };
    let power = |part: &[f32]| {
        (1..=250)
            .map(|bin| {
                let hz = 20.0 * f64::from(bin);
                let (re, im) = part.iter().enumerate().fold((0.0, 0.0), |sum, (n, x)| {
                    let (sine, cosine) = (TAU * hz * n as f64 / RATE).sin_cos();
                    (sum.0 + f64::from(*x) * cosine, sum.1 + f64::from(*x) * sine)
                });
                (weight(hz) * re.hypot(im) / part.len() as f64).powi(2)
            })
            .sum::<f64>()
    };
    let loudest = samples.windows(2_400).step_by(1_200).map(power);
    10.0 * loudest.fold(1.0e-24, f64::max).log10()
}

#[test]
fn a_key_coming_up_is_well_under_a_hard_note() {
    let mut under = Vec::new();
    for key in (60..=104).step_by(11) {
        let note = loudest_dba(&plates(RATE).render(9_600, &[on(key, 0.9)]));
        let up = |mut rig: Rig| {
            rig.render(4_800, &[on(key, 0.9)]);
            rig.render(9_600, &[off(0, key)])
        };
        let knock: Vec<f32> = (up(celesta(RATE)).iter().zip(&up(plates(RATE))))
            .map(|(with, without)| with - without)
            .collect();
        under.push(note - loudest_dba(&knock));
    }
    println!("release {under:.0?} dB(A) under");
    assert!((17.0..27.0).contains(&median(under.clone())), "{under:?}");
    assert!(under.iter().all(|x| (14.0..30.0).contains(x)), "{under:?}");
}

#[test]
fn a_spent_mode_stops_rather_than_turning_at_denormal_size() {
    let mut steel = engine(RATE as f32);
    for (index, key) in [48.0, 60.0, 72.0, 96.0].into_iter().enumerate() {
        steel.start(index, &note(key, 0.7), Quality::Standard, 0.0);
    }
    for _ in 0..200 {
        run(&mut steel, 480);
        for voice in &steel.voices {
            for i in 0..voice.modes {
                let (re, im) = voice.rotors.at(i);
                let small = |x: f32| x != 0.0 && x.abs() < f32::MIN_POSITIVE;
                assert!(!small(re) && !small(im), "mode {i} at {re:e}, {im:e}");
            }
        }
    }
    assert!(steel.voices[0].sounding);
}
