//! The battery: its charge, whether it charges, and the time left (to empty or to full). macOS:
//! `pmset -g batt`; Linux: `/sys/class/power_supply`. None on a computer without one.

use super::{Battery, Charge};

#[cfg(target_os = "macos")]
pub async fn read() -> Option<Battery> {
    let out = crate::platform::command("/usr/bin/pmset").args(["-g", "batt"]).output().await.ok()?;
    parse_pmset(&String::from_utf8_lossy(&out.stdout))
}

#[cfg(not(target_os = "macos"))]
pub async fn read() -> Option<Battery> {
    tokio::task::spawn_blocking(|| sys_class(std::path::Path::new("/sys/class/power_supply"))).await.ok().flatten()
}

/// `Now drawing from 'Battery Power'` then ` -InternalBattery-0 (id=…)\t93%; discharging; 4:33
/// remaining present: true`; `(no estimate)` while macOS works it out, `0:00 remaining` once charged.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn parse_pmset(text: &str) -> Option<Battery> {
    let plugged = text.lines().next().is_some_and(|l| l.contains("'AC Power'"));
    let line = text.lines().find(|l| l.contains("InternalBattery"))?;
    let (_, rest) = line.split_once('\t')?;
    let mut parts = rest.split(';').map(str::trim);
    let percent: f32 = parts.next()?.trim_end_matches('%').parse().ok()?;
    let state = parts.next().unwrap_or_default();
    let charge = match state {
        "discharging" => Charge::Discharging,
        "charging" | "finishing charge" => Charge::Charging,
        "charged" => Charge::Full,
        // `AC attached`: plugged in, held below full (optimised charging).
        _ if plugged => Charge::Held,
        _ => Charge::Discharging,
    };
    let minutes = parts.next().and_then(|r| {
        let (h, m) = r.split_whitespace().next()?.split_once(':')?;
        Some(h.parse::<u32>().ok()? * 60 + m.parse::<u32>().ok()?)
    });
    let minutes = minutes.filter(|m| *m > 0 && matches!(charge, Charge::Discharging | Charge::Charging));
    Some(Battery { percent, charge, minutes, plugged })
}

/// The first battery of the computer's own (`scope` not `Device`: a mouse's is not), its
/// `capacity` and `status`, the time from `energy_*`/`power_now` (or `charge_*`/`current_now`);
/// plugged when a `Mains` supply is online.
#[cfg_attr(target_os = "macos", allow(dead_code))]
fn sys_class(root: &std::path::Path) -> Option<Battery> {
    let read = |dir: &std::path::Path, f: &str| std::fs::read_to_string(dir.join(f)).ok().map(|s| s.trim().to_string());
    let num = |dir: &std::path::Path, f: &str| read(dir, f).and_then(|s| s.parse::<f64>().ok());
    let mut dirs: Vec<_> = std::fs::read_dir(root).ok()?.flatten().map(|e| e.path()).collect();
    dirs.sort();
    let plugged = dirs.iter().any(|d| read(d, "type").as_deref() == Some("Mains") && read(d, "online").as_deref() == Some("1"));
    let dir = dirs.iter().find(|d| read(d, "type").as_deref() == Some("Battery") && read(d, "scope").as_deref() != Some("Device"))?;
    let percent = num(dir, "capacity")? as f32;
    let charge = match read(dir, "status").as_deref() {
        Some("Charging") => Charge::Charging,
        Some("Full") => Charge::Full,
        Some("Not charging") => Charge::Held,
        _ if plugged => Charge::Held,
        _ => Charge::Discharging,
    };
    let (now, full, rate) = match (num(dir, "energy_now"), num(dir, "energy_full"), num(dir, "power_now")) {
        (Some(n), Some(f), Some(r)) => (n, f, r),
        _ => (num(dir, "charge_now").unwrap_or(0.0), num(dir, "charge_full").unwrap_or(0.0), num(dir, "current_now").unwrap_or(0.0)),
    };
    let hours = match charge {
        Charge::Discharging if rate > 0.0 => Some(now / rate),
        Charge::Charging if rate > 0.0 && full > now => Some((full - now) / rate),
        _ => None,
    };
    let minutes = hours.map(|h| (h * 60.0).round() as u32).filter(|m| *m > 0 && *m < 48 * 60);
    Some(Battery { percent, charge, minutes, plugged })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_pmset() {
        let b = parse_pmset("Now drawing from 'Battery Power'\n -InternalBattery-0 (id=23920739)\t93%; discharging; 4:33 remaining present: true\n").unwrap();
        assert_eq!(b, Battery { percent: 93.0, charge: Charge::Discharging, minutes: Some(273), plugged: false });
        let b = parse_pmset("Now drawing from 'AC Power'\n -InternalBattery-0 (id=1)\t41%; charging; (no estimate) present: true\n").unwrap();
        assert_eq!(b, Battery { percent: 41.0, charge: Charge::Charging, minutes: None, plugged: true });
        let b = parse_pmset("Now drawing from 'AC Power'\n -InternalBattery-0 (id=1)\t80%; AC attached; not charging present: true\n").unwrap();
        assert_eq!((b.charge, b.minutes), (Charge::Held, None));
        let b = parse_pmset("Now drawing from 'AC Power'\n -InternalBattery-0 (id=1)\t100%; charged; 0:00 remaining present: true\n").unwrap();
        assert_eq!((b.charge, b.minutes), (Charge::Full, None));
        assert_eq!(parse_pmset("Now drawing from 'AC Power'\n"), None, "a desktop Mac");
    }

    #[test]
    fn reads_sys_class() {
        let root = std::env::temp_dir().join(format!("prism-battery-{}", std::process::id()));
        let put = |name: &str, files: &[(&str, &str)]| {
            let d = root.join(name);
            std::fs::create_dir_all(&d).unwrap();
            for (f, v) in files {
                std::fs::write(d.join(f), format!("{v}\n")).unwrap();
            }
        };
        put("AC", &[("type", "Mains"), ("online", "0")]);
        put("hidpp_battery_0", &[("type", "Battery"), ("scope", "Device"), ("capacity", "12"), ("status", "Discharging")]);
        put("BAT0", &[("type", "Battery"), ("capacity", "57"), ("status", "Discharging"), ("energy_now", "30000000"), ("energy_full", "52000000"), ("power_now", "10000000")]);
        assert_eq!(sys_class(&root), Some(Battery { percent: 57.0, charge: Charge::Discharging, minutes: Some(180), plugged: false }));
        put("AC", &[("online", "1")]);
        put("BAT0", &[("status", "Charging"), ("power_now", "22000000")]);
        assert_eq!(sys_class(&root), Some(Battery { percent: 57.0, charge: Charge::Charging, minutes: Some(60), plugged: true }));
        std::fs::remove_dir_all(&root).ok();
    }
}
