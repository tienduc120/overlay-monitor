use std::error::Error;
use std::fmt;
use std::sync::mpsc::Sender;
use std::time::Duration;

use monitor_domain::{Layout, Reading, Sample, Snapshot, Sticks, clamp_interval};
use platform_clock::{Clock, Timestamp};

use crate::settings::layout_of;
use crate::{Extras, GpuSensors, ReadError, Sensor, Sensors, Settings};

/// What the UI thread tells the sampler; it lives here, not in the root, because the delivery layer holds the sender.
#[derive(Debug)]
pub enum SamplerControl {
    /// Follow these settings, and draw the readings again in them at once.
    Apply(Settings),
    /// Answer with every reading as it stands, without sampling again.
    Report(Sender<Vec<ReadingReport>>),
}

/// What one reading last said.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Outcome {
    #[default]
    NotYet,
    /// The first read after start or after a GPU swap failed. Load and FPS need two reads, so the first only keeps a
    /// baseline; a second failure is the real one.
    WarmingUp(String),
    Value(f64),
    Unavailable(String),
    Failed(String),
}

impl Outcome {
    fn text(&self) -> String {
        match self {
            Self::NotYet => String::from("not read yet"),
            Self::WarmingUp(error) => format!("warming up: {error}"),
            Self::Value(value) => format!("{value:.1}"),
            Self::Unavailable(reason) => format!("unavailable: {reason}"),
            Self::Failed(error) => format!("failed: {error}"),
        }
    }
}

/// Whether `next` is worth a log line after `previous`: a change of kind or of text is, a new value after a value is
/// not, the first value is not, and neither is a warm-up or the value after one.
#[must_use]
pub fn is_news(previous: &Outcome, next: &Outcome) -> bool {
    match (previous, next) {
        (Outcome::Value(_) | Outcome::NotYet | Outcome::WarmingUp(_), Outcome::Value(_))
        | (_, Outcome::WarmingUp(_)) => false,
        _ => previous != next,
    }
}

/// Keeps `next` as what the reading said, and logs it when it is news. A first read that fails is a warm-up.
fn remember(said: &mut Outcome, next: Outcome, reading: &str) {
    let next = match (&*said, next) {
        (Outcome::NotYet, Outcome::Failed(error)) => Outcome::WarmingUp(error),
        (_, next) => next,
    };
    if is_news(said, &next) {
        match &next {
            Outcome::Failed(error) => tracing::warn!(reading, error, "reading failed"),
            Outcome::Unavailable(reason) => tracing::info!(reading, reason, "reading unavailable"),
            Outcome::Value(_) => tracing::info!(reading, "reading recovered"),
            Outcome::NotYet | Outcome::WarmingUp(_) => {}
        }
    }
    *said = next;
}

/// One reading as the diagnostics report lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReadingReport {
    pub reading: &'static str,
    pub outcome: String,
    pub details: Option<String>,
}

/// The text lines to draw for one round of readings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OverlayFrame {
    pub lines: Vec<String>,
}

/// Reads every sensor and renders the latest readings as overlay lines.
pub struct Sampler<C> {
    sensors: Sensors,
    gpus: Box<dyn GpuSensors>,
    /// The adapter the current GPU sensors were opened for.
    gpu: Option<String>,
    clock: C,
    layout: Layout,
    snapshot: Snapshot,
    outcomes: Outcomes,
}

impl<C> fmt::Debug for Sampler<C> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Sampler")
            .field("layout", &self.layout)
            .field("snapshot", &self.snapshot)
            .finish_non_exhaustive()
    }
}

/// What each sensor's last read said, for the report.
#[derive(Default)]
struct Outcomes {
    fps: Outcome,
    cpu_load: Outcome,
    cpu_temp: Outcome,
    gpu_load: Outcome,
    gpu_temp: Outcome,
    memory_load: Outcome,
    memory_temp: Outcome,
}

/// What one read did to its slot, which decides what happens to the extras that came with it.
#[derive(Clone, Copy)]
enum ReadEffect {
    Fresh,
    Kept,
    Cleared,
}

impl<C: Clock> Sampler<C> {
    /// `sensors` already hold the GPU pair for `settings.gpu`; `gpus` opens another when the settings change it.
    pub fn new(sensors: Sensors, gpus: Box<dyn GpuSensors>, clock: C, settings: &Settings) -> Self {
        Self {
            sensors,
            gpus,
            gpu: settings.gpu.clone(),
            clock,
            layout: layout_for(settings),
            snapshot: Snapshot::default(),
            outcomes: Outcomes::default(),
        }
    }

    /// Takes new lines, labels, and interval, and follows another GPU when the settings name one.
    pub fn apply(&mut self, settings: &Settings) {
        self.layout = layout_for(settings);
        if settings.gpu != self.gpu {
            let pair = self.gpus.open(settings.gpu.as_deref());
            self.sensors.gpu_load = pair.load;
            self.sensors.gpu_temp = pair.temp;
            self.gpu.clone_from(&settings.gpu);
            // The old adapter's numbers must not show under the new one.
            for reading in [
                Reading::GpuLoad,
                Reading::GpuTemp,
                Reading::GpuFanRpm,
                Reading::GpuMemoryMhz,
                Reading::GpuVideoLoad,
            ] {
                self.snapshot.set(reading, None);
            }
            self.outcomes.gpu_load = Outcome::NotYet;
            self.outcomes.gpu_temp = Outcome::NotYet;
        }
    }

    /// Reads every sensor and every extra once, shown or not, and renders the latest readings.
    pub fn sample(&mut self) -> OverlayFrame {
        let now = self.clock.now();
        let (sensors, snapshot) = (&mut self.sensors, &mut self.snapshot);
        let outcome = update(
            snapshot,
            Reading::Fps,
            &mut self.outcomes.fps,
            sensors.fps.as_mut(),
            now,
        );
        if let Some(extras) = extras_after(outcome, sensors.fps.as_ref()) {
            set_extra(snapshot, Reading::WorstFrameMs, extras.worst_frame_ms, now);
        }
        update(
            snapshot,
            Reading::CpuLoad,
            &mut self.outcomes.cpu_load,
            sensors.cpu_load.as_mut(),
            now,
        );
        update(
            snapshot,
            Reading::CpuTemp,
            &mut self.outcomes.cpu_temp,
            sensors.cpu_temp.as_mut(),
            now,
        );
        let outcome = update(
            snapshot,
            Reading::GpuLoad,
            &mut self.outcomes.gpu_load,
            sensors.gpu_load.as_mut(),
            now,
        );
        if let Some(extras) = extras_after(outcome, sensors.gpu_load.as_ref()) {
            set_extra(snapshot, Reading::GpuVideoLoad, extras.gpu_video_load, now);
        }
        let outcome = update(
            snapshot,
            Reading::GpuTemp,
            &mut self.outcomes.gpu_temp,
            sensors.gpu_temp.as_mut(),
            now,
        );
        if let Some(extras) = extras_after(outcome, sensors.gpu_temp.as_ref()) {
            set_extra(snapshot, Reading::GpuFanRpm, extras.gpu_fan_rpm, now);
            set_extra(snapshot, Reading::GpuMemoryMhz, extras.gpu_memory_mhz, now);
        }
        let outcome = update(
            snapshot,
            Reading::MemoryLoad,
            &mut self.outcomes.memory_load,
            sensors.memory_load.as_mut(),
            now,
        );
        if let Some(extras) = extras_after(outcome, sensors.memory_load.as_ref()) {
            set_extra(snapshot, Reading::MemoryUsedGb, extras.memory_used_gb, now);
        }
        let outcome = update(
            snapshot,
            Reading::MemoryTemp,
            &mut self.outcomes.memory_temp,
            sensors.memory_temp.as_mut(),
            now,
        );
        if let Some(extras) = extras_after(outcome, sensors.memory_temp.as_ref()) {
            snapshot.set_memory_sticks(extras.stick_celsius.map(|celsius| Sticks::new(celsius, now)));
        }
        self.render_at(now)
    }

    /// Renders the latest readings in the current layout without reading any sensor, as a preview of new settings
    /// needs: reading again at once would cost the locks and the hardware calls, and give load and FPS too short a span.
    pub fn render(&self) -> OverlayFrame {
        self.render_at(self.clock.now())
    }

    fn render_at(&self, now: Timestamp) -> OverlayFrame {
        OverlayFrame {
            lines: self.layout.render(&self.snapshot, now),
        }
    }

    /// Every reading as it last stood: the seven sensors, then the extras whether or not a line shows them. Reads
    /// no hardware.
    pub fn report(&self) -> Vec<ReadingReport> {
        let (sensors, outcomes) = (&self.sensors, &self.outcomes);
        let sensor = |reading, outcome: &Outcome, sensor: &dyn Sensor| ReadingReport {
            reading,
            outcome: outcome.text(),
            details: sensor.details(),
        };
        let mut report = vec![
            sensor("FPS", &outcomes.fps, sensors.fps.as_ref()),
            sensor("CPU load", &outcomes.cpu_load, sensors.cpu_load.as_ref()),
            sensor("CPU temperature", &outcomes.cpu_temp, sensors.cpu_temp.as_ref()),
            sensor("GPU load", &outcomes.gpu_load, sensors.gpu_load.as_ref()),
            sensor("GPU temperature", &outcomes.gpu_temp, sensors.gpu_temp.as_ref()),
            sensor("Memory load", &outcomes.memory_load, sensors.memory_load.as_ref()),
            sensor(
                "Memory temperature",
                &outcomes.memory_temp,
                sensors.memory_temp.as_ref(),
            ),
        ];
        report.extend(self.extras_report());
        report
    }

    fn extras_report(&self) -> [ReadingReport; 6] {
        let (snapshot, now, window) = (
            &self.snapshot,
            self.clock.now(),
            self.layout.interval().saturating_mul(3),
        );
        let number = |name, reading| {
            let value = snapshot
                .get(reading)
                .filter(|s| now.duration_since(s.at()) <= window)
                .map(Sample::value);
            extra(name, value.map(|value| format!("{value:.1}")))
        };
        let sticks = snapshot
            .memory_sticks()
            .filter(|s| now.duration_since(s.at()) <= window && !s.celsius().is_empty())
            .map(|s| {
                s.celsius()
                    .iter()
                    .map(|c| format!("{c:.1}"))
                    .collect::<Vec<_>>()
                    .join("/")
            });
        [
            number("Worst frame (ms)", Reading::WorstFrameMs),
            number("GPU fan (rpm)", Reading::GpuFanRpm),
            number("GPU VRAM clock (MHz)", Reading::GpuMemoryMhz),
            number("GPU video load", Reading::GpuVideoLoad),
            number("Memory used (GB)", Reading::MemoryUsedGb),
            extra("Memory sticks (°C)", sticks),
        ]
    }

    pub fn interval(&self) -> Duration {
        self.layout.interval().unsigned_abs()
    }
}

fn layout_for(settings: &Settings) -> Layout {
    let layout = layout_of(settings);
    let interval = clamp_interval(layout.interval());
    layout.with_interval(interval)
}

/// `Unavailable` clears the reading; a failed or non-finite read keeps the previous sample until it is stale.
fn update(
    snapshot: &mut Snapshot,
    slot: Reading,
    said: &mut Outcome,
    sensor: &mut dyn Sensor,
    now: Timestamp,
) -> ReadEffect {
    let reading = log_name(slot);
    match sensor.read() {
        Ok(value) if value.is_finite() => {
            remember(said, Outcome::Value(value), reading);
            snapshot.set(slot, Some(Sample::new(value, now)));
            ReadEffect::Fresh
        }
        Ok(value) => {
            remember(
                said,
                Outcome::Failed(String::from("the reading was not a finite number")),
                reading,
            );
            tracing::debug!(?value, reading, "non-finite reading, keeping the previous sample");
            ReadEffect::Kept
        }
        Err(ReadError::Unavailable(reason)) => {
            remember(said, Outcome::Unavailable(reason), reading);
            snapshot.set(slot, None);
            ReadEffect::Cleared
        }
        Err(e @ ReadError::Failed(_)) => {
            remember(said, Outcome::Failed(failure_text(&e)), reading);
            tracing::debug!(error = ?e, reading, "read failed, keeping the previous sample");
            ReadEffect::Kept
        }
    }
}

/// What a log line calls a reading.
const fn log_name(reading: Reading) -> &'static str {
    match reading {
        Reading::Fps => "fps",
        Reading::WorstFrameMs => "worst_frame_ms",
        Reading::CpuLoad => "cpu_load",
        Reading::CpuTemp => "cpu_temp",
        Reading::GpuLoad => "gpu_load",
        Reading::GpuTemp => "gpu_temp",
        Reading::GpuFanRpm => "gpu_fan_rpm",
        Reading::GpuMemoryMhz => "gpu_memory_mhz",
        Reading::GpuVideoLoad => "gpu_video_load",
        Reading::MemoryLoad => "memory_load",
        Reading::MemoryUsedGb => "memory_used_gb",
        Reading::MemoryTemp => "memory_temp",
    }
}

/// The error and each cause under it on one line, which is how a report reads best.
fn failure_text(error: &ReadError) -> String {
    let mut texts = Vec::new();
    let mut cause = error.source();
    while let Some(next) = cause {
        texts.push(next.to_string());
        cause = next.source();
    }
    if texts.is_empty() {
        texts.push(error.to_string());
    }
    texts.join(": ")
}

/// The extras to apply after a read: the sensor's own after an `Ok`, none at all after `Unavailable`, and `None`
/// (keep what is there until stale) after a failure.
fn extras_after(outcome: ReadEffect, sensor: &dyn Sensor) -> Option<Extras> {
    match outcome {
        ReadEffect::Fresh => Some(sensor.extras()),
        ReadEffect::Cleared => Some(Extras::default()),
        ReadEffect::Kept => None,
    }
}

fn extra(reading: &'static str, text: Option<String>) -> ReadingReport {
    ReadingReport {
        reading,
        outcome: text.unwrap_or_else(|| String::from("not reported")),
        details: None,
    }
}

fn set_extra(snapshot: &mut Snapshot, slot: Reading, value: Option<f64>, now: Timestamp) {
    let sample = value.filter(|v| v.is_finite()).map(|value| Sample::new(value, now));
    snapshot.set(slot, sample);
}

#[cfg(test)]
mod tests;
