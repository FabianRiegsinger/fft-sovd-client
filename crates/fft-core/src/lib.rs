//! Pieces the desktop app and the `fft-sovd` CLI share, so both behave the
//! same: where files live ([`paths`]) and the activity log that profiles
//! flashing and usage ([`activity`], read back by [`log_reader`]) and the
//! settings ([`settings`]).

pub mod activity;
pub mod batch;
pub mod blockset;
pub mod faults;
pub mod flash_lock;
pub mod log_reader;
pub mod operations;
pub mod package;
pub mod paths;
pub mod secrets;
pub mod settings;
pub mod snapshot;
pub mod snapshot_diff;
