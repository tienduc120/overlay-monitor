use jiff::Timestamp;

use super::{Reading, Sample, Snapshot};

#[test]
fn every_reading_has_a_place_of_its_own() {
    let sample = |value| Some(Sample::new(value, Timestamp::UNIX_EPOCH));
    let full = Snapshot {
        fps: sample(1.0),
        worst_frame_ms: sample(2.0),
        cpu_load: sample(3.0),
        cpu_temp: sample(4.0),
        gpu_load: sample(5.0),
        gpu_temp: sample(6.0),
        gpu_fan_rpm: sample(7.0),
        gpu_memory_mhz: sample(8.0),
        gpu_video_load: sample(9.0),
        memory_load: sample(10.0),
        memory_used_gb: sample(11.0),
        memory_temp: sample(12.0),
        memory_sticks: None,
    };
    let mut filled = Snapshot::default();

    for (reading, value) in [
        (Reading::Fps, 1.0),
        (Reading::WorstFrameMs, 2.0),
        (Reading::CpuLoad, 3.0),
        (Reading::CpuTemp, 4.0),
        (Reading::GpuLoad, 5.0),
        (Reading::GpuTemp, 6.0),
        (Reading::GpuFanRpm, 7.0),
        (Reading::GpuMemoryMhz, 8.0),
        (Reading::GpuVideoLoad, 9.0),
        (Reading::MemoryLoad, 10.0),
        (Reading::MemoryUsedGb, 11.0),
        (Reading::MemoryTemp, 12.0),
    ] {
        filled.set(reading, sample(value));
        assert_eq!(full.get(reading), sample(value), "{reading:?}");
    }

    assert_eq!(filled, full);
}
