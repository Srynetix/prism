//! The temperatures: what the computer's sensors say (sysinfo's components: the SMC and the PMU on
//! macOS, `hwmon` on Linux), the hottest of each kind. Read without any right of the system's.

use sysinfo::Components;

use super::Temps;

/// What a sensor measures, by its label: `PMU tdie3`, `NAND CH0 temp`, `gas gauge battery` on a
/// Mac; `coretemp Package id 0`, `k10temp Tctl`, `nvme Composite`, `amdgpu edge` on Linux. None:
/// one of the others (the ambient light's, the Wi-Fi card's, the board's).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Cpu,
    Gpu,
    Storage,
    Battery,
}

fn kind(label: &str) -> Option<Kind> {
    let l = label.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| l.contains(w));
    if has(&["battery", "bat0", "bat1"]) {
        Some(Kind::Battery)
    } else if has(&["nand", "nvme", "ssd", "drivetemp"]) {
        Some(Kind::Storage)
    } else if has(&["gpu", "amdgpu", "radeon", "nouveau"]) {
        Some(Kind::Gpu)
    } else if has(&["tdie", "tctl", "coretemp", "k10temp", "zenpower", "package id", "cpu", "soc_thermal", "x86_pkg_temp"]) {
        Some(Kind::Cpu)
    } else {
        None
    }
}

/// The hottest of each kind among `(label, °C)`; a reading out of reason (0 or less, over 150) is
/// a sensor not answering.
pub fn hottest<'a>(readings: impl IntoIterator<Item = (&'a str, f32)>) -> Temps {
    let mut t = Temps::default();
    for (label, c) in readings {
        if !(c > 0.0 && c <= 150.0) {
            continue;
        }
        let slot = match kind(label) {
            Some(Kind::Cpu) => &mut t.cpu,
            Some(Kind::Gpu) => &mut t.gpu,
            Some(Kind::Storage) => &mut t.storage,
            Some(Kind::Battery) => &mut t.battery,
            None => continue,
        };
        *slot = Some(slot.map_or(c, |v: f32| v.max(c)));
    }
    t
}

/// The sensors, listed once; none on a computer whose sensors are not read.
pub fn sensors() -> Option<Components> {
    Components::new_with_refreshed_list().ok().filter(|c| !c.is_empty())
}

/// Their readings again (40 ms on a Mac: off the async threads).
pub fn read(c: &mut Components) -> Temps {
    c.refresh(false);
    hottest(c.iter().filter_map(|x| Some((x.label(), x.temperature()?))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_kind_keeps_its_hottest_sensor() {
        let t = hottest([("PMU tdie1", 59.4), ("PMU tdie6", 61.9), ("NAND CH0 temp", 44.0), ("gas gauge battery", 39.0), ("als-temp", 20.0), ("PMU tdie2", 0.0)]);
        assert_eq!(t, Temps { cpu: Some(61.9), gpu: None, storage: Some(44.0), battery: Some(39.0) });
        let t = hottest([("coretemp Package id 0", 72.0), ("coretemp Core 1", 70.0), ("nvme Composite", 41.0), ("amdgpu edge", 55.0), ("acpitz temp1", 27.8), ("iwlwifi_1 temp1", 40.0)]);
        assert_eq!(t, Temps { cpu: Some(72.0), gpu: Some(55.0), storage: Some(41.0), battery: None });
        assert_eq!(hottest([("k10temp Tctl", 300.0)]), Temps::default());
    }
}
