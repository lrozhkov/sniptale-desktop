//! Crash-safe temporary recording media metadata and disk state.

mod disk;
pub(crate) mod metadata;
mod state;

pub(crate) use disk::{RecoveredTempMedia, TempMediaDiskStore, TempStoreDiskError};
pub(crate) use metadata::RecordingMediaMetadata;
pub(crate) use state::TempMediaState;
pub(crate) use state::{StartupRecoveryDecision, TempMediaRecord, TempStoreError};
