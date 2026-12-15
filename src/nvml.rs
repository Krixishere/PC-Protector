//! Read-only NVML support. The driver owns the DLL and the device pointer.
//! Everything here lives on the sampling thread, including initialization and teardown.
//! ABI reference: https://docs.nvidia.com/deploy/nvml-api/
use crate::state::GpuSample;
use crate::winutil::wide;
use std::ffi::c_void;
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::{FreeLibrary, HMODULE};
use windows_sys::Win32::System::LibraryLoader::{
    GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32,
};

type Device = *mut c_void;
type Status = i32;
type Lifecycle = unsafe extern "C" fn() -> Status;
type Read = unsafe extern "C" fn(Device, *mut u32) -> Status;
type ReadSensor = unsafe extern "C" fn(Device, u32, *mut u32) -> Status;
type ByIndex = unsafe extern "C" fn(u32, *mut Device) -> Status;
type Name = unsafe extern "C" fn(Device, *mut u8, u32) -> Status;

#[repr(C)]
#[derive(Default)]
struct Utilization {
    gpu: u32,
    memory: u32,
}

#[repr(C)]
#[derive(Default)]
struct Memory {
    total: u64,
    free: u64,
    used: u64,
}

type Usage = unsafe extern "C" fn(Device, *mut Utilization) -> Status;
type Vram = unsafe extern "C" fn(Device, *mut Memory) -> Status;

struct Library(HMODULE);
impl Drop for Library {
    fn drop(&mut self) {
        unsafe {
            FreeLibrary(self.0);
        }
    }
}

pub struct Nvidia {
    _library: Library,
    shutdown: Lifecycle,
    by_index: ByIndex,
    name: Name,
    temp: Option<ReadSensor>,
    clock: Option<ReadSensor>,
    power: Option<Read>,
    limit: Option<Read>,
    usage: Option<Usage>,
    memory: Option<Vram>,
}

impl Nvidia {
    pub fn open() -> Option<Self> {
        // Resolve only the installed Windows driver. Never search the working directory.
        unsafe {
            let handle = LoadLibraryExW(
                wide("nvml.dll").as_ptr(),
                null_mut(),
                LOAD_LIBRARY_SEARCH_SYSTEM32,
            );
            if handle.is_null() {
                return None;
            }
            let library = Library(handle);
            macro_rules! function {
                ($name:literal,$abi:ty) => {{
                    GetProcAddress(handle, concat!($name, "\0").as_ptr()).map(|symbol| {
                        std::mem::transmute::<unsafe extern "system" fn() -> isize, $abi>(symbol)
                    })
                }};
            }
            let init = function!("nvmlInit_v2", Lifecycle)?;
            let shutdown = function!("nvmlShutdown", Lifecycle)?;
            let by_index = function!("nvmlDeviceGetHandleByIndex_v2", ByIndex)?;
            let name = function!("nvmlDeviceGetName", Name)?;
            if init() != 0 {
                return None;
            }
            Some(Self {
                _library: library,
                shutdown,
                by_index,
                name,
                temp: function!("nvmlDeviceGetTemperature", ReadSensor),
                clock: function!("nvmlDeviceGetClockInfo", ReadSensor),
                power: function!("nvmlDeviceGetPowerUsage", Read),
                limit: function!("nvmlDeviceGetPowerManagementLimit", Read),
                usage: function!("nvmlDeviceGetUtilizationRates", Usage),
                memory: function!("nvmlDeviceGetMemoryInfo", Vram),
            })
        }
    }

    pub fn sample(&self) -> Option<GpuSample> {
        unsafe {
            let mut device = null_mut();
            if (self.by_index)(0, &mut device) != 0 || device.is_null() {
                return None;
            }
            let mut name = [0u8; 128];
            if (self.name)(device, name.as_mut_ptr(), name.len() as u32) != 0 {
                return None;
            }
            let n = name.iter().position(|&b| b == 0).unwrap_or(name.len());
            let mut utilization = Utilization::default();
            let mut mem = Memory::default();
            let memory_ok = self.memory.is_some_and(|get| get(device, &mut mem) == 0);
            let power = |read: Option<Read>| {
                let mut mw = 0;
                (read?(device, &mut mw) == 0).then_some(mw as f32 / 1000.)
            };
            // Both the GPU temperature sensor and the graphics clock have index zero.
            let sensor = |read: Option<ReadSensor>| {
                let mut value = 0;
                (read?(device, 0, &mut value) == 0).then_some(value as f32)
            };
            Some(GpuSample {
                name: String::from_utf8_lossy(&name[..n]).into_owned(),
                temp_c: sensor(self.temp),
                clock_mhz: sensor(self.clock),
                power_w: power(self.power),
                power_limit_w: power(self.limit),
                util_pct: self
                    .usage
                    .is_some_and(|get| get(device, &mut utilization) == 0)
                    .then_some(utilization.gpu as f32),
                mem_used_mb: memory_ok.then_some(mem.used as f32 / 1_048_576.),
                mem_total_mb: memory_ok.then_some(mem.total as f32 / 1_048_576.),
            })
        }
    }
}

impl Drop for Nvidia {
    fn drop(&mut self) {
        unsafe {
            (self.shutdown)();
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    #[ignore = "requires an NVIDIA driver and supported GPU"]
    fn read_installed_gpu() {
        let driver = super::Nvidia::open().expect("NVML unavailable");
        let s = driver.sample().expect("No NVIDIA device");
        assert!(!s.name.is_empty());
        assert!(s.temp_c.is_some_and(|t| (0.0..=130.0).contains(&t)));
        assert!(s.power_w.is_some_and(|w| w >= 0.0));
        assert!(s.util_pct.is_some_and(|u| (0.0..=100.0).contains(&u)));
        assert!(s.mem_used_mb <= s.mem_total_mb);
        println!("NVML read a valid name, temperature, power and utilization.");
    }
}
