//! Recording state, encoder ownership, quality policy, and temporary media state.

mod availability;
#[cfg(any(windows, test))]
mod disk_guard;
#[cfg(any(windows, test))]
mod encoder;
mod host_runtime;
#[cfg(any(windows, test))]
pub(crate) mod offline;
#[cfg(any(windows, test))]
mod progress;
#[cfg(any(windows, test))]
mod quality;
mod recovery;
#[cfg(any(windows, test))]
mod runtime;
#[cfg(any(windows, test))]
mod service;
mod service_contract;
#[cfg(any(windows, test))]
mod session;
#[cfg(any(windows, test))]
mod set_clock;
#[cfg(any(windows, test))]
pub(crate) mod source_set;
#[cfg(any(windows, test))]
mod temp_media;
#[cfg(test)]
pub(crate) use temp_media::metadata::RecordingMediaMetadata;
#[cfg(test)]
mod tests;
#[cfg(test)]
pub(crate) use tests::completed_set_store;
#[cfg(any(windows, test))]
mod transfer_store;

#[cfg(test)]
pub(crate) use availability::recording_runtime_availability_from_facts;
pub(crate) use availability::{RecordingRuntimeAvailability, recording_runtime_availability};
pub(crate) use host_runtime::{
    MediaFoundationAvailability, VideoEncoderAvailability, media_foundation_availability,
    video_encoder_availability,
};
pub(crate) use recovery::PendingRecordingTransfer;
#[cfg(any(windows, test))]
pub(crate) use runtime::RecordingRuntimeError;
#[cfg(windows)]
pub(crate) use runtime::default_recording_runner_with_telemetry;
#[cfg(windows)]
pub(crate) use runtime::windows_camera::{formats as camera_formats, list as camera_devices};
pub(crate) use service_contract::RecordingStartPolicy;
#[cfg(any(windows, test))]
pub(crate) use service_contract::{
    ManualRecordingFinalizedEvent, RecordingCommandEvent, RecordingControlRequest,
    RecordingDeliverySession, RecordingProgressEvent, RecordingRunner, RecordingStartRequest,
    RecordingStartedEvent, RecordingStoppedEvent,
};
#[cfg(any(windows, test))]
pub(crate) use transfer_store::{
    LocalSet, RecordingTransferStore, RecordingTransferStoreError, SetChoice, SetOffer, SetReader,
    SetReview, SetStage, SetToken,
};

#[cfg(any(windows, test))]
pub(crate) use service::recording_monotonic_ns;

#[cfg(any(windows, test))]
pub(crate) use progress::DEFAULT_PROGRESS_MIN_INTERVAL_MS;
