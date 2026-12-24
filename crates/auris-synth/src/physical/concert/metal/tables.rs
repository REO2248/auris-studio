//! What a medium and a large tam-tam are made of.
//!
//! The plates were fitted to recordings of a 71 cm and a 1 m tam-tam by running the transport
//! of [`super::plate`] alone. `thickness`, `energy` and `quiet` are effective values: they trade
//! against each other and against [`COUPLING`], and only the sound they give together means
//! anything.

/// Strength of the exchange between bands in a plate of unit density and thickness, from five
/// direct simulations of a vibrating plate.
pub(super) const COUPLING: f64 = 30.0;
/// Of the bronze, in kilograms per cubic metre.
pub(super) const DENSITY: f64 = 8860.0;
/// How far above the front the spectrum reaches, as a share of the front's frequency.
pub(super) const TAIL: f64 = 0.27;
/// How much of what flows through a band stirs the phases of its lines, and the most of it that
/// counts, per second. None leaves separate lines from the first moment; ten times as much
/// leaves noise for three seconds.
pub(super) const STIR: f64 = 3.8;
pub(super) const STIR_LIMIT: f64 = 64.0;
/// Spread of the weights of the lines and of the strengths of the low modes, in decibels.
pub(super) const LINE_SPREAD: f32 = 5.0;
pub(super) const MODE_SPREAD: f32 = 3.0;
/// How far to either side a group of lines may be heard.
pub(super) const LEAN: f32 = 0.35;
/// Which two gongs of all that could have been cast these are. Chosen once, with `find_a_gong`
/// in the tests.
pub(super) const CAST: u32 = 42;

/// Where [`Size::heard`] gives its weights, in hertz.
pub(super) const HEARD_AT: [f32; 9] = [
    63.0, 125.0, 250.0, 500.0, 1_000.0, 2_000.0, 4_000.0, 8_000.0, 16_000.0,
];

/// One tam-tam.
pub(super) struct Size {
    /// In square metres.
    pub area: f64,
    /// In metres.
    pub thickness: f64,
    /// Energy density under which the exchange between bands no longer falls with it.
    pub quiet: f64,
    /// Energy of the hardest stroke in joules, and the power of the velocity it follows.
    pub energy: (f64, f64),
    /// Highest frequency the beater reaches at that stroke, and the power of the velocity it
    /// follows.
    pub cutoff: (f64, f64),
    /// Power of the frequency the stroke's spectrum falls with above that.
    pub slope: f64,
    /// Decay to -60 dB at 1 kHz in seconds, the power of the frequency it falls with, and the
    /// longest there is.
    pub rings: (f64, f64, f64),
    /// Highest of the modes that are kept one by one, in hertz.
    pub split: f64,
    /// How far the plate's stretch bends the low modes at the hardest stroke.
    pub glide: f64,
    /// The lowest modes, in hertz, and the spacing of the rest up to the split.
    pub modes: &'static [f64],
    pub spacing: f64,
    /// How well each part of the spectrum is heard, in decibels at [`HEARD_AT`].
    pub heard: [f32; 9],
}

pub(super) const SIZES: [Size; 2] = [
    Size {
        area: 0.397,
        thickness: 2.16e-3,
        quiet: 2.05e-3,
        energy: (7.05, 4.4),
        cutoff: (96.0, 0.35),
        slope: 8.9,
        rings: (6.9, 1.05, 60.0),
        split: 500.0,
        glide: 0.056,
        modes: &[83.3, 160.7, 166.7, 174.0, 184.0, 195.0, 202.0, 238.0, 262.0],
        spacing: 9.0,
        heard: [-4.6, 0.0, -1.1, -16.5, -4.8, -10.4, -7.8, -9.1, -9.1],
    },
    Size {
        area: 0.81,
        thickness: 2.54e-3,
        quiet: 7.21e-3,
        energy: (12.0, 4.7),
        cutoff: (62.0, 0.43),
        slope: 9.0,
        rings: (11.5, 0.80, 100.0),
        split: 420.0,
        glide: 0.040,
        modes: &[
            66.0, 96.7, 116.0, 182.0, 188.0, 193.0, 219.0, 241.3, 248.7, 252.7, 260.0, 272.0,
        ],
        spacing: 6.2,
        heard: [0.0, -3.6, -4.7, -11.4, -8.1, -15.3, -16.6, -22.7, -22.7],
    },
];
