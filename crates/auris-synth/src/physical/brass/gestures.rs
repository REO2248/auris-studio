//! What a player does with a note besides holding it: a fall, a doit, a shake.
//!
//! All three follow the tube. A slide glides, but no further than it is long. Lips and
//! half-pressed valves glide too, held up for a moment at each partial of the tube they pass;
//! and a shake is the lips thrown back and forth between two of them.

use std::f32::consts::PI;

use super::{BASS_TROMBONE, EUPHONIUM, TROMBONE, has_slide};

/// Partials a note is played on. The seventh and the others that lie out of tune are not.
const PLAYED: [f32; 11] = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 8.0, 9.0, 10.0, 12.0, 16.0];

/// The note each instrument's tube sounds as its first partial with no valve down and the slide
/// in: B flat 1 for the trombones and the euphonium and an octave over it for the trumpet and
/// the flugelhorn, F1 for the horn, B flat 0 for the tuba.
fn pedal(instrument: usize) -> f32 {
    match instrument {
        1 => 29.0,
        TROMBONE | BASS_TROMBONE | EUPHONIUM => 34.0,
        3 => 22.0,
        _ => 46.0,
    }
}

/// The partial `instrument` plays `pitch` on and the semitones of tube it adds for it, as few
/// as will do.
fn tube(instrument: usize, pitch: f32) -> (f32, f32) {
    let over = (pitch.round() - pedal(instrument)).clamp(-11.0, 48.0);
    (0..=11)
        .map(|added| added as f32)
        .find_map(|added| {
            let n = ((over + added) / 12.0).exp2();
            let near = n.round();
            let close = (12.0 * (n / near).log2()).abs() < 0.35;
            (close && PLAYED.contains(&near)).then_some((near, added))
        })
        .unwrap_or((16.0, 0.0))
}

/// Seconds of breath a fall is given for each second of the Release control, and the shortest
/// and the longest.
const RUN: f32 = 3.0;
const RUN_SHORTEST: f32 = 0.06;
const RUN_LONGEST: f32 = 1.2;
/// The breath at the control's default, and the semitones a slide has fallen by its end: with
/// the level it goes at, the median of twenty-two recorded falls.
const USUAL: f32 = 0.45;
const SLIDE: f32 = 3.9;
/// The semitones lips and valves run in it, and the most they run however long it takes.
const LIPS: f32 = 7.0;
const LIPS_MOST: f32 = 14.0;
/// What lips can do to a note with nothing else to move.
const LIP_BEND: f32 = 1.5;
/// Half the width, in semitones, of the stretch round a partial that the glide is slowed in.
const CATCH: f32 = 0.8;

/// A note falling off, or ripped upward, after its key.
///
/// Everything about it is settled when the key comes up: a control moved while it sounds is for
/// the next one.
#[derive(Clone, Copy, Debug)]
pub(super) struct Fall {
    since: f32,
    run: f32,
    from: f32,
    reach: f32,
    /// The partial it leaves, unless a slide does the moving.
    partial: Option<f32>,
    /// Whether the player had no air left to blow it to its end.
    winded: bool,
}

/// Where a fall has got to.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Going {
    pub(super) pitch: f32,
    /// How much of it is over, squared, up to four: twice its length.
    pub(super) spent: f32,
    /// How far from any partial of the tube, where a half-valved note is thin and breathy.
    pub(super) between: f32,
}

impl Fall {
    pub(super) fn new(instrument: usize, pitch: f32, up: bool, release: f32) -> Self {
        let run = (RUN * release).clamp(RUN_SHORTEST, RUN_LONGEST);
        let longer = run / USUAL;
        let (partial, out) = tube(instrument, pitch);
        let slides = has_slide(instrument) && !up;
        // How far it would go in the time, and how much tube there is to go on.
        let (reach, room) = if slides {
            (SLIDE * longer.powf(1.5), 6.0 - out)
        } else if up {
            (LIPS * longer, pedal(instrument) + 48.0 - pitch)
        } else {
            (LIPS * longer, pitch - pedal(instrument) - 6.0)
        };
        let reach = reach.min(LIPS_MOST).min(room.max(LIP_BEND));
        Self {
            since: 0.0,
            run,
            from: pitch,
            reach: if up { reach } else { -reach },
            partial: (!slides).then_some(partial),
            winded: false,
        }
    }

    /// Goes on by `seconds`. `true` at the moment the breath is over.
    pub(super) fn tick(&mut self, seconds: f32) -> bool {
        let blown = self.is_blown();
        self.since += seconds;
        blown && !self.is_blown()
    }

    pub(super) fn is_blown(&self) -> bool {
        !self.winded && self.since < self.run
    }

    /// The breath is over before the fall is.
    pub(super) fn give_out(&mut self) {
        self.winded = true;
    }

    /// The time constant its last breath dies with.
    pub(super) fn fade(&self) -> f32 {
        0.1 * self.run
    }

    pub(super) fn now(&self) -> Going {
        let spent = (self.since / self.run).powi(2);
        let way = self.reach * spent.min(1.0);
        let (mut pitch, mut between) = (self.from + way, 0.0);
        if let Some(partial) = self.partial {
            let n = partial * (way / 12.0).exp2();
            let near = n.round().max(1.0);
            // Never wider than half the way to the next, so that a step ends before it.
            let half = (6.0 * ((near + 1.0) / near).log2()).min(CATCH);
            let turn = PI * (12.0 * (n / near).log2() / half).clamp(-1.0, 1.0);
            // Less than half over pi: it slows to a fifth of its speed and never turns back.
            pitch -= 0.25 * half * turn.sin();
            between = 0.5 - 0.5 * turn.cos();
        }
        Going {
            pitch,
            spent: spent.min(4.0),
            between,
        }
    }
}

/// Seconds into a note a shake starts, and how much more often than a vibrato it turns.
const SHAKE_ONSET: f32 = 0.2;
const SHAKE_HURRY: f32 = 0.6;

/// A note shaken between its own partial and the next.
#[derive(Clone, Copy, Debug)]
pub(super) struct Shake {
    pub(super) since: f32,
    step: f32,
}

impl Shake {
    pub(super) fn new(instrument: usize, pitch: f32) -> Self {
        // Under the fourth partial the next is too far for a lip to be thrown.
        let n = tube(instrument, pitch).0.max(4.0);
        Self {
            since: 0.0,
            step: 12.0 * ((n + 1.0) / n).log2(),
        }
    }

    /// Semitones over the note, for a player whose vibrato turns `rate` times a second; `None`
    /// before it starts.
    pub(super) fn now(&self, rate: f32) -> Option<f32> {
        let since = self.since - SHAKE_ONSET - 0.1 * (rate - 4.8);
        let upper = (since * (rate + SHAKE_HURRY)).fract() >= 0.5;
        (since > 0.0).then_some(if upper { self.step } else { 0.0 })
    }
}
