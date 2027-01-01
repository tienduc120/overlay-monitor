//! Sensor adapters: the Windows and hardware readings behind the application's [`monitor_application::Sensor`] port.

mod cpu_load;
mod frame_rate;
mod gpu;
mod intel;
mod log_file;
mod memory_load;
mod memory_type;
mod pawn_support;
mod ryzen;
mod settings_file;
mod spd5118;
mod startup_task;
mod system_info;
mod unavailable;

pub use cpu_load::CpuLoad;
pub use frame_rate::{FrameCounter, FrameRate, PRESENT_PROVIDERS, frames_per_second, is_present};
pub use gpu::{AdapterSensors, GpuLoad, GpuTemperature, adapter_for, engine_load_percent, pick_adapter};
pub use intel::{IntelTemperature, package_celsius};
pub use log_file::RollingFile;
pub use memory_load::MemoryLoad;
pub use memory_type::{memory_kind, memory_text, memory_types};
pub use pawn_support::{OLDEST_PAWNIO, PawnIoProbe, classify, cpu_temperature, pawnio_status, reopening};
pub use ryzen::RyzenTemperature;
pub use settings_file::{TomlSettingsStore, settings_path};
pub use spd5118::Ddr5Temperature;
pub use startup_task::{
    FROM_TASK_ARG, SET_TASK_ARG, SchtasksStartup, USER_ARG, UnknownTask, parse_task_arg, task_arg, task_xml,
    utf16_with_bom,
};
pub use system_info::{WindowsSystemInfo, windows_name};
pub use unavailable::{UnavailableSensor, or_unavailable};
