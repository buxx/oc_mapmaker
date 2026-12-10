//! Sound preview (rodio)

use std::{fs::File, io::BufReader, path::Path, time::Duration};

use rodio::{Decoder, OutputStream, OutputStreamHandle, Sink, Source};

pub struct Audio {
    // Must be kept alive while playing
    _stream: Option<OutputStream>,
    handle: Option<OutputStreamHandle>,
    sink: Option<Sink>,
    playing: Option<String>,
    pub volume: f32,
    pub error: Option<String>,
    /// Durations cache, by file name
    durations: std::collections::HashMap<String, Option<Duration>>,
}

impl Audio {
    pub fn new() -> Self {
        let (stream, handle, error) = match OutputStream::try_default() {
            Ok((stream, handle)) => (Some(stream), Some(handle), None),
            Err(e) => (None, None, Some(format!("No audio output: {e}"))),
        };
        Self {
            _stream: stream,
            handle,
            sink: None,
            playing: None,
            volume: 0.8,
            error,
            durations: Default::default(),
        }
    }

    pub fn play(&mut self, dir: &Path, name: &str) {
        self.stop();
        let Some(handle) = &self.handle else {
            return;
        };
        let result = (|| -> anyhow::Result<Sink> {
            let file = BufReader::new(File::open(dir.join(name))?);
            let source = Decoder::new(file)?;
            let sink = Sink::try_new(handle)?;
            sink.set_volume(self.volume);
            sink.append(source);
            Ok(sink)
        })();
        match result {
            Ok(sink) => {
                self.sink = Some(sink);
                self.playing = Some(name.to_string());
                self.error = None;
            }
            Err(e) => self.error = Some(format!("Can't play {name}: {e}")),
        }
    }

    pub fn stop(&mut self) {
        if let Some(sink) = self.sink.take() {
            sink.stop();
        }
        self.playing = None;
    }

    pub fn set_volume(&mut self, volume: f32) {
        self.volume = volume;
        if let Some(sink) = &self.sink {
            sink.set_volume(volume);
        }
    }

    /// Currently playing sound name
    pub fn playing(&mut self) -> Option<&str> {
        if self.sink.as_ref().is_some_and(|s| s.empty()) {
            self.sink = None;
            self.playing = None;
        }
        self.playing.as_deref()
    }

    pub fn is_playing(&mut self, name: &str) -> bool {
        self.playing() == Some(name)
    }

    pub fn duration(&mut self, dir: &Path, name: &str) -> Option<Duration> {
        *self
            .durations
            .entry(name.to_string())
            .or_insert_with(|| {
                let file = BufReader::new(File::open(dir.join(name)).ok()?);
                let decoder = Decoder::new(file).ok()?;
                decoder.total_duration().or_else(|| {
                    // Compute it by decoding (ogg vorbis often has no total duration)
                    let rate = decoder.sample_rate() as f64;
                    let channels = decoder.channels() as f64;
                    let samples = decoder.count() as f64;
                    Some(Duration::from_secs_f64(samples / rate / channels))
                })
            })
    }
}
