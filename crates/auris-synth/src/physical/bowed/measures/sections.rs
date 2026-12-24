//! Sections of more than four players, against recorded ones and against four that are solved.

use super::electrics::{engine, note};
use super::*;
use crate::test_support::count_allocations;
use auris_core::Instrument;

/// Middle and side of one note held for `held` of `seconds`, from `players` on `instrument`.
struct Take<'a> {
    instrument: f32,
    key: u8,
    players: f32,
    held: f32,
    seconds: f32,
    params: &'a [(u32, f32)],
}

impl Take<'_> {
    fn render(&self, seed: u32) -> (Vec<f32>, Vec<f32>) {
        self.watched(seed, Quality::Standard, |_| {})
    }

    /// The same, with `watch` called after every control tick.
    fn watched(
        &self,
        seed: u32,
        quality: Quality,
        mut watch: impl FnMut(&Voice),
    ) -> (Vec<f32>, Vec<f32>) {
        let mut params = vec![
            (P_INSTRUMENT, self.instrument),
            (P_PLAYERS, self.players),
            (P_VIBRATO, 0.0),
        ];
        params.extend_from_slice(self.params);
        let mut bowed = engine(&params, 1);
        bowed.start(0, &note(self.key, 0.8, seed), quality);
        let ticks = |seconds: f32| (seconds * RATE as f32) as usize / TICK;
        let (mut left, mut right) = (Vec::new(), Vec::new());
        for tick in 0..ticks(self.seconds) {
            if tick == ticks(self.held) {
                bowed.stop(0);
            }
            let (mut mid, mut side) = ([0.0; TICK], [0.0; TICK]);
            bowed.render(&mut mid, &mut side, true);
            left.extend(mid.iter().zip(&side).map(|(mid, side)| mid + side));
            right.extend(mid.iter().zip(&side).map(|(mid, side)| mid - side));
            watch(&bowed.voices[0]);
        }
        (left, right)
    }

    fn middle(&self, seed: u32) -> Vec<f32> {
        let (left, right) = self.render(seed);
        left.iter().zip(right).map(|(l, r)| 0.5 * (l + r)).collect()
    }
}

fn long(instrument: f32, key: u8, players: f32, params: &[(u32, f32)]) -> Take<'_> {
    Take {
        instrument,
        key,
        players,
        held: 6.0,
        seconds: 5.6,
        params,
    }
}

/// Kurtosis from 3 to 6 kHz over two seconds: three is noise, more is a click a period.
fn kurtosis(samples: &[f32]) -> f64 {
    let mut filters: Vec<Biquad> = [0.541_2, 1.306_6]
        .iter()
        .flat_map(|q| {
            [
                BiquadCoefficients::highpass(48_000.0, 3_000.0, *q),
                BiquadCoefficients::lowpass(48_000.0, 6_000.0, *q),
            ]
        })
        .map(Biquad::new)
        .collect();
    let (mut second, mut fourth) = (0.0, 0.0);
    let samples = &samples[..2 * RATE];
    for sample in samples {
        let heard = filters
            .iter_mut()
            .fold(*sample, |sample, filter| filter.process_sample(sample));
        let square = f64::from(heard).powi(2);
        second += square;
        fourth += square * square;
    }
    fourth / second.powi(2) * samples.len() as f64
}

/// How wide the partials of a note at `hz` between 400 Hz and 4 kHz are, and how far their
/// middles are from it, both in cents and medians.
fn width(samples: &[f32], hz: f64) -> (f64, f64) {
    let spectrum = Spectrum::with(samples, RATE, 2 * WINDOW);
    let (mut widths, mut middles) = (Vec::new(), Vec::new());
    for n in 2..12 {
        let centre = hz * f64::from(n);
        if !(400.0..4_000.0).contains(&centre) {
            continue;
        }
        let cents = |bin: usize| 1_200.0 * (bin as f64 * spectrum.bin / centre).log2();
        let near = |low: f64, high: f64| {
            let bin = |cents: f64| centre * (cents / 1_200.0).exp2() / spectrum.bin;
            bin(low).ceil() as usize..bin(high).ceil() as usize
        };
        let floor = median(
            near(-66.0, -50.0)
                .chain(near(50.0, 66.0))
                .map(|bin| spectrum.power[bin])
                .collect(),
        );
        let (mut power, mut first, mut second) = (0.0, 0.0, 0.0);
        for bin in near(-50.0, 50.0) {
            let value = (spectrum.power[bin] - floor).max(0.0);
            power += value;
            first += value * cents(bin);
            second += value * cents(bin).powi(2);
        }
        let middle = first / power;
        widths.push((second / power - middle * middle).sqrt());
        middles.push(middle);
    }
    (median(widths), median(middles))
}

fn mean(values: impl IntoIterator<Item = f64>) -> f64 {
    let (sum, count) = values
        .into_iter()
        .fold((0.0, 0.0), |(sum, count), value| (sum + value, count + 1.0));
    sum / count
}

#[test]
fn four_players_led_through_a_section_sound_as_four_always_have() {
    // The same four strings, summed before the way down to the host's rate and after it.
    for key in [43, 69, 98] {
        let take = |through: bool| {
            let mut bowed = engine(&[(P_INSTRUMENT, 1.0), (P_PLAYERS, 4.0)], 1);
            bowed.start(0, &note(key, 0.8, 5), Quality::High);
            let voice = &mut bowed.voices[0];
            if through {
                let entries = Entries {
                    seed: 5,
                    count: 4,
                    solved: 4,
                    body: 0,
                    plucked: false,
                    response: 1.0,
                    agility: 0.0,
                    hz: 440.0,
                };
                voice.section.start(entries, &[0.0; 4]);
                voice.large = true;
            }
            let mut heard = Vec::new();
            for _ in 0..RATE / 2 / TICK {
                let (mut mid, mut side) = ([0.0; TICK], [0.0; TICK]);
                bowed.render(&mut mid, &mut side, true);
                heard.extend(mid.iter().chain(&side).copied());
            }
            heard
        };
        let (old, new) = (take(false), take(true));
        let off: Vec<f32> = old.iter().zip(&new).map(|(a, b)| a - b).collect();
        let level = db(energy(&off) / energy(&old));
        println!("key {key}: {level:.0} dB apart");
        assert!(level < -100.0, "key {key}: {level} dB");
    }
}

#[test]
fn a_large_section_is_as_smooth_and_as_wide_as_a_recorded_one() {
    let vibrato = [(P_VIBRATO, 0.35)];
    for (instrument, key) in [(1.0, 57), (1.0, 81), (3.0, 50)] {
        let mut widths = Vec::new();
        for params in [&vibrato[..], &[]] {
            let takes = each(&[5, 77, 901], |seed| {
                let heard = &long(instrument, key, 16.0, params).middle(*seed)[RATE / 2..];
                let (width, middle) = width(heard, hz(key));
                (kurtosis(heard), width, middle)
            });
            let smooth = mean(takes.iter().map(|take| take.0));
            let middle = mean(takes.iter().map(|take| take.2));
            println!("key {key}: kurtosis {smooth:.1}, {:.1?}", takes);
            assert!((2.8..3.8).contains(&smooth), "key {key}: {smooth}");
            assert!(middle.abs() < 5.0, "key {key}: {middle} cents");
            widths.push(mean(takes.iter().map(|take| take.1)));
        }
        assert!((9.0..15.0).contains(&widths[0]), "key {key}: {widths:?}");
        assert!((5.0..8.5).contains(&widths[1]), "key {key}: {widths:?}");
    }
}

#[test]
fn the_vibratos_of_a_large_section_do_not_swing_together() {
    for (instrument, key) in [(1.0, 57), (1.0, 69), (3.0, 50)] {
        let seeds: Vec<u32> = (1..9).collect();
        let swings = each(&seeds, |seed| {
            let mut middles = Vec::new();
            let vibrato = [(P_VIBRATO, 0.35)];
            long(instrument, key, 16.0, &vibrato).watched(*seed, Quality::Standard, |voice| {
                let sum: f32 = voice.section.hands().iter().sum();
                middles.push(f64::from(sum) / 16.0);
            });
            let from = &middles[1_500..];
            let average = mean(from.iter().copied());
            let window =
                |n: usize| 0.5 - 0.5 * (std::f64::consts::TAU * n as f64 / from.len() as f64).cos();
            let seconds = from.len() as f64 / 1_500.0;
            let mut power = 0.0;
            for turn in 0..60 {
                let at = f64::from(turn) / seconds;
                if !(4.3..6.6).contains(&at) {
                    continue;
                }
                let (mut re, mut im) = (0.0, 0.0);
                for (n, value) in from.iter().enumerate() {
                    let (sin, cos) = (std::f64::consts::TAU * at * n as f64 / 1_500.0).sin_cos();
                    re += (value - average) * window(n) * cos;
                    im += (value - average) * window(n) * sin;
                }
                power += re * re + im * im;
            }
            // A Hann window's squares sum to three eighths of its length.
            (power * 2.0 / 0.375).sqrt() / from.len() as f64
        });
        let swing = median(swings.clone());
        println!("key {key}: {swing:.2} cents, {swings:.1?}");
        assert!(swing < 2.2, "key {key}: {swing} cents");
    }
}

#[test]
fn a_section_is_as_loud_whatever_its_size() {
    for (instrument, keys) in [(1.0, [57, 69, 76]), (3.0, [38, 43, 50])] {
        // A few players beat slowly against each other, so it takes many takes to know how loud
        // they are.
        let seeds: Vec<u32> = (1..13).collect();
        let level = |players: f32| {
            mean(keys.map(|key| {
                let take = Take {
                    seconds: 2.0,
                    ..long(instrument, key, players, &[])
                };
                db(mean(each(&seeds, |seed| {
                    energy(&take.middle(*seed)[RATE / 2..])
                })))
            }))
        };
        let four = level(4.0);
        for players in [5.0, 8.0, 12.0, 16.0] {
            let off = level(players) - four;
            println!("instrument {instrument}, {players} players: {off:+.1} dB");
            assert!(off.abs() < 1.5, "{players} players: {off} dB");
        }
    }
}

#[test]
fn a_large_section_keeps_its_weight_on_short_notes() {
    let seeds: Vec<u32> = (1..17).collect();
    for (instrument, keys) in [(1.0, [57, 69, 76, 81]), (3.0, [36, 45, 50, 57])] {
        for held in [0.06, 0.08, 0.12] {
            let measure = |players: f32| {
                let takes = each(&seeds, |seed| {
                    keys.map(|key| {
                        let take = Take {
                            instrument,
                            key,
                            players,
                            held,
                            seconds: held + 0.7,
                            params: &[],
                        };
                        let heard = take.middle(*seed);
                        let loudest = (0..heard.len() - 960)
                            .step_by(48)
                            .map(|at| energy(&heard[at..at + 960]))
                            .fold(0.0, f64::max);
                        (energy(&heard), db(loudest))
                    })
                });
                let whole = mean((0..4).map(|key| db(mean(takes.iter().map(|t| t[key].0)))));
                (whole, mean(takes.iter().flatten().map(|take| take.1)))
            };
            let (four, sixteen) = (measure(4.0), measure(16.0));
            let (whole, top) = (sixteen.0 - four.0, sixteen.1 - four.1);
            println!("instrument {instrument}, held {held}: {whole:+.1} dB, loudest {top:+.1}");
            assert!(
                whole.abs() < 2.0 && top.abs() < 4.0,
                "{held}: {whole} {top}"
            );
        }
    }
}

#[test]
fn the_players_of_a_large_section_come_in_one_after_another() {
    let spread = |agility: f32| {
        let mut deviations = Vec::new();
        let mut section = Section::default();
        section.prepare(48_000.0);
        for seed in 0..200 {
            let within = 0.036 * (1.0 - 0.72 * agility) * 48_000.0;
            let waits = [
                0.0,
                within * seeded(seed, 13),
                within * seeded(seed, 21),
                0.0,
            ];
            section.start(
                Entries {
                    seed,
                    count: 16,
                    solved: 3,
                    body: 0,
                    plucked: false,
                    response: 1.0,
                    agility,
                    hz: 440.0,
                },
                &waits,
            );
            let entries: Vec<f64> = waits[..3]
                .iter()
                .copied()
                .chain(section.entries())
                .map(|samples| f64::from(samples) / 48.0)
                .collect();
            assert_eq!(entries.len(), 16);
            let average = mean(entries.iter().copied());
            deviations.push(mean(entries.iter().map(|at| (at - average).powi(2))).sqrt());
        }
        mean(deviations)
    };
    let (slow, fast) = (spread(0.0), spread(1.0));
    println!("entries spread by {slow:.0} ms, {fast:.0} in a fast run");
    assert!((25.0..45.0).contains(&slow) && (8.0..28.0).contains(&fast));
}

#[test]
fn a_large_section_sits_around_the_middle_from_its_first_instant() {
    let seeds: Vec<u32> = (1..21).collect();
    for (instrument, key, technique) in [(1.0, 69, 0.0), (1.0, 69, 1.0), (3.0, 43, 1.0)] {
        let lean = mean(each(&seeds, |seed| {
            let params = [(P_TECHNIQUE, technique)];
            let take = Take {
                seconds: 0.03,
                ..long(instrument, key, 16.0, &params)
            };
            let (left, right) = take.render(*seed);
            db(energy(&left[..960])) - db(energy(&right[..960]))
        }));
        println!("key {key}, technique {technique}: {lean:+.2} dB to the left");
        assert!(lean.abs() < 1.5, "key {key}: {lean} dB");
    }
}

#[test]
fn a_plucked_player_of_a_large_section_is_silent_until_their_own_pluck() {
    let params = [(P_INSTRUMENT, 3.0), (P_PLAYERS, 16.0), (P_TECHNIQUE, 1.0)];
    let mut bowed = engine(&params, 1);
    bowed.start(0, &note(43, 0.8, 9), Quality::Standard);
    let voice = &mut bowed.voices[0];
    let bow = voice.bow;
    for player in voice.players.iter_mut().take(voice.solved).skip(1) {
        assert!(player.wait > 0);
        let mut before = 0.0_f32;
        while player.wait > 0 {
            before = before.max(player.step(&bow).abs());
        }
        let after = (0..480).fold(0.0_f32, |most, _| most.max(player.step(&bow).abs()));
        assert!(before < 0.01 * after, "{before} before, {after} after");
    }
}

#[test]
fn a_follower_keeps_its_own_pitch_and_its_leaders_level() {
    // A note of twenty partials that dies away, and one follower twenty cents to either side.
    let pitch = 43.0_f32;
    let tone = |at: usize| {
        let seconds = at as f64 / 48_000.0;
        (1..21)
            .map(|n| {
                let turn = std::f64::consts::TAU * hz(43) * f64::from(n) * seconds;
                (turn + f64::from(n * n)).sin() / f64::from(n)
            })
            .sum::<f64>()
            * 10.0_f64.powf(-0.3 * seconds)
    };
    for detune in [-20.0_f32, 20.0] {
        let mut section = Section::default();
        section.prepare(48_000.0);
        let entries = Entries {
            seed: 3,
            count: 2,
            solved: 1,
            body: 2,
            plucked: true,
            response: 1.0,
            agility: 0.0,
            hz: hz(43) as f32,
        };
        section.start(entries, &[0.0; 4]);
        section.settle(pitch, &[0.0]);
        section.detune(detune);
        let (mut leader, mut follower) = (Vec::new(), Vec::new());
        let fingering = Fingering {
            since: 0.0,
            vibrato: 0.0,
            ticks_per_second: 1_500.0,
        };
        for tick in 0..5 * 1_500 {
            section.tick(pitch, &[0.0], fingering);
            for at in tick * TICK..(tick + 1) * TICK {
                leader.push(section.lead(0, &[tone(at) as f32]));
            }
            let (mut heard, mut seated) = ([0.0; TICK], [0.0; TICK]);
            section.follow(&mut heard, &mut seated);
            follower.extend_from_slice(&heard);
        }
        let gain = section.gain();
        let mut worst = 0.0_f64;
        for at in (9_600..leader.len() - 4_800).step_by(480) {
            let level = |heard: &[f32]| db(energy(&heard[at..at + 4_800]));
            worst = worst.max((level(&follower) - level(&leader) - gain).abs());
        }
        let cents = cents_from(&follower[48_000..], 48_000.0, hz(43));
        println!(
            "{detune:+} cents: heard {cents:+.1}, level within {worst:.2} dB, {} steps",
            section.steps()
        );
        assert!(section.steps() >= 3 && worst < 1.0, "{worst} dB");
        assert!((cents - f64::from(detune)).abs() < 3.0, "{cents} cents");
    }
}

#[test]
fn a_large_section_does_not_beat() {
    // How much of the slow movement of a partial's level is one line: medians of partials 2 to 8.
    let shares = each(&[5, 77, 901], |seed| {
        let heard = &long(1.0, 57, 16.0, &[]).middle(*seed)[RATE / 2..];
        let frames = heard.as_chunks::<960>().0;
        median(
            (2..9)
                .map(|n| {
                    let levels: Vec<f64> = frames
                        .iter()
                        .map(|frame| db(goertzel(frame, 48_000.0, hz(57) * f64::from(n)).powi(2)))
                        .collect();
                    let average = mean(levels.iter().copied());
                    let count = levels.len() as f64;
                    let lines: Vec<f64> = (0..(10.0 * count * 0.02) as usize)
                        .map(|turn| {
                            let (mut re, mut im) = (0.0, 0.0);
                            for (n, level) in levels.iter().enumerate() {
                                let along = std::f64::consts::TAU * n as f64 / count;
                                let window = 0.5 - 0.5 * along.cos();
                                let (sin, cos) = (along * turn as f64).sin_cos();
                                re += (level - average) * window * cos;
                                im += (level - average) * window * sin;
                            }
                            if turn == 0 { 0.0 } else { re * re + im * im }
                        })
                        .collect();
                    let strongest = lines
                        .windows(3)
                        .map(|part| part.iter().sum())
                        .fold(0.0, f64::max);
                    strongest / lines.iter().sum::<f64>()
                })
                .collect(),
        )
    });
    println!("strongest line {shares:.2?}");
    assert!(mean(shares.iter().copied()) < 0.3, "{shares:?}");
}

#[test]
fn a_large_section_plays_the_same_music_at_every_quality_and_through_a_slur() {
    let level = |quality: Quality| {
        let takes = each(&[3, 4, 5, 6], |seed| {
            let take = Take {
                seconds: 2.5,
                ..long(1.0, 69, 16.0, &[])
            };
            let (left, _) = take.watched(*seed, quality, |_| {});
            (
                energy(&left[RATE / 2..]),
                width(&left[RATE / 2..], hz(69)).1,
            )
        });
        assert!(takes.iter().all(|take| take.1.abs() < 6.0), "{takes:?}");
        db(mean(takes.iter().map(|take| take.0)))
    };
    let standard = level(Quality::Standard);
    for quality in [Quality::Draft, Quality::High] {
        let off = level(quality) - standard;
        println!("{quality:?}: {off:+.1} dB");
        assert!(off.abs() < 2.0, "{quality:?}: {off} dB");
    }

    // An octave up under a slur and an octave down again, against four players doing it.
    let slurs = each(&[4.0, 16.0], |players| {
        let params = [
            ("instrument", 1.0),
            ("players", *players),
            ("legato", 1.0),
            ("vibrato", 0.0),
        ];
        let mut rig = strings(&params, 48_000.0);
        rig.render(RATE, &[on(57, 0.8)]);
        [(57, 69), (69, 57)].map(|(from, to)| {
            let slide = rig.render(RATE / 2, &[on(to, 0.8), off(from)]);
            let steady = rig.render(RATE * 2, &[]);
            let quietest = slide
                .as_chunks::<2_400>()
                .0
                .iter()
                .map(|part| db(energy(part) / 2_400.0))
                .fold(f64::MAX, f64::min);
            let level = db(energy(&steady) / steady.len() as f64);
            (width(&steady, hz(to)).1, quietest - level)
        })
    });
    println!("slurred up and down, cents and deepest dip: {slurs:.1?}");
    for (four, sixteen) in slurs[0].iter().zip(&slurs[1]) {
        assert!(
            sixteen.0.abs() < 6.0 && sixteen.1 > four.1 - 6.0,
            "{slurs:?}"
        );
    }
}

#[test]
fn a_large_muted_section_does_not_depend_on_blocks_and_repeats_itself() {
    let events = [
        NoteEvent::note_on(73, 57, 0.8),
        NoteEvent::note_on(1_301, 60, 0.5),
        NoteEvent::PitchBend {
            frame: 2_000,
            semitones: 1.5,
        },
        NoteEvent::NoteOff {
            frame: 5_333,
            key: 57,
        },
        NoteEvent::note_on(9_100, 64, 0.9),
    ];
    for (instrument, mute, technique) in [(1.0, 1.0, 0.0), (7.0, 0.0, 1.0), (0.0, 2.0, 2.0)] {
        let params = [
            ("instrument", instrument),
            ("mute", mute),
            ("technique", technique),
            ("players", 16.0),
        ];
        let renders = each(&[1, 64, 250, 1_024], |block| {
            let mut physical = Physical::new(Model::Violin);
            for (key, value) in params {
                assert!(physical.set_param_by_key(key, value));
            }
            let mut rig = Rig::new(Box::new(physical), 48_000.0, *block, 2);
            let first = rig.render_stereo(16_000, &events);
            rig.instrument.reset();
            assert!(rig.render_stereo(16_000, &events) == first, "reset");
            first
        });
        assert!(energy(&renders[0].0) > 0.0);
        for (render, block) in renders.iter().zip([1, 64, 250, 1_024]) {
            assert!(*render == renders[0], "{block} frames: {params:?}");
        }
    }
}

#[test]
fn a_large_section_neither_allocates_nor_leans_when_it_has_no_width() {
    let mut physical = Physical::new(Model::Violin);
    for (key, value) in [("players", 16.0), ("mute", 1.0), ("width", 0.0)] {
        assert!(physical.set_param_by_key(key, value));
    }
    physical.prepare(&PrepareContext::new(48_000.0, 256, 2));
    let mut buffer = auris_core::AudioBuffer::stereo(256, 48_000.0);
    let context = auris_core::ProcessContext::realtime(48_000.0, 256, 0, 120.0, true);
    let ids: Vec<_> = ["players", "mute", "technique", "instrument", "quality"]
        .iter()
        .map(|key| physical.descriptor_for_key(key).unwrap().clone())
        .collect();
    let mut leaned = false;
    let allocations = count_allocations(|| {
        for n in 0..80_u8 {
            // Every voice is stolen several times over, and every control moved.
            for (step, id) in ids.iter().enumerate() {
                let along = f32::from(n) * [0.31, 0.27, 0.17, 0.23, 0.11][step];
                physical.set_param(id.id, id.min + along % (id.max - id.min + 1.0));
            }
            let events = [on(30 + n % 60, 0.8), off(30 + n.wrapping_sub(3) % 60)];
            physical.process(&events, &mut buffer, &context);
            leaned |= buffer.channel(0) != buffer.channel(1);
            assert!(buffer.channel(0).iter().all(|s| s.abs() < 8.0));
        }
    });
    assert_eq!(allocations, 0);
    assert!(!leaned, "left and right differ at no width");
}
