//! Pieces the desktop app and the `fft-sovd` CLI share, so both behave the
//! same: where files live ([`paths`]) and the activity log that profiles
//! flashing and usage ([`activity`]) and the settings ([`settings`]).

pub mod activity;
pub mod faults;
pub mod operations;
pub mod paths;
pub mod settings;
pub mod snapshot;
