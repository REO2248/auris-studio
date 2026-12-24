//! The electric instruments, against the recorded upright bass they are fitted to.

use super::*;
use crate::ParamBank;
use crate::test_support::{count_allocations, peak};

/// Five keys over the range of each, from the violin down.
const KEYS: [[u8; 5]; 4] = [
    [57, 64, 69, 76, 81],
    [50, 57, 62, 69, 74],
    [38, 43, 50, 57, 62],
    [28, 34, 39, 45, 52],
];
const LOWEST: [u8; 4] = [55, 48, 36, 28];

/// Electric instrument number `body` on its own, with `params` over that.
fn electric(body: usize, params: &[(&str, f32)], rate: f64) -> Rig {
    let mut all = vec![
        ("instrument", 5.0 + body as f32),
        ("players", 1.0),
        ("vibrato", 0.0),
    ];
    all.extend_from_slice(params);
    strings(&all, rate)
}

/// The engine alone, with `params` over the defaults.
pub(super) fn engine(params: &[(u32, f32)], voices: usize) -> Bowed {
    let mut bank = ParamBank::new(descriptors());
    for (id, value) in params {
        assert!(bank.set((*id).into(), *value));
    }
    let mut bowed = Bowed::new();
    bowed.prepare(RATE as f32, voices);
    bowed.configure(&bank);
    bowed.reset();
    bowed
}

pub(super) fn note(key: u8, velocity: f32, seed: u32) -> Note {
    Note {
        key,
        pitch: f32::from(key),
        velocity,
        pan: 0.0,
        touch: None,
        stolen: false,
        seed,
    }
}

#[test]
fn every_electric_instrument_is_in_tune_at_every_rate_bowed_and_plucked() {
    let mut takes = Vec::new();
    for (body, keys) in KEYS.iter().enumerate() {
        for key in keys {
            for technique in [0.0, 1.0] {
                for velocity in [0.2, 0.5, 0.9] {
                    takes.push((body, *key, technique, velocity));
                }
            }
        }
    }
    let worst = each(&takes, |&(body, key, technique, velocity)| {
        let play = |rate: f64| {
            let params = [("technique", technique), ("bow_changes", 0.0)];
            let mut rig = electric(body, &params, rate);
            // No two strokes of an arm that wavers are alike: these are the means of four.
            let (mut cents, mut power) = (0.0, 0.0);
            // A low string takes a player most of a second to bring into tune.
            let settled = if technique == 0.0 { 1.2 } else { 0.3 };
            for _ in 0..4 {
                let heard = rig.render(((settled + 0.8) * rate) as usize, &[on(key, velocity)]);
                let steady = &heard[(settled * rate) as usize..];
                cents += cents_from(steady, rate, hz(key)) / 4.0;
                power += energy(steady) / steady.len() as f64;
                rig.render((0.5 * rate) as usize, &[off(key)]);
            }
            (f64::abs(cents), db(power))
        };
        let (cents, level) = play(48_000.0);
        let (mut worst, mut levels) = (cents, [0.0; 3]);
        if velocity == 0.5 {
            for (rate, off) in [44_100.0, 96_000.0, 192_000.0].into_iter().zip(&mut levels) {
                let (other, at) = play(rate);
                worst = worst.max(other);
                *off = at - level;
            }
        }
        (worst, levels)
    });
    for ((cents, _), take) in worst.iter().zip(&takes) {
        assert!(*cents < 3.0, "{take:?}: {cents} cents");
    }
    println!(
        "worst {:.2} cents",
        worst.iter().map(|w| w.0).fold(0.0, f64::max)
    );
    // Ten notes of each instrument at each rate, less the same at 48 kHz.
    for (body, takes) in worst.chunks(30).enumerate() {
        let off = [0, 1, 2].map(|rate| takes.iter().map(|w| w.1[rate]).sum::<f64>() / 10.0);
        println!("body {body}: {off:.2?} dB between rates");
        assert!(
            off.iter().all(|off| off.abs() < 1.0),
            "body {body}: {off:?}"
        );
    }
}

/// Of the notes on every `apart`th semitone at each of `velocities`, `seeds` of each: how many
/// have half a second in which the octave is louder than the note; and in how many the string
/// lets go other than once a period.
fn broken(body: usize, apart: usize, velocities: &[f32], seeds: u32) -> (f64, f64) {
    let mut takes = Vec::new();
    for key in (LOWEST[body]..LOWEST[body] + 34).step_by(apart) {
        for velocity in velocities {
            takes.extend((0..seeds).map(|seed| (key, *velocity, 7 + 131 * seed)));
        }
    }
    let found = each(&takes, |&(key, velocity, seed)| {
        let mut bowed = engine(
            &[
                (P_INSTRUMENT, 5.0 + body as f32),
                (P_PLAYERS, 1.0),
                (P_VIBRATO, 0.0),
                (P_BODY_BLEND, 0.0),
                (P_PICKUP_LOW_CUT, 10.0),
                // A bow turning round does not let go once a period.
                (P_CHANGES, 0.0),
            ],
            1,
        );
        bowed.start(0, &note(key, velocity, seed), Quality::Standard);
        // An eighth of a tick at a time, so that no two slips fall in one look at the string.
        let part = TICK / 8;
        let mut heard = Vec::new();
        let mut slips = Vec::new();
        let mut since = 0;
        for step in 0..31 * RATE / 10 / part {
            let (mut mid, mut side) = ([0.0; TICK], [0.0; TICK]);
            bowed.render(&mut mid[..part], &mut side[..part], step % 8 == 0);
            heard.extend_from_slice(&mid[..part]);
            let now = bowed.voices[0].players[0].since;
            if now < since {
                slips.push(heard.len());
            }
            since = now;
        }
        let half = RATE / 2;
        let (mut octave, mut uneven) = (false, false);
        for start in (0..5).map(|n| RATE * 3 / 5 + n * half) {
            let part = &heard[start..start + half];
            octave |= goertzel(part, 48_000.0, 2.0 * hz(key)) > goertzel(part, 48_000.0, hz(key));
            let count = slips
                .iter()
                .filter(|at| (start..start + half).contains(at))
                .count() as f64;
            uneven |= !(0.45 * hz(key) - 1.0..=0.55 * hz(key) + 1.0).contains(&count);
        }
        (octave, uneven)
    });
    let share = |bad: usize| bad as f64 / found.len() as f64;
    (
        share(found.iter().filter(|note| note.0).count()),
        share(found.iter().filter(|note| note.1).count()),
    )
}

#[test]
fn a_whispered_electric_string_still_sounds_its_note() {
    for body in 0..4 {
        let (octave, uneven) = broken(body, 4, &[0.05, 0.1, 0.2], 3);
        println!("body {body}: octave {octave:.3}, uneven {uneven:.3}");
        assert!(
            octave <= 0.02 && uneven <= 0.04,
            "{body}: {octave} {uneven}"
        );
    }
}

#[test]
#[ignore = "every semitone at every velocity: a minute or more"]
fn every_electric_note_at_every_velocity_sounds_its_note() {
    let mut worst = (0.0_f64, 0.0_f64);
    for body in 0..4 {
        for velocity in [0.05, 0.1, 0.2, 0.35, 0.5, 0.8, 1.0] {
            let (octave, uneven) = broken(body, 1, &[velocity], 5);
            println!("body {body} at {velocity}: octave {octave:.3}, uneven {uneven:.3}");
            worst = (worst.0.max(octave), worst.1.max(uneven));
        }
    }
    assert!(worst.0 <= 0.02 && worst.1 <= 0.04, "{worst:?}");
}

#[test]
fn an_electric_string_played_harder_is_louder_and_brighter() {
    for (body, keys) in KEYS.iter().enumerate() {
        let changes = each(keys, |key| {
            let take = |velocity: f32| {
                let mut rig = electric(body, &[("body_blend", 0.0)], 48_000.0);
                let mut level = 0.0;
                let mut centroid = 0.0;
                for _ in 0..2 {
                    let heard = rig.render(RATE * 3 / 2, &[on(*key, velocity)]);
                    level += energy(&heard[RATE / 2..]);
                    centroid += Spectrum::of(&heard[RATE / 2..]).centroid(hz(*key)) / 2.0;
                    rig.render(RATE, &[off(*key)]);
                }
                (db(level), centroid)
            };
            let (soft, hard) = (take(0.35), take(0.95));
            (hard.0 - soft.0, hard.1 / soft.1)
        });
        let louder = median(changes.iter().map(|change| change.0).collect());
        let brighter = median(changes.iter().map(|change| change.1).collect());
        println!("body {body}: {louder:+.1} dB, centroid x{brighter:.2}");
        assert!((9.0..16.0).contains(&louder), "body {body}: {louder} dB");
        assert!((1.08..1.4).contains(&brighter), "body {body}: x{brighter}");
    }
}

#[test]
fn the_electric_bass_has_the_recorded_basss_partials_and_noise() {
    // Partials 1 to 16 of the recorded bass, forte, from E1 to D#2 and from E2 up.
    let rows: [([u8; 5], [f64; 16]); 2] = [
        (
            [28, 31, 34, 37, 39],
            [
                0.0, -1.0, -1.0, -1.0, -2.0, -3.0, -5.0, -6.0, -7.0, -7.0, -8.0, -10.0, -11.0,
                -11.0, -12.0, -14.0,
            ],
        ),
        (
            [40, 43, 47, 50, 54],
            [
                0.0, -2.0, -4.0, -5.0, -6.0, -7.0, -8.0, -10.0, -11.0, -12.0, -13.0, -13.0, -16.0,
                -16.0, -15.0, -18.0,
            ],
        ),
    ];
    let mut all: [Vec<f64>; 4] = Default::default();
    for (keys, recorded) in rows {
        let notes = each(&keys, |key| {
            let mut bass = electric(3, &[("body_blend", 0.0)], 48_000.0);
            let heard = bass.render(RATE * 4, &[on(*key, 0.8)]);
            Spectrum::of(&heard[RATE / 2..])
        });
        let mut off = Vec::new();
        for (n, recorded) in recorded.iter().enumerate() {
            let level = median(
                notes
                    .iter()
                    .zip(keys)
                    .map(|(note, key)| {
                        let partial = |n: usize| note.harmonic(hz(key), n);
                        db(partial(n + 1) / (1..=16).map(partial).fold(0.0, f64::max))
                    })
                    .collect(),
            );
            off.push(level - recorded);
        }
        let rms = (off.iter().map(|off| off * off).sum::<f64>() / 16.0).sqrt();
        println!("keys {keys:?}: off by {off:.1?}, rms {rms:.1}");
        assert!(
            rms < 3.0 && off.iter().all(|off| off.abs() < 8.0),
            "{off:.1?}"
        );
        for (note, key) in notes.iter().zip(keys) {
            let whole = note.band(0.7 * hz(key), 16_000.0);
            all[0].push(db(note.band(4_000.0, 8_000.0) / whole));
            all[1].push(db(note.band(8_000.0, 16_000.0) / whole));
            all[2].push(note.noise(hz(key), 4_000.0, 10_000.0));
            all[3].push(note.noise(hz(key), 1_000.0, 4_000.0));
        }
    }
    let got = all.map(median);
    println!("octaves at 4 and 8 kHz, noise from 4 and from 1 kHz: {got:.1?}");
    for (got, (recorded, near)) in
        got.iter()
            .zip([(-26.0, 5.0), (-41.0, 5.0), (-35.0, 5.0), (-28.0, 4.0)])
    {
        assert!((got - recorded).abs() < near, "{got} against {recorded}");
    }
}

#[test]
fn every_electric_bow_is_heard_between_the_partials() {
    // Recorded, the noise from 1 to 4 kHz under the note: the electric bass's median -28, and
    // two acoustic solo violins' -33 and -39.
    for (body, keys) in KEYS.iter().enumerate() {
        let noise = median(each(keys, |key| {
            let mut rig = electric(body, &[("body_blend", 0.0)], 48_000.0);
            let heard = rig.render(RATE * 4, &[on(*key, 0.8)]);
            Spectrum::of(&heard[RATE / 2..]).noise(hz(*key), 1_000.0, 4_000.0)
        }));
        println!("body {body}: {noise:.1} dB");
        assert!((-36.0..-24.0).contains(&noise), "body {body}: {noise} dB");
    }
}

/// Seconds a note takes to fall sixty decibels at the pace of its first fifteen.
fn early_decay(heard: &[f32]) -> f64 {
    let window = RATE / 25;
    let step = RATE / 100;
    let levels: Vec<f64> = (RATE / 20..heard.len() - window)
        .step_by(step)
        .map(|at| db(energy(&heard[at..at + window])))
        .collect();
    let fallen = levels
        .iter()
        .position(|level| *level < levels[0] - 15.0)
        .unwrap_or(levels.len());
    let (n, mean_at) = (fallen as f64, (fallen as f64 - 1.0) / 2.0);
    let mean = levels[..fallen].iter().sum::<f64>() / n;
    let (mut over, mut under) = (0.0, 0.0);
    for (at, level) in levels[..fallen].iter().enumerate() {
        over += (at as f64 - mean_at) * (level - mean);
        under += (at as f64 - mean_at).powi(2);
    }
    -60.0 / (over / under * 100.0)
}

fn plucked(body: usize, key: u8, seconds: usize) -> Vec<f32> {
    let mut rig = electric(body, &[("body_blend", 0.0), ("technique", 1.0)], 48_000.0);
    rig.render(RATE * seconds, &[on(key, 0.8)])
}

#[test]
fn a_plucked_electric_bass_rings_as_long_as_the_recorded_one() {
    for (keys, recorded) in [
        ([28, 30, 33], 8.9),
        ([34, 37, 39], 7.1),
        ([40, 43, 45], 4.8),
        ([46, 50, 55], 1.8),
    ] {
        let got = median(each(&keys, |key| early_decay(&plucked(3, *key, 5))));
        println!("keys {keys:?}: {got:.1} s, recorded {recorded}");
        assert!((got / recorded - 1.0).abs() < 0.35, "{keys:?}: {got} s");
    }
}

#[test]
fn no_plucked_electric_note_dies_sooner_than_the_ones_beside_it() {
    for (body, open) in OPEN_STRINGS.iter().enumerate() {
        let keys: Vec<u8> = (LOWEST[body]..LOWEST[body] + 32).collect();
        let decays = each(&keys, |key| {
            early_decay(&plucked(body, *key, if body < 2 { 2 } else { 4 }))
        });
        let is_open = |key: u8| {
            open.iter()
                .any(|open| (f64::from(*open) / hz(key) - 1.0).abs() < 0.01)
        };
        let mut worst = (1.0, 0);
        for (pair, keys) in decays.windows(2).zip(keys.windows(2)) {
            let ratio = (pair[0] / pair[1]).max(pair[1] / pair[0]);
            if !is_open(keys[0]) && !is_open(keys[1]) && ratio > worst.0 {
                worst = (ratio, keys[0]);
            }
        }
        println!(
            "body {body}: neighbours differ by x{:.2} at {}",
            worst.0, worst.1
        );
        assert!(worst.0 < 1.35, "body {body}: {worst:?}");
    }
}

#[test]
fn an_electric_string_starts_when_the_finger_lets_it_go() {
    for (body, keys) in KEYS.iter().enumerate() {
        let rises = each(keys, |key| {
            // A window of two milliseconds, and silence before the note.
            let mut heard = vec![0.0; 4_800];
            heard.extend(plucked(body, *key, 1));
            let window = 96;
            let levels: Vec<f64> = (0..heard.len() - window)
                .step_by(4)
                .map(|at| energy(&heard[at..at + window]).sqrt())
                .collect();
            let top = levels.iter().copied().fold(0.0, f64::max);
            let reaches = |share: f64| levels.iter().position(|l| *l > share * top).unwrap();
            (reaches(0.9) - reaches(0.1)) as f64 * 4.0 / 48.0
        });
        println!("body {body}: rises in {rises:.1?} ms");
        for (rise, key) in rises.iter().zip(keys) {
            // The second turn of the string may be the louder one, and is no second attack.
            let turn = if body == 3 { 0.0 } else { 1_200.0 / hz(*key) };
            assert!(
                *rise < 2.0_f64.max(turn),
                "body {body}, key {key}: {rise} ms"
            );
        }
    }
}

#[test]
fn a_plucked_electric_bass_has_the_recorded_ones_octaves() {
    let keys = [30, 33, 36, 39, 42, 45, 48, 51, 54];
    let notes = each(&keys, |key| {
        let spectrum = Spectrum::of(&plucked(3, *key, 1)[RATE / 20..RATE * 9 / 20]);
        let whole = spectrum.band(40.0, 16_000.0);
        [62.0, 125.0, 250.0, 500.0, 1_000.0, 2_000.0]
            .map(|low| db(spectrum.band(low, low * 2.0) / whole))
    });
    for (n, recorded) in [-10.1, -4.8, -4.8, -11.2, -20.1, -31.9].iter().enumerate() {
        let got = median(notes.iter().map(|note| note[n]).collect());
        println!("octave {n}: {got:.1}, recorded {recorded}");
        assert!((got - recorded).abs() < 5.0, "octave {n}: {got}");
    }
}

#[test]
fn an_electric_pizzicato_starts_about_as_loud_as_the_bow() {
    let loudest = |heard: &[f32]| {
        (0..heard.len() - RATE / 10)
            .step_by(RATE / 100)
            .map(|at| energy(&heard[at..at + RATE / 10]))
            .fold(0.0, f64::max)
    };
    for (body, keys) in KEYS.iter().enumerate() {
        let over = each(keys, |key| {
            let mut rig = electric(body, &[], 48_000.0);
            let bowed = rig.render(RATE * 3 / 2, &[on(*key, 0.8)]);
            let mut rig = electric(body, &[("technique", 1.0)], 48_000.0);
            let plucked = rig.render(RATE / 2, &[on(*key, 0.8)]);
            db(loudest(&plucked) / loudest(&bowed))
        });
        let mean = over.iter().sum::<f64>() / over.len() as f64;
        println!("body {body}: {mean:+.1} dB, by key {over:.1?}");
        assert!(mean.abs() < 4.0, "body {body}: {mean} dB");
    }
}

#[test]
fn a_slurred_electric_scale_is_as_even_as_a_detached_one() {
    for (body, lowest) in LOWEST.iter().enumerate() {
        let scale = |slurred: bool| {
            let mut rig = electric(
                body,
                &[
                    ("body_blend", 0.0),
                    ("legato", f32::from(u8::from(slurred))),
                    ("release", 0.05),
                    ("bow_changes", 0.0),
                ],
                48_000.0,
            );
            let first = lowest + 2;
            let mut powers = vec![Vec::new(); 24];
            for _ in 0..4 {
                for (key, powers) in (first..).zip(&mut powers) {
                    let events = if slurred && key > first {
                        vec![on(key, 0.7), off(key - 1)]
                    } else {
                        vec![on(key, 0.7)]
                    };
                    let heard = rig.render(RATE, &events);
                    powers.push(energy(&heard[RATE * 2 / 5..]));
                    if !slurred || key == first + 23 {
                        rig.render(RATE / 4, &[off(key)]);
                    }
                }
            }
            let spread = median(
                powers
                    .iter()
                    .map(|note| {
                        db(note.iter().copied().fold(0.0, f64::max))
                            - db(note.iter().copied().fold(f64::MAX, f64::min))
                    })
                    .collect(),
            );
            println!(
                "body {body}, slurred {slurred}: strokes on one note differ by {spread:.1} dB"
            );
            powers
                .iter()
                .map(|note| db(note.iter().sum()))
                .collect::<Vec<_>>()
        };
        // Each note four times over in each way of playing.
        let takes = each(&[false, true], |slurred| scale(*slurred));
        let off: Vec<f64> = takes[1].iter().zip(&takes[0]).map(|(a, b)| a - b).collect();
        println!("body {body}: slurred less detached {off:.1?}");
        let mean = off.iter().sum::<f64>() / off.len() as f64;
        let rms = (off.iter().map(|off| off * off).sum::<f64>() / off.len() as f64).sqrt();
        println!("body {body}: {mean:+.2} dB on the whole, rms {rms:.2}");
        assert!(mean.abs() < 0.7 && rms < 1.0, "body {body}: {mean} {rms}");
        // Four strokes on one note differ by a decibel and a half among themselves.
        assert!(
            off.iter().all(|off| off.abs() < 2.5),
            "body {body}: {off:.1?}"
        );
    }
}

#[test]
fn an_electric_instrument_takes_no_mute_and_a_whole_body_hears_no_pickup() {
    let take = |params: &[(&str, f32)]| {
        let mut rig = electric(0, params, 48_000.0);
        let mut heard = rig.render(9_600, &[on(69, 0.8)]);
        heard.extend(rig.render(4_800, &[off(69), on(74, 0.6)]));
        heard
    };
    let plain = take(&[]);
    assert!(peak(&plain) > 0.01);
    for mute in [1.0, 2.0, 3.0] {
        assert!(take(&[("mute", mute)]) == plain, "mute {mute}");
    }
    let body = take(&[("body_blend", 1.0)]);
    for control in [
        ("pickup_low_cut", 40.0),
        ("pickup_bass", 9.0),
        ("pickup_treble", -9.0),
    ] {
        assert!(take(&[("body_blend", 1.0), control]) == body, "{control:?}");
        assert!(take(&[control]) != plain, "{control:?} does nothing");
    }
}

#[test]
fn an_electric_instrument_survives_every_control_at_its_ends() {
    let mut takes = Vec::new();
    for body in 0..4 {
        for rate in [44_100.0, 192_000.0] {
            takes.extend([(body, rate, false), (body, rate, true)]);
        }
    }
    let peaks = each(&takes, |&(body, rate, top)| {
        let mut rig = electric(body, &[], rate);
        let ends: Vec<_> = rig
            .instrument
            .parameters()
            .iter()
            .filter(|p| p.key != "level" && p.key != "instrument")
            .map(|p| (p.id, if top { p.max } else { p.min }))
            .collect();
        for (id, value) in ends {
            rig.instrument.set_param(id, value);
        }
        // More notes than there are voices, one every fiftieth of a second.
        let mut most = 0.0_f32;
        for n in 0..32_u8 {
            let key = LOWEST[body] + (n * 7) % 36;
            let heard = rig.render((rate / 20.0) as usize, &[on(key, 1.0)]);
            assert!(heard.iter().all(|s| s.is_finite()));
            most = most.max(peak(&heard));
        }
        most
    });
    println!("peaks {peaks:.2?}");
    assert!(peaks.iter().all(|peak| *peak < 4.0), "{peaks:?}");
}

#[test]
fn the_pickups_controls_move_without_a_click_and_without_allocating() {
    let take = |moved: bool| {
        let mut cello = electric(2, &[], 48_000.0);
        cello.render(RATE, &[on(43, 0.8)]);
        let mut heard = Vec::new();
        for controls in [
            [
                ("body_blend", 1.0),
                ("pickup_low_cut", 20.0),
                ("pickup_bass", 6.0),
                ("pickup_treble", 6.0),
            ],
            [
                ("body_blend", 0.0),
                ("pickup_low_cut", 400.0),
                ("pickup_bass", -6.0),
                ("pickup_treble", -6.0),
            ],
        ] {
            if moved {
                for (key, value) in controls {
                    cello.set_param(key, value);
                }
            }
            heard.extend(cello.render(4_800, &[]));
        }
        largest_step(&heard, 43)
    };
    let (moved, still) = (take(true), take(false));
    println!("steps {moved:.2} dB, {still:.2} left alone");
    assert!(moved - still < 1.5, "{moved} against {still}");

    let mut bowed = engine(&[(P_INSTRUMENT, 5.0), (P_PLAYERS, 1.0)], 4);
    let allocations = count_allocations(|| {
        for n in 0..40_u32 {
            bowed.settings.preamp.blend = (n % 5) as f32 / 4.0;
            bowed.settings.preamp.low_cut = 20.0 + n as f32;
            bowed.start((n % 4) as usize, &note(60, 0.8, n), Quality::Standard);
            let (mut mid, mut side) = ([0.0; TICK], [0.0; TICK]);
            bowed.render(&mut mid, &mut side, true);
        }
    });
    assert_eq!(allocations, 0);
}

#[test]
fn picking_up_the_electric_instrument_takes_the_mute_off_without_a_click() {
    let take = |changed: bool| {
        let mut violin = strings(
            &[
                ("instrument", 1.0),
                ("players", 1.0),
                ("vibrato", 0.0),
                ("mute", 1.0),
            ],
            48_000.0,
        );
        violin.render(RATE, &[on(57, 0.8)]);
        if changed {
            violin.set_param("instrument", 5.0);
        }
        largest_step(&violin.render(9_600, &[]), 57)
    };
    let (changed, left) = (take(true), take(false));
    println!("steps {changed:.2} dB, {left:.2} left alone");
    assert!(changed - left < 1.0, "{changed} against {left}");
}

#[test]
fn a_fifth_through_an_amplifier_holds_its_level() {
    use auris_core::{AudioBuffer, Effect, ProcessContext};
    let mut violin = electric(0, &[], 48_000.0);
    let bowed = violin.render(RATE * 4, &[on(55, 0.8), on(62, 0.8)]);
    let mut amp = auris_dsp::GuitarAmp::new();
    assert!(amp.set_param_by_key("drive_db", 36.0));
    amp.prepare(&PrepareContext::new(48_000.0, 256, 1));
    let mut heard = Vec::new();
    for block in bowed.as_chunks::<256>().0 {
        let mut buffer = AudioBuffer::new(1, 256, 48_000.0);
        buffer.channel_mut(0).copy_from_slice(block);
        let at = heard.len() as u64;
        amp.process(
            &mut buffer,
            &ProcessContext::realtime(48_000.0, 256, at, 120.0, true),
        );
        heard.extend_from_slice(buffer.channel(0));
    }
    let levels: Vec<f64> = heard[RATE / 2..]
        .as_chunks::<4_320>()
        .0
        .iter()
        .map(|frame| db(energy(frame)))
        .collect();
    let jump = levels
        .windows(2)
        .map(|pair| (pair[1] - pair[0]).abs())
        .fold(0.0, f64::max);
    println!("largest jump {jump:.2} dB");
    assert!(jump < 3.0, "{jump} dB");
}
