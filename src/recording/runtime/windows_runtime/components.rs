use crate::recording::{
    encoder::windows_sink_writer::WindowsMp4SinkWriter,
    runtime::{
        RecordingRuntimeError,
        audio_source::RecordingPcmAudioSource,
        windows_audio::{WindowsAudioPipeline, windows_audio_pipeline},
        windows_video::WindowsWgcRecordingVideoSource,
    },
};

use super::{
    errors::{sink_writer_create_error, worker_error},
    start::WindowsRecordingWorkerStart,
};

type WindowsRecordingAudioSource = Option<RecordingPcmAudioSource<WindowsAudioPipeline>>;

pub(super) fn create_worker_components(
    start: WindowsRecordingWorkerStart,
    barrier: Option<super::group::Barrier>,
) -> Result<(Video, WindowsRecordingAudioSource, WindowsMp4SinkWriter), RecordingRuntimeError> {
    // Cold codec activation can take several seconds. Complete it before either live source
    // starts, so buffered capture timestamps cannot include encoder initialization time.
    let sink = WindowsMp4SinkWriter::create(&start.media_path, &start.sink_plan)
        .map_err(sink_writer_create_error)?;
    let grouped = barrier.is_some();
    let camera = barrier
        .map(super::group::Barrier::wait)
        .transpose()?
        .flatten();
    let audio = start
        .audio
        .map(|audio| windows_audio_pipeline(&audio.selection, audio.mix))
        .transpose()?;
    let (audio, audio_origin) = audio.unzip();
    let video = if let Some(mut camera) = camera {
        camera.begin().map_err(worker_error)?;
        Video::Camera(camera)
    } else {
        Video::Window(
            WindowsWgcRecordingVideoSource::start(
                &start.source,
                start.window,
                start.include_cursor,
                start.sink_plan.video.clone(),
                audio_origin,
                grouped,
            )
            .map_err(worker_error)?,
        )
    };
    Ok((video, audio.map(RecordingPcmAudioSource::new), sink))
}

use crate::recording::runtime::{
    pause::PauseTimeline,
    windows_camera::Camera,
    worker::{RecordingVideoPoll, RecordingVideoSource, RecordingWorkerError},
};

pub(super) enum Video {
    Window(WindowsWgcRecordingVideoSource),
    Camera(Camera),
}
impl RecordingVideoSource for Video {
    fn active_origin_100ns(&self) -> Option<i64> {
        match self {
            Self::Window(v) => v.active_origin_100ns(),
            Self::Camera(v) => v.active_origin_100ns(),
        }
    }
    fn next_video_sample(
        &mut self,
        time: &PauseTimeline,
    ) -> Result<RecordingVideoPoll, RecordingWorkerError> {
        match self {
            Self::Window(v) => v.next_video_sample(time),
            Self::Camera(v) => v.next_video_sample(time),
        }
    }
}
