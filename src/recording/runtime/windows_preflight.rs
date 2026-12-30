//! Windows recording runtime preflight adapter.
#![cfg(windows)]

use super::plan::RecordingRuntimePlan;
use crate::{
    audio::{PcmFormat, runtime_audio_endpoints},
    capture::{PreparedWindow, ScreenshotCaptureError, recording_source_bounds},
    recording::{
        RecordingStartRequest,
        encoder::EncoderCapabilities,
        host_runtime::video_encoder_availability,
        quality::RecordingQualityLimits,
        runtime::{
            RecordingRuntimeError,
            plan::{RecordingAudioFacts, RecordingSourceGeometry},
            preflight::{RecordingPreflightFacts, preflight_recording_start},
        },
    },
};

const DEFAULT_AUDIO_FORMAT: PcmFormat = PcmFormat {
    sample_rate_hz: 48_000,
    channels: 2,
};

pub(super) fn windows_recording_runtime_plan(
    request: &RecordingStartRequest,
    window: Option<&PreparedWindow>,
) -> Result<RecordingRuntimePlan, RecordingRuntimeError> {
    preflight_recording_start(request, &windows_preflight_facts(request, window)?)
}

fn windows_preflight_facts(
    request: &RecordingStartRequest,
    window: Option<&PreparedWindow>,
) -> Result<RecordingPreflightFacts, RecordingRuntimeError> {
    let source = match window {
        Some(window) => window.bounds(),
        None => recording_source_bounds(&request.source).map_err(source_error)?,
    };
    Ok(facts(
        request,
        RecordingSourceGeometry {
            width: source.width,
            height: source.height,
        },
    ))
}

pub(super) fn camera_plan(
    request: &RecordingStartRequest,
    mode: crate::recording::source_set::CameraMode,
) -> Result<RecordingRuntimePlan, RecordingRuntimeError> {
    if request.audio_levels.is_some() || !mode.valid() {
        return Err(RecordingRuntimeError::UnsupportedMode);
    }
    let source = RecordingSourceGeometry {
        width: mode.width,
        height: mode.height,
    };
    let plan = preflight_recording_start(request, &facts(request, source))?;
    if plan.encoder.fps != mode.fps {
        return Err(RecordingRuntimeError::UnsupportedMode);
    }
    Ok(plan)
}

fn facts(
    request: &RecordingStartRequest,
    source: RecordingSourceGeometry,
) -> RecordingPreflightFacts {
    let encoder = video_encoder_availability();
    RecordingPreflightFacts {
        source,
        audio_endpoints: if request.audio_levels.is_some() {
            runtime_audio_endpoints()
        } else {
            Vec::new()
        },
        audio_facts: default_audio_facts(),
        encoder_capabilities: EncoderCapabilities {
            max_width: 7680,
            max_height: 4320,
            max_fps: 60,
            hardware_available: encoder.h264_hardware_available,
            software_available: encoder.h264_available,
        },
        quality_limits: RecordingQualityLimits {
            max_fps: 60,
            max_width: 7680,
            max_height: 4320,
            hardware_encoder_available: encoder.h264_hardware_available,
        },
    }
}

const fn default_audio_facts() -> RecordingAudioFacts {
    RecordingAudioFacts {
        target_format: DEFAULT_AUDIO_FORMAT,
        microphone_format: DEFAULT_AUDIO_FORMAT,
        system_loopback_format: DEFAULT_AUDIO_FORMAT,
        microphone_clock_drift_ppm: 0,
        system_loopback_clock_drift_ppm: 0,
    }
}

const fn source_error(error: ScreenshotCaptureError) -> RecordingRuntimeError {
    match error {
        ScreenshotCaptureError::UnsupportedMode
        | ScreenshotCaptureError::UnsupportedDeliveryRoute
        | ScreenshotCaptureError::InvalidSelection
        | ScreenshotCaptureError::RegionSelectionCancelled => {
            RecordingRuntimeError::UnsupportedMode
        }
        ScreenshotCaptureError::CaptureUnavailable
        | ScreenshotCaptureError::RawFrameTooLarge
        | ScreenshotCaptureError::InvalidFrame
        | ScreenshotCaptureError::PngEncodeFailed
        | ScreenshotCaptureError::TransferState
        | ScreenshotCaptureError::FileIo => RecordingRuntimeError::RuntimeUnavailable,
    }
}
