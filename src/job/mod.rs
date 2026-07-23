mod runtime;
mod source;
mod tools;

use std::path::PathBuf;

pub use source::JobSource;

use runtime::ColabTranscriber;
use source::{PreparedInput, SystemSource};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Queued,
    DownloadingSource,
    Allocating,
    Uploading,
    Installing,
    Transcribing,
    Downloading,
    CleaningUp,
    Complete,
    Failed,
}

impl Stage {
    pub const fn progress(self) -> u8 {
        match self {
            Self::Queued => 2,
            Self::DownloadingSource => 10,
            Self::Allocating => 20,
            Self::Uploading => 32,
            Self::Installing => 48,
            Self::Transcribing => 70,
            Self::Downloading => 88,
            Self::CleaningUp => 96,
            Self::Complete | Self::Failed => 100,
        }
    }
}

#[derive(Clone, Debug)]
pub enum JobEvent {
    Stage(Stage),
    Log(String),
    Estimate(TimeEstimate),
    Finished(Result<PathBuf, String>),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TimeEstimate {
    pub media_seconds: f64,
    pub processing_seconds: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WhisperModel {
    LargeV3Turbo,
    LargeV3,
}

impl WhisperModel {
    pub const fn identifier(self) -> &'static str {
        match self {
            Self::LargeV3Turbo => "large-v3-turbo",
            Self::LargeV3 => "large-v3",
        }
    }

    const fn processing_factor(self) -> f64 {
        match self {
            Self::LargeV3Turbo => 0.05,
            Self::LargeV3 => 0.33,
        }
    }

    fn estimate(self, media_seconds: f64) -> TimeEstimate {
        TimeEstimate {
            media_seconds,
            processing_seconds: media_seconds * self.processing_factor(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct JobRequest {
    pub source: JobSource,
    pub model: WhisperModel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Capabilities {
    pub colab: bool,
    pub yt_dlp: bool,
    pub deno: bool,
}

pub fn capabilities() -> Capabilities {
    Capabilities {
        colab: runtime::is_available(),
        yt_dlp: source::yt_dlp_is_available(),
        deno: source::deno_is_available(),
    }
}

trait SourceAdapter {
    fn prepare(
        &self,
        source: &JobSource,
        emit: &mut dyn FnMut(JobEvent),
    ) -> Result<PreparedInput, String>;
}

trait TranscriberAdapter {
    fn transcribe(
        &self,
        input: &PreparedInput,
        model: WhisperModel,
        emit: &mut dyn FnMut(JobEvent),
    ) -> Result<(), String>;
}

pub fn run(request: &JobRequest, mut emit: impl FnMut(JobEvent)) {
    run_with(request, &SystemSource, &ColabTranscriber, &mut emit);
}

fn run_with(
    request: &JobRequest,
    source: &dyn SourceAdapter,
    transcriber: &dyn TranscriberAdapter,
    emit: &mut dyn FnMut(JobEvent),
) {
    let mut prepared = match source.prepare(&request.source, emit) {
        Ok(prepared) => prepared,
        Err(error) => {
            fail(error, emit);
            return;
        }
    };

    let result = transcriber.transcribe(&prepared, request.model, emit);
    if let Err(warning) = prepared.cleanup() {
        emit(JobEvent::Log(warning));
    }
    match result {
        Ok(()) => {
            emit(JobEvent::Stage(Stage::Complete));
            emit(JobEvent::Finished(Ok(prepared.output)));
        }
        Err(error) => fail(error, emit),
    }
}

fn fail(error: String, emit: &mut dyn FnMut(JobEvent)) {
    emit(JobEvent::Stage(Stage::Failed));
    emit(JobEvent::Finished(Err(error)));
}

pub fn format_time(seconds: f64) -> String {
    runtime::format_time(seconds)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FakeSource {
        result: Result<PathBuf, String>,
    }

    impl SourceAdapter for FakeSource {
        fn prepare(
            &self,
            _source: &JobSource,
            _emit: &mut dyn FnMut(JobEvent),
        ) -> Result<PreparedInput, String> {
            self.result.clone().map(PreparedInput::for_test)
        }
    }

    struct FakeTranscriber(Result<(), String>);

    impl TranscriberAdapter for FakeTranscriber {
        fn transcribe(
            &self,
            _input: &PreparedInput,
            _model: WhisperModel,
            emit: &mut dyn FnMut(JobEvent),
        ) -> Result<(), String> {
            emit(JobEvent::Stage(Stage::CleaningUp));
            self.0.clone()
        }
    }

    fn request() -> JobRequest {
        JobRequest {
            source: JobSource::Local(PathBuf::from("input.mp3")),
            model: WhisperModel::LargeV3Turbo,
        }
    }

    #[test]
    fn successful_job_finishes_with_the_prepared_output() {
        let output = PathBuf::from("output.txt");
        let source = FakeSource {
            result: Ok(output.clone()),
        };
        let mut events = Vec::new();

        run_with(
            &request(),
            &source,
            &FakeTranscriber(Ok(())),
            &mut |event| {
                events.push(event);
            },
        );

        assert!(matches!(
            events.get(events.len() - 2),
            Some(JobEvent::Stage(Stage::Complete))
        ));
        assert!(matches!(events.last(), Some(JobEvent::Finished(Ok(path))) if path == &output));
    }

    #[test]
    fn transcription_failure_is_reported_after_cleanup() {
        let source = FakeSource {
            result: Ok(PathBuf::from("output.txt")),
        };
        let mut events = Vec::new();

        run_with(
            &request(),
            &source,
            &FakeTranscriber(Err("runtime failed".to_owned())),
            &mut |event| events.push(event),
        );

        assert!(matches!(
            events.first(),
            Some(JobEvent::Stage(Stage::CleaningUp))
        ));
        assert!(matches!(
            events.get(events.len() - 2),
            Some(JobEvent::Stage(Stage::Failed))
        ));
        assert!(
            matches!(events.last(), Some(JobEvent::Finished(Err(error))) if error == "runtime failed")
        );
    }

    #[test]
    fn source_failure_does_not_start_the_transcriber() {
        let source = FakeSource {
            result: Err("source failed".to_owned()),
        };
        let mut events = Vec::new();

        run_with(
            &request(),
            &source,
            &FakeTranscriber(Ok(())),
            &mut |event| events.push(event),
        );

        assert_eq!(events.len(), 2);
        assert!(matches!(
            events.first(),
            Some(JobEvent::Stage(Stage::Failed))
        ));
        assert!(
            matches!(events.last(), Some(JobEvent::Finished(Err(error))) if error == "source failed")
        );
    }
}
