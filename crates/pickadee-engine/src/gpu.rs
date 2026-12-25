//! Graphics adapters (spec §8.6). The engine runs on the NVIDIA card, not the Intel one that
//! drives the display. DirectML numbers adapters in DXGI enumeration order, so the index here is
//! the DirectML device id.

use serde::{Deserialize, Serialize};

pub const NVIDIA: u32 = 0x10DE;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Adapter {
    /// DXGI enumeration index = DirectML device id.
    pub index: u32,
    pub name: String,
    pub vendor: u32,
    pub software: bool,
    pub memory_mb: u64,
}

impl Adapter {
    pub fn is_nvidia(&self) -> bool {
        self.vendor == NVIDIA
    }
}

/// The adapter to run on: the NVIDIA card first, otherwise the hardware adapter with the most
/// dedicated memory; never a software renderer.
pub fn pick(adapters: &[Adapter]) -> Option<&Adapter> {
    adapters.iter().filter(|a| !a.software).max_by_key(|a| (a.is_nvidia(), a.memory_mb))
}

/// This computer's adapters, in DXGI order. Empty if DXGI can't be reached.
#[cfg(windows)]
pub fn adapters() -> Vec<Adapter> {
    use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, IDXGIFactory1};
    // SAFETY: plain COM calls; every returned interface is owned and released by `windows`.
    let Ok(factory) = (unsafe { CreateDXGIFactory1::<IDXGIFactory1>() }) else { return Vec::new() };
    let mut out = Vec::new();
    for index in 0u32.. {
        let Ok(adapter) = (unsafe { factory.EnumAdapters1(index) }) else { break };
        let Ok(desc) = (unsafe { adapter.GetDesc1() }) else { continue };
        let len = desc.Description.iter().position(|&c| c == 0).unwrap_or(desc.Description.len());
        out.push(Adapter {
            index,
            name: String::from_utf16_lossy(&desc.Description[..len]),
            vendor: desc.VendorId,
            software: desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0,
            memory_mb: desc.DedicatedVideoMemory as u64 / (1024 * 1024),
        });
    }
    out
}

#[cfg(not(windows))]
pub fn adapters() -> Vec<Adapter> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a(index: u32, name: &str, vendor: u32, software: bool, memory_mb: u64) -> Adapter {
        Adapter { index, name: name.into(), vendor, software, memory_mb }
    }

    #[test]
    fn picks_the_nvidia_card_over_the_display_one() {
        let list = vec![
            a(0, "Intel(R) UHD Graphics 630", 0x8086, false, 128),
            a(1, "NVIDIA GeForce GTX 1050 Ti with Max-Q Design", NVIDIA, false, 4004),
            a(2, "Microsoft Basic Render Driver", 0x1414, true, 0),
        ];
        assert_eq!(pick(&list).map(|a| a.index), Some(1));
        assert_eq!(pick(&list[..1]).map(|a| a.index), Some(0), "no NVIDIA card: the other hardware adapter");
        assert_eq!(pick(&list[2..]), None, "never the software renderer");
    }

    #[test]
    fn lists_this_pcs_adapters() {
        let list = adapters();
        println!("{list:#?}");
        assert!(!list.is_empty(), "DXGI found no adapter");
    }
}
