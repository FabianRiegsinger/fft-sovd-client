//! Errors and the exit codes they map to.

/// Anything `run` can fail with.
#[derive(Debug, thiserror::Error)]
pub enum CliError {
    #[error(transparent)]
    Sovd(#[from] sovd_client::Error),
    #[error("could not write output: {0}")]
    Io(#[from] std::io::Error),
    #[error("could not encode JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("flash {0}")]
    Flash(#[from] sovd_client::flash::FlashError),
    #[error(transparent)]
    Settings(#[from] fft_core::settings::SettingsError),
    #[error("{0}")]
    Usage(String),
    #[error("operation {0}")]
    Operation(String),
    #[error("upload: {0}")]
    Upload(#[from] sovd_client::updates::UploadError),
    #[error("{0}")]
    Failed(String),
    #[error("verification failed: {0}")]
    Verify(String),
    #[error("token: {0}")]
    Secret(#[from] fft_core::secrets::SecretError),
    #[error("{0}")]
    Cancelled(String),
    #[error("{0}")]
    StepsFailed(String),
}

/// Exit codes, so scripts can tell failures apart. Listed in `docs/cli.md`.
pub mod exit {
    /// Something else went wrong (output, diff found differences, ...).
    pub const OTHER: u8 = 1;
    /// Bad arguments, settings, plan or package files.
    pub const USAGE: u8 = 2;
    /// The server could not be reached or stopped answering.
    pub const CONNECTION: u8 = 3;
    /// The server answered with an error.
    pub const SERVER: u8 = 4;
    /// A flash or operation ran and failed.
    pub const FLASH: u8 = 5;
    /// The flash completed but the ECU's version says it did not take.
    pub const VERIFY: u8 = 6;
    /// Another fft-sovd process is flashing the same ECU.
    pub const BUSY: u8 = 7;
    /// Stopped with Ctrl-C (the ECU may still be flashing).
    pub const CANCELLED: u8 = 130;
}

impl CliError {
    /// The process exit code for this error, see [`exit`].
    #[must_use]
    pub fn exit_code(&self) -> u8 {
        use sovd_client::flash::FlashError as F;
        let sovd = |e: &sovd_client::Error| match e {
            sovd_client::Error::Timeout(_) | sovd_client::Error::Transport(_) => exit::CONNECTION,
            sovd_client::Error::InvalidUrl { .. } | sovd_client::Error::Tls(_) => exit::USAGE,
            sovd_client::Error::Io(_) => exit::OTHER,
            _ => exit::SERVER,
        };
        match self {
            Self::Sovd(e) | Self::Upload(sovd_client::updates::UploadError::Sovd(e)) => sovd(e),
            Self::Upload(sovd_client::updates::UploadError::Io(_))
            | Self::Usage(_)
            | Self::Settings(_)
            | Self::Secret(_) => exit::USAGE,
            Self::Flash(f) => match f {
                F::Request { source, .. } => sovd(source),
                F::LostContact { .. } => exit::CONNECTION,
                F::UpdateExists(_) => exit::SERVER,
                F::Cancelled | F::Detached { .. } => exit::CANCELLED,
                F::Busy(_) => exit::BUSY,
                F::Package(_) | F::InvalidHex { .. } | F::NoUpdates { .. } => exit::USAGE,
                F::PhaseFailed { .. }
                | F::Timeout { .. }
                | F::StatusMissing { .. }
                | F::PackageChanged { .. } => exit::FLASH,
            },
            Self::Operation(_) | Self::StepsFailed(_) => exit::FLASH,
            Self::Verify(_) => exit::VERIFY,
            Self::Cancelled(_) => exit::CANCELLED,
            Self::Io(_) | Self::Json(_) | Self::Failed(_) => exit::OTHER,
        }
    }
}
