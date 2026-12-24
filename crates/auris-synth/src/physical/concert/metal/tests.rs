//! What a tam-tam is recognised by, measured on what comes out of the kit. The targets are of
//! recordings of a medium and a large one.

use auris_core::NoteEvent;

use super::measure::*;
use super::*;
use crate::test_support::{Rig, count_allocations, max_step, peak};

fn rig(rate: f64, block: usize) -> Rig {
    Rig::new(
        Box::new(super::super::instrument(&[super::super::METAL])),
        rate,
        block,
        2,
    )
}

/// The kit with a tam-tam of `size` in it.
fn tam_tam(size: usize) -> Rig {
    let mut rig = rig(RATE, 256);
    rig.set_param("tam_tam", size as f32);
    rig
}

fn on(frame: u32, key: u8, velocity: f32) -> NoteEvent {
    NoteEvent::note_on(frame, key, velocity)
}

fn off(frame: u32, key: u8) -> NoteEvent {
    NoteEvent::NoteOff { frame, key }
}

fn expression(frame: u32, value: f32) -> NoteEvent {
    NoteEvent::Controller {
        frame,
        number: 11,
        value,
    }
}

fn at(seconds: f64) -> u32 {
    samples(seconds) as u32
}

/// The middle one of what five strokes at `velocity` on the pad `key` measure. No two are
/// alike, and a tenth of a decibel is enough to move the highest point of a band that stays
/// near it for a quarter of a second.
fn typical<const N: usize>(
    size: usize,
    key: u8,
    velocity: f32,
    seconds: f64,
    measure: impl Fn(&[f32]) -> [f64; N] + Sync,
) -> [f64; N] {
    let mut all = [[0.0; N]; 5];
    std::thread::scope(|scope| {
        for (take, values) in all.iter_mut().enumerate() {
            let measure = &measure;
            scope.spawn(move || {
                let mut rig = tam_tam(size);
                skip(&mut rig, take);
                *values = measure(&rig.render(samples(seconds), &[on(0, key, velocity)]));
            });
        }
    });
    std::array::from_fn(|n| {
        let mut values = all.map(|take| take[n]);
        values.sort_by(f64::total_cmp);
        values[2]
    })
}

/// Plays `notes` nobody hears: every note is uneven in its own way.
fn skip(rig: &mut Rig, notes: usize) {
    for _ in 0..notes {
        rig.render(256, &[on(0, 101, 0.5)]);
    }
}

/// What the octaves of a stroke do: how loud each gets, when, and how long it rings.
struct Octaves {
    levels: [f64; 9],
    blooms: [f64; 9],
    rings: [f64; 9],
}

fn octaves(size: usize, key: u8, velocity: f32, seconds: f64) -> Octaves {
    let all: [f64; 27] = typical(size, key, velocity, seconds, |sound| {
        let spectrum = Spectrum::new(sound, RATE);
        let bands = OCTAVES.map(|hz| spectrum.octave(hz));
        std::array::from_fn(|n| match n / 9 {
            // Against 250 Hz, the loudest, but for that one itself.
            0 if n == 2 => bands[2].level(),
            0 => bands[n].level() - bands[2].level(),
            1 => bands[n - 9].blooms(),
            _ => bands[n - 18].rings(),
        })
    });
    let part = |from: usize| std::array::from_fn(|n| all[from + n]);
    Octaves {
        levels: part(0),
        blooms: part(9),
        rings: part(18),
    }
}

/// It opens late, the later the higher; struck half as hard it opens later still and much
/// less; and the high part is gone first.
fn opens_like_a_tam_tam(size: usize, latest_low: f64, earliest_2k: f64, longest_8k: f64) {
    let hard = octaves(size, 97, 1.0, 7.0);
    let soft = octaves(size, 97, 0.55, 5.0);
    let (k1, k2, k4) = (hard.blooms[4], hard.blooms[5], hard.blooms[6]);
    check("250 Hz opens, ms", hard.blooms[2], 0.0, latest_low);
    check("1 kHz opens, ms", k1, 75.0, 250.0);
    check("2 kHz opens, ms", k2, earliest_2k, 760.0);
    check("4 kHz opens, ms", k4, 250.0, 850.0);
    assert!(k1 < k2 && k2 < k4);
    check("1 kHz softer, times later", soft.blooms[4] / k1, 4.0, 10.0);
    check("2 kHz softer, times later", soft.blooms[5] / k2, 1.4, 8.0);
    check(
        "4 kHz grows more, dB",
        hard.levels[6] - soft.levels[6],
        23.0,
        39.0,
    );
    let recorded = [
        [-9.5, -5.7, 0.0, -9.7, -5.6, -10.5, -22.5, -46.4],
        [-3.6, -3.9, 0.0, -5.4, -6.1, -12.7, -26.1, -51.0],
    ][size];
    for (n, level) in recorded.iter().enumerate() {
        if n == 2 {
            continue;
        }
        let off = hard.levels[n] - level;
        check(&format!("{} Hz, dB off", OCTAVES[n]), off, -5.0, 5.0);
    }
    let rings = [
        (16.1, 36.8),
        (10.4, 25.2),
        (6.6, 15.8),
        (4.2, 10.5),
        (2.75, 6.5),
        (1.9, longest_8k),
    ];
    for (n, (low, high)) in rings.into_iter().enumerate() {
        let what = format!("{} Hz rings, s", OCTAVES[n + 2]);
        check(&what, hard.rings[n + 2], low, high);
    }
}

#[test]
fn the_medium_tam_tam_blossoms() {
    opens_like_a_tam_tam(0, 30.0, 235.0, 4.5);
}

/// Its 250 Hz is highest a little later than recorded and its 8 kHz rings a little longer.
#[test]
fn the_large_tam_tam_blossoms() {
    opens_like_a_tam_tam(1, 80.0, 260.0, 4.7);
}

fn hung(size: usize, rate: f64) -> Plate {
    let mut plate = Plate::new();
    plate.prepare(rate as f32);
    plate.wake(size, false);
    plate
}

/// `share` of the energy of a stroke at `velocity`.
fn hit(plate: &mut Plate, share: f64, velocity: f64) {
    let size = plate.size();
    plate.strike(Stroke {
        joules: share * size.energy.0 * velocity.powf(size.energy.1),
        cutoff: size.cutoff.0 * velocity.powf(size.cutoff.1),
        seed: 5,
    });
}

/// Rings for `frames` samples, calling `look` after every step of the transport.
fn ring(plate: &mut Plate, mut frames: usize, mut look: impl FnMut(&Plate)) {
    while frames > 0 {
        let count = plate.until().min(TICK).min(frames);
        let (mut mid, mut lean) = ([0.0; TICK], [0.0; TICK]);
        if plate.ring(&mut mid[..count], &mut lean[..count]) {
            look(plate);
        }
        frames -= count;
    }
}

#[test]
fn a_hard_stroke_bends_the_low_modes_and_they_come_back() {
    for size in 0..2 {
        for (velocity, low, high) in [(1.0, 2.5, 5.3), (0.55, 0.0, 1.0)] {
            let mut plate = hung(size, RATE);
            hit(&mut plate, 1.0, velocity);
            ring(&mut plate, samples(0.06), |_| {});
            let early = plate.pitch(0);
            ring(&mut plate, samples(1.44), |_| {});
            let bent = 100.0 * (early / plate.pitch(0) - 1.0);
            check(&format!("size {size} at {velocity}, %"), bent, low, high);
        }
    }
}

#[test]
fn a_roar_resolves_into_lines() {
    for size in 0..2 {
        let [early, late] = typical(size, 97, 1.0, 3.1, |sound| {
            [lines(sound, 0.3), lines(sound, 2.0)]
        });
        check("lines at .3 s", early, 2.0, 4.5);
        check("lines at 2 s", late, 4.0, 7.0);
    }
}

const HIGH: [f64; 4] = [1_000.0, 2_000.0, 4_000.0, 8_000.0];

/// Half of the most the plate holds at each of [`HIGH`] in the next second and a half.
fn halves(mut plate: Plate, rate: f64) -> [f64; 4] {
    let mut most = [0.0_f64; 4];
    ring(&mut plate, (1.5 * rate) as usize, |plate| {
        for (most, hz) in most.iter_mut().zip(HIGH) {
            *most = most.max(plate.heard_at(hz));
        }
    });
    most.map(|most| 0.5 * most)
}

/// Milliseconds after which the plate first holds as much as `half` at each of [`HIGH`]. Read
/// from its state: on a broad top the time of the peak in the sound itself wanders.
fn reaches(plate: &mut Plate, half: [f64; 4], rate: f64) -> [f64; 4] {
    let step = 1_000.0 * plate.until() as f64 / rate;
    let (mut times, mut before) = ([f64::NAN; 4], [0.0; 4]);
    let mut steps = 0.0;
    ring(plate, (1.5 * rate) as usize, |plate| {
        for n in 0..4 {
            let now = plate.heard_at(HIGH[n]);
            if times[n].is_nan() && now >= half[n] {
                times[n] = step * (steps + (half[n] - before[n]).max(0.0) / (now - before[n]));
            }
            before[n] = now;
        }
        steps += 1.0;
    });
    times
}

#[test]
fn a_warm_tam_tam_opens_sooner() {
    for size in 0..2 {
        let cold = || {
            let mut plate = hung(size, RATE);
            hit(&mut plate, 1.0, 1.0);
            plate
        };
        let half = halves(cold(), RATE);
        let from_cold = reaches(&mut cold(), half, RATE);
        let mut warm = hung(size, RATE);
        hit(&mut warm, 0.1, 1.0);
        // A whole number of steps, so that both strokes fall at the start of one.
        ring(&mut warm, samples(1.0) / 128 * 128, |_| {});
        hit(&mut warm, 1.0, 1.0);
        let from_warm = reaches(&mut warm, half, RATE);
        println!("{from_cold:.0?} {from_warm:.0?}");
        assert!(
            from_cold
                .iter()
                .zip(from_warm)
                .all(|(cold, warm)| warm <= *cold)
        );
        assert!(from_warm[3] < 0.9 * from_cold[3]);
    }
}

#[test]
fn every_sample_rate_opens_alike() {
    for size in 0..2 {
        let measure = |rate: f64| {
            let struck = || {
                let mut plate = hung(size, rate);
                hit(&mut plate, 1.0, 1.0);
                plate
            };
            let half = halves(struck(), rate);
            let mut rig = rig(rate, 256);
            rig.set_param("tam_tam", size as f32);
            let sound = rig.render((2.0 * rate) as usize, &[on(0, 97, 1.0)]);
            let spectrum = Spectrum::new(&sound, rate);
            let levels: Vec<f64> = OCTAVES[..8]
                .iter()
                .map(|hz| spectrum.octave(*hz).level())
                .collect();
            (reaches(&mut struck(), half, rate), levels)
        };
        let (times, levels) = measure(RATE);
        println!("{size}: {times:.0?} {levels:.1?}");
        for rate in [44_100.0, 96_000.0, 192_000.0] {
            let (other_times, other_levels) = measure(rate);
            println!("{size} {rate}: {other_times:.0?} {other_levels:.1?}");
            for (a, b) in times.iter().zip(other_times) {
                assert!((b / a - 1.0).abs() < 0.10, "{rate}: {b} for {a} ms");
            }
            for (a, b) in levels.iter().zip(other_levels) {
                assert!((b - a).abs() < 1.5, "{rate}: {b} for {a} dB");
            }
        }
    }
}

#[test]
fn a_stroke_near_the_edge_is_brighter() {
    for (size, latest) in [(0, 0.0), (1, 30.0)] {
        let [middle, edge] = [97, 98].map(|key| {
            typical(size, key, 1.0, 2.0, |sound| {
                let spectrum = Spectrum::new(sound, RATE);
                let [low, middle, high] = [250.0, 1_000.0, 4_000.0].map(|hz| spectrum.octave(hz));
                [low.mean(), middle.blooms(), high.mean()]
            })
        });
        check("250 Hz, dB", edge[0] - middle[0], -2.0, 2.0);
        check("1 kHz, ms later", edge[1] - middle[1], -300.0, latest);
        check("4 kHz, dB", edge[2] - middle[2], 3.0, 7.0);
    }
}

#[test]
fn a_harder_stroke_is_always_louder() {
    for size in 0..2 {
        let levels: Vec<f64> = (0..10)
            .map(|n| {
                let velocity = 0.15 + 0.85 * n as f32 / 9.0;
                let sound = tam_tam(size).render(samples(1.0), &[on(0, 97, velocity)]);
                db(mean_square(&sound))
            })
            .collect();
        println!("{levels:.1?}");
        assert!(levels.windows(2).all(|pair| pair[1] > pair[0]));
    }
}

#[test]
fn a_second_stroke_adds_to_the_first() {
    for size in 0..2 {
        let mut change = 0.0;
        for n in 0..10 {
            let second = 1.0 + 0.0017 * f64::from(n);
            let strokes = [on(0, 97, 0.8), on(at(second), 97, 0.8)];
            let sound = tam_tam(size).render(samples(1.3), &strokes);
            let low = Spectrum::new(&sound, RATE).band(50.0, 300.0);
            let power = |from: f64, to: f64| {
                let part = &low[samples(from)..samples(to)];
                part.iter().map(|x| x * x).sum::<f64>() / part.len() as f64
            };
            let (after, before) = (
                power(second + 0.01, second + 0.03),
                power(second - 0.02, second),
            );
            change += db(after / before) / 10.0;
        }
        check("low modes, dB", change, -3.0, 20.0);
    }
}

#[test]
fn no_two_strokes_are_alike() {
    for size in 0..2 {
        let mut rig = tam_tam(size);
        let first = rig.render(samples(1.0), &[on(0, 97, 0.8)]);
        rig.render(1_024, &[NoteEvent::AllSoundOff { frame: 0 }]);
        let second = rig.render(samples(1.0), &[on(0, 97, 0.8)]);
        let apart: Vec<f32> = first.iter().zip(&second).map(|(a, b)| a - b).collect();
        let null = db(mean_square(&apart) / mean_square(&first));
        check("what they do not share, dB", null, -20.0, 10.0);
    }
}

#[test]
fn a_hand_damps_it() {
    for size in 0..2 {
        let events = [on(0, 97, 1.0), on(at(0.6), 101, 0.8)];
        let sound = tam_tam(size).render(samples(2.0), &events);
        let level = |from: f64| {
            db(mean_square(
                &sound[samples(from - 0.01)..samples(from + 0.01)],
            ))
        };
        let falls = (level(0.64) - level(0.94)) / 0.3;
        check("under the hand, dB a second", falls, 60.0, 180.0);
        let steepest = (0..80)
            .map(|n| 0.59 + 0.005 * f64::from(n))
            .map(|from| (level(from) - level(from + 0.05)) / 0.05)
            .fold(0.0, f64::max);
        check("at most", steepest, 60.0, 300.0);
        // Struck under the hand, little ever reaches the top.
        for (band, hz) in octaves(size, 100, 1.0, 3.0).rings.iter().zip(&OCTAVES[..6]) {
            check(&format!("{hz} Hz struck damped, s"), *band, 0.2, 1.0);
        }
    }
}

#[test]
fn a_hand_on_a_silent_tam_tam_takes_no_voice() {
    let mut rig = tam_tam(0);
    assert_eq!(peak(&rig.render(4_800, &[on(100, 101, 1.0)])), 0.0);
    assert_eq!(rig.instrument.active_voices(), 0);
    // And it is no longer there when the plate is struck.
    let struck = rig.render(samples(1.0), &[on(0, 97, 0.8)]);
    let early = mean_square(&struck[..samples(0.2)]);
    assert!(db(mean_square(&struck[samples(0.8)..]) / early) > -20.0);
}

#[test]
fn bloom_moves_the_opening_and_not_the_level() {
    for size in 0..2 {
        let [slow, middle, fast] = [0.0, 0.5, 1.0].map(|bloom| {
            let mut rig = tam_tam(size);
            rig.set_param("bloom", bloom);
            let sound = rig.render(samples(3.0), &[on(0, 97, 1.0)]);
            let opens = Spectrum::new(&sound, RATE).octave(1_000.0).blooms();
            (opens, db(mean_square(&sound[..samples(1.0)])))
        });
        println!("{slow:.1?} {middle:.1?} {fast:.1?}");
        assert!(slow.0 > middle.0 && middle.0 > fast.0);
        assert!((slow.1 - middle.1).abs() < 4.0 && (fast.1 - middle.1).abs() < 4.0);
    }
}

fn rolls_smoothly(size: usize, velocity: f32, speed: f32, takes: usize, seconds: f64) {
    println!("size {size} velocity {velocity} speed {speed}");
    let one = tam_tam(size).render(samples(1.0), &[on(0, 97, velocity)]);
    let mut mean = [0.0; 6];
    for take in 0..takes {
        let mut rig = tam_tam(size);
        rig.set_param("roll_rate", speed);
        skip(&mut rig, take);
        let sound = rig.render(samples(seconds), &[on(0, 99, velocity)]);
        let low = ripple(&sound, 50.0, 200.0);
        let middle = ripple(&sound, 400.0, 1_500.0);
        let high = ripple(&sound, 2_000.0, 8_000.0);
        let louder = db(mean_square(&sound[samples(4.0)..]) / mean_square(&one));
        let all = [low.0, middle.0, middle.1, high.0, high.1, louder];
        for (mean, value) in mean.iter_mut().zip(all) {
            *mean += value / takes as f64;
        }
    }
    check("50 to 200 Hz ripples, dB", mean[0], 0.0, 3.0);
    check("400 to 1500 Hz ripples, dB", mean[1], 0.0, 2.0);
    check("and repeats", mean[2], 0.0, 0.25);
    check("2 to 8 kHz ripples, dB", mean[3], 0.0, 2.0);
    check("and repeats", mean[4], 0.0, 0.4);
    check("over one stroke, dB", mean[5], -3.0, 3.0);
}

#[test]
fn a_roll_is_no_machine_gun() {
    for size in 0..2 {
        rolls_smoothly(size, 0.6, 1.0, 3, 14.0);
    }
}

#[test]
#[ignore = "minutes of rolls at every speed"]
fn no_roll_is_a_machine_gun() {
    std::thread::scope(|scope| {
        for size in 0..2 {
            for speed in [0.5, 1.0, 2.0] {
                scope.spawn(move || {
                    for velocity in [0.6, 1.0] {
                        rolls_smoothly(size, velocity, speed, 3, 14.0);
                    }
                });
            }
        }
    });
}

#[test]
fn a_swell_on_the_expression_is_a_swell_of_the_hands() {
    for size in 0..2 {
        let velocity = |seconds: f64| 0.12 + 0.83 * (seconds / 8.0) as f32;
        let power = tables::SIZES[size].energy.1 as f32 / 2.0;
        let times = (0..160).map(|n| 0.05 * f64::from(n));
        // Taking the key again at once changes how hard the same roll goes on.
        let by_hand: Vec<_> = times
            .clone()
            .flat_map(|t| [off(at(t), 99), on(at(t), 99, velocity(t))])
            .skip(1)
            .collect();
        let by_pedal: Vec<_> = times
            .map(|t| expression(at(t), (velocity(t) / 0.95).powf(power)))
            .chain([on(0, 99, 0.95)])
            .collect();
        let [hand, pedal] =
            [by_hand, by_pedal].map(|events| tam_tam(size).render(samples(8.0), &events));
        let points: Vec<_> = (0..12)
            .map(|n| 0.3 + 0.69 * f64::from(n))
            .map(|t| (colour_at(&hand, t), colour_at(&pedal, t)))
            .collect();
        let top = points.iter().fold(f64::MIN, |top, p| top.max(p.0.1));
        for (hand, pedal) in points {
            println!("{hand:.1?} {pedal:.1?}");
            if hand.1 > top - 25.0 {
                assert!((pedal.0 / hand.0 - 1.0).abs() < 0.15);
                assert!((pedal.1 - hand.1).abs() < 5.0);
            }
        }
    }
}

#[test]
fn a_soft_roll_stays_soft_when_the_pedal_opens() {
    for size in 0..2 {
        for soft in [0.1, 0.2, 0.5] {
            let events = [
                expression(0, soft),
                on(at(0.1), 99, 0.8),
                off(at(3.0), 99),
                expression(at(3.5), 1.0),
            ];
            let closed = tam_tam(size).render(samples(6.0), &events[..3]);
            let opened = tam_tam(size).render(samples(6.0), &events);
            for t in [3.4, 3.6, 4.0, 5.0, 5.9] {
                let (closed, opened) = (colour_at(&closed, t), colour_at(&opened, t));
                println!("{closed:.1?} {opened:.1?}");
                assert!((opened.0 / closed.0 - 1.0).abs() < 0.05);
                assert!((opened.1 - closed.1).abs() < 0.5);
            }
            let step = max_step(&opened[samples(3.4)..]);
            assert!(step < 1.5 * max_step(&closed[samples(3.4)..]));
        }
    }
}

#[test]
fn a_roll_goes_on_under_another_stroke_and_ends_with_its_key() {
    let late = |events: &[NoteEvent]| {
        let sound = tam_tam(0).render(samples(5.0), events);
        db(mean_square(&sound[samples(4.5)..]))
    };
    let held = late(&[on(0, 99, 0.6)]);
    let crossed = late(&[on(0, 99, 0.6), on(at(0.5), 97, 0.6)]);
    let ended = late(&[on(0, 99, 0.6), off(at(1.0), 99)]);
    println!("{held:.1} {crossed:.1} {ended:.1}");
    assert!(crossed > held - 2.0);
    assert!(ended < held - 3.0);
}

#[test]
fn another_size_takes_its_place_without_a_click() {
    let mut rig = tam_tam(0);
    let first = rig.render(samples(1.0), &[on(0, 97, 0.7)]);
    rig.set_param("tam_tam", 1.0);
    let ringing = rig.render(samples(0.2), &[]);
    assert!(db(mean_square(&ringing) / mean_square(&first)) > -12.0);
    let changed = rig.render(samples(1.0), &[on(0, 97, 0.7)]);
    let new = tam_tam(1).render(samples(1.0), &[on(0, 97, 0.7)]);
    let apart = db(mean_square(&changed[960..]) / mean_square(&new[960..]));
    check("the new one beside itself, dB", apart, -1.5, 1.5);
    assert!(max_step(&changed) < 1.5 * max_step(&first).max(max_step(&new)));
}

#[test]
fn it_falls_asleep() {
    let mut rig = tam_tam(0);
    rig.set_param("damping", 1.0);
    rig.render(samples(3.0), &[on(0, 97, 1.0)]);
    assert_eq!(rig.instrument.active_voices(), 0);
    assert_eq!(peak(&rig.render(1_000, &[])), 0.0);
}

#[test]
fn any_block_is_the_same_sound() {
    let events = [
        expression(0, 0.3),
        on(5, 99, 0.7),
        on(4_001, 97, 0.9),
        expression(9_000, 1.0),
        off(14_003, 99),
        on(15_111, 98, 0.4),
        on(21_007, 100, 1.0),
        on(30_013, 99, 1.0),
        expression(33_333, 0.6),
        on(41_019, 101, 0.5),
        on(47_777, 97, 0.2),
        on(47_777, 98, 0.8),
    ];
    let mut first = rig(RATE, 256);
    let reference = first.render_stereo(60_000, &events);
    first.instrument.reset();
    assert!(first.render_stereo(60_000, &events) == reference);
    for block in [1, 64, 250, 1_024] {
        let mut rig = rig(RATE, block);
        assert!(rig.render_stereo(60_000, &events) == reference, "{block}");
    }
}

#[test]
fn nothing_allocates_whatever_is_played() {
    use auris_core::{AudioBuffer, Instrument, Parameterized, PrepareContext, ProcessContext};
    let mut kit = super::super::instrument(&[super::super::METAL]);
    kit.prepare(&PrepareContext::new(RATE, 256, 2));
    let mut buffer = AudioBuffer::stereo(256, RATE);
    let ctx = ProcessContext::realtime(RATE, 256, 0, 120.0, true);
    let burst: Vec<_> = (0..20).map(|n| on(n, 97 + (n % 5) as u8, 0.9)).collect();
    let allocations = count_allocations(|| {
        for n in 0..200 {
            kit.set_param_by_key("tam_tam", (n / 7 % 2) as f32);
            kit.set_param_by_key("bloom", (n % 11) as f32 / 10.0);
            let events = if n % 9 == 0 { &burst[..] } else { &[] };
            kit.process(events, &mut buffer, &ctx);
        }
    });
    assert_eq!(allocations, 0);
}

#[test]
fn it_stays_bounded_at_every_end_of_every_control() {
    for rate in [44_100.0, 48_000.0, 88_200.0, 96_000.0, 192_000.0] {
        for corner in 0..32 {
            let end = |bit: u32| (corner >> bit & 1) as f32;
            let mut rig = rig(rate, 256);
            rig.set_param("tam_tam", end(0));
            rig.set_param("bloom", end(1));
            rig.set_param("hardness", end(2));
            rig.set_param("damping", end(3));
            rig.set_param("roll_rate", 0.5 + 1.5 * end(3));
            rig.set_param("quality", 2.0 * end(4));
            let mut events: Vec<_> = (0..20).map(|n| on(n * 480, 98, 1.0)).collect();
            events.push(on(9_601, 99, 1.0));
            let sound = rig.render((0.3 * rate) as usize, &events);
            assert!(sound.iter().all(|x| x.is_finite()));
            // Twenty of the hardest strokes at once hold twenty times the energy of one.
            let loudest = peak(&sound);
            assert!((0.01..8.0).contains(&loudest), "{rate} {corner}: {loudest}");
        }
    }
}

#[test]
fn a_draft_is_the_same_instrument() {
    let [draft, full] = [0.0, 1.0].map(|quality| {
        let mut rig = tam_tam(0);
        rig.set_param("quality", quality);
        let sound = rig.render(samples(1.5), &[on(0, 97, 1.0)]);
        let spectrum = Spectrum::new(&sound, RATE);
        [250.0, 1_000.0, 4_000.0].map(|hz| spectrum.octave(hz).level())
    });
    for (draft, full) in draft.iter().zip(full) {
        check("against full quality, dB", draft - full, -4.0, 4.0);
    }
}

/// Prints what a second of the plate costs, as a share of a core. Run in release.
#[test]
#[ignore = "a stopwatch, not a check"]
fn cost() {
    for rate in [48_000.0_f32, 96_000.0, 192_000.0] {
        for (name, draft, size) in [
            ("medium", false, 0),
            ("large", false, 1),
            ("draft", true, 0),
        ] {
            let mut plate = Plate::new();
            plate.prepare(rate);
            let mut best = f64::MAX;
            let mut worst = 0.0_f64;
            for _ in 0..7 {
                plate.reset();
                plate.wake(size, draft);
                plate.strike(Stroke {
                    joules: 12.0,
                    cutoff: 90.0,
                    seed: 1,
                });
                let mut left = (0.5 * rate) as usize;
                let seconds = left as f64 / f64::from(rate);
                let mut sum = 0.0;
                let (mut mid, mut lean) = ([0.0_f32; TICK], [0.0_f32; TICK]);
                let start = std::time::Instant::now();
                while left > 0 {
                    let count = plate.until().min(TICK).min(left);
                    let here = std::time::Instant::now();
                    plate.ring(&mut mid[..count], &mut lean[..count]);
                    worst = worst.max(here.elapsed().as_secs_f64());
                    left -= count;
                    sum += mid[0];
                    (mid, lean) = ([0.0; TICK], [0.0; TICK]);
                }
                std::hint::black_box(sum);
                best = best.min(start.elapsed().as_secs_f64() / seconds);
            }
            println!(
                "{rate} {name}: {:.2} %, longest stretch {:.0} us",
                100.0 * best,
                1e6 * worst
            );
        }
    }
}
