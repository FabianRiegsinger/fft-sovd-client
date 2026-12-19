//! Pieces the desktop app and the `fft-sovd` CLI share, so both behave the
//! same: where files live ([`paths`]) and the activity log that profiles
//! flashing and usage ([`activity`]).

pub mod activity;
pub mod paths;
