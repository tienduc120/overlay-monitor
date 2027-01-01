use alloc::vec::Vec;

use jiff::Timestamp;

/// One measured number and when it was taken.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sample {
    pub(crate) value: f64,
    pub(crate) at: Timestamp,
}

impl Sample {
    #[must_use]
    pub const fn new(value: f64, at: Timestamp) -> Self {
        Self { value, at }
    }

    #[must_use]
    pub const fn value(self) -> f64 {
        self.value
    }

    #[must_use]
    pub const fn at(self) -> Timestamp {
        self.at
    }
}

/// The temperature of each memory stick, in address order, read together.
#[derive(Clone, Debug, PartialEq)]
pub struct Sticks {
    pub(crate) celsius: Vec<f64>,
    pub(crate) at: Timestamp,
}

impl Sticks {
    #[must_use]
    pub const fn new(celsius: Vec<f64>, at: Timestamp) -> Self {
        Self { celsius, at }
    }

    #[must_use]
    pub fn celsius(&self) -> &[f64] {
        &self.celsius
    }

    #[must_use]
    pub const fn at(&self) -> Timestamp {
        self.at
    }
}

/// Names one number of a [`Snapshot`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reading {
    Fps,
    WorstFrameMs,
    CpuLoad,
    CpuTemp,
    GpuLoad,
    GpuTemp,
    GpuFanRpm,
    GpuMemoryMhz,
    GpuVideoLoad,
    MemoryLoad,
    MemoryUsedGb,
    MemoryTemp,
}

/// The latest sample of every reading; `None` until a sensor has produced one. Frame time is `1000 / fps`, so it has
/// no slot of its own.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Snapshot {
    pub(crate) fps: Option<Sample>,
    pub(crate) worst_frame_ms: Option<Sample>,
    pub(crate) cpu_load: Option<Sample>,
    pub(crate) cpu_temp: Option<Sample>,
    pub(crate) gpu_load: Option<Sample>,
    pub(crate) gpu_temp: Option<Sample>,
    pub(crate) gpu_fan_rpm: Option<Sample>,
    pub(crate) gpu_memory_mhz: Option<Sample>,
    pub(crate) gpu_video_load: Option<Sample>,
    pub(crate) memory_load: Option<Sample>,
    pub(crate) memory_used_gb: Option<Sample>,
    pub(crate) memory_temp: Option<Sample>,
    pub(crate) memory_sticks: Option<Sticks>,
}

impl Snapshot {
    /// The latest sample of `reading`.
    #[must_use]
    pub const fn get(&self, reading: Reading) -> Option<Sample> {
        match reading {
            Reading::Fps => self.fps,
            Reading::WorstFrameMs => self.worst_frame_ms,
            Reading::CpuLoad => self.cpu_load,
            Reading::CpuTemp => self.cpu_temp,
            Reading::GpuLoad => self.gpu_load,
            Reading::GpuTemp => self.gpu_temp,
            Reading::GpuFanRpm => self.gpu_fan_rpm,
            Reading::GpuMemoryMhz => self.gpu_memory_mhz,
            Reading::GpuVideoLoad => self.gpu_video_load,
            Reading::MemoryLoad => self.memory_load,
            Reading::MemoryUsedGb => self.memory_used_gb,
            Reading::MemoryTemp => self.memory_temp,
        }
    }

    /// Replaces the sample of `reading`; `None` clears it.
    pub const fn set(&mut self, reading: Reading, sample: Option<Sample>) {
        let slot = match reading {
            Reading::Fps => &mut self.fps,
            Reading::WorstFrameMs => &mut self.worst_frame_ms,
            Reading::CpuLoad => &mut self.cpu_load,
            Reading::CpuTemp => &mut self.cpu_temp,
            Reading::GpuLoad => &mut self.gpu_load,
            Reading::GpuTemp => &mut self.gpu_temp,
            Reading::GpuFanRpm => &mut self.gpu_fan_rpm,
            Reading::GpuMemoryMhz => &mut self.gpu_memory_mhz,
            Reading::GpuVideoLoad => &mut self.gpu_video_load,
            Reading::MemoryLoad => &mut self.memory_load,
            Reading::MemoryUsedGb => &mut self.memory_used_gb,
            Reading::MemoryTemp => &mut self.memory_temp,
        };
        *slot = sample;
    }

    #[must_use]
    pub const fn memory_sticks(&self) -> Option<&Sticks> {
        self.memory_sticks.as_ref()
    }

    /// Replaces the temperatures of the sticks; `None` clears them.
    pub fn set_memory_sticks(&mut self, sticks: Option<Sticks>) {
        self.memory_sticks = sticks;
    }
}

#[cfg(test)]
mod tests;
