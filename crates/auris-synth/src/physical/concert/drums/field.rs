//! The two drums with a head at each end: field drum and tenor drum.
use super::heads::ClosedShell;
pub(super) const FIELD_SHELL: ClosedShell = ClosedShell {
    radius: 0.20,
    depth: 0.35,
    density: [0.35, 0.35],
    tension: [300.0, 280.0],
    ceiling: [600.0, 400.0],
    tuning: (-5.0, 12.0, 9),
};
pub(super) const TENOR_SHELL: ClosedShell = ClosedShell {
    radius: 0.203,
    depth: 0.356,
    density: [0.264, 0.264],
    tension: [1200.0, 1000.0],
    ceiling: [1_000.0, 0.0],
    tuning: (-5.0, 5.0, 5),
};
