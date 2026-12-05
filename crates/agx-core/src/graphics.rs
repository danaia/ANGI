//! Read-only graphics diagnostics from the kernel and NVIDIA's Tegra DVFS interfaces.
use serde::Serialize;
use std::{fs, path::Path};

#[derive(Debug, Serialize)]
pub struct DrmDevice {
    pub node: String,
    pub driver: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct DisplayConnector {
    pub connector: String,
    pub status: String,
    pub enabled: Option<bool>,
    pub edid_present: bool,
    pub advertised_modes: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct TegraGpu {
    pub frequency_hz: Option<u64>,
    pub load_percent: Option<f64>,
    pub emc_frequency_hz: Option<u64>,
}

#[derive(Debug, Serialize)]
pub struct GraphicsStatus {
    pub devices: Vec<DrmDevice>,
    pub displays: Vec<DisplayConnector>,
    pub tegra234: Option<TegraGpu>,
}

pub fn graphics_status() -> GraphicsStatus {
    collect(Path::new("/sys"))
}

fn text(path: &Path) -> Option<String> {
    let contents = fs::read_to_string(path).ok()?;
    let value = contents.trim();
    (!value.is_empty()).then(|| value.to_owned())
}

fn value(path: &Path) -> Option<u64> {
    text(path)?.parse().ok()
}

fn numbered(name: &str, prefix: &str) -> bool {
    name.strip_prefix(prefix)
        .is_some_and(|suffix| !suffix.is_empty() && suffix.bytes().all(|b| b.is_ascii_digit()))
}

fn collect(sys: &Path) -> GraphicsStatus {
    let mut devices = Vec::new();
    let mut displays = Vec::new();
    if let Ok(entries) = fs::read_dir(sys.join("class/drm")) {
        for entry in entries.flatten() {
            let file_name = entry.file_name();
            let Some(name) = file_name.to_str() else {
                continue;
            };
            let path = entry.path();
            if numbered(name, "card") || numbered(name, "renderD") {
                let driver = fs::read_link(path.join("device/driver"))
                    .ok()
                    .and_then(|link| Some(link.file_name()?.to_string_lossy().into_owned()));
                devices.push(DrmDevice {
                    node: name.into(),
                    driver,
                });
            } else if name
                .split_once('-')
                .is_some_and(|(card, _)| numbered(card, "card"))
                && let Some(status) = text(&path.join("status"))
            {
                displays.push(DisplayConnector {
                    connector: name.into(),
                    status,
                    enabled: match text(&path.join("enabled")).as_deref() {
                        Some("enabled") => Some(true),
                        Some("disabled") => Some(false),
                        _ => None,
                    },
                    edid_present: fs::read(path.join("edid")).is_ok_and(|edid| {
                        edid.len() >= 128 && edid.starts_with(&[0, 255, 255, 255, 255, 255, 255, 0])
                    }),
                    advertised_modes: text(&path.join("modes"))
                        .map(|modes| modes.lines().map(str::to_owned).collect())
                        .unwrap_or_default(),
                });
            }
        }
    }
    devices.sort_unstable_by(|a, b| a.node.cmp(&b.node));
    displays.sort_unstable_by(|a, b| a.connector.cmp(&b.connector));
    GraphicsStatus {
        devices,
        displays,
        tegra234: tegra234(sys),
    }
}

fn tegra234(sys: &Path) -> Option<TegraGpu> {
    let compat = fs::read(sys.join("firmware/devicetree/base/compatible")).ok()?;
    if !compat
        .split(|&byte| byte == 0)
        .any(|id| id == b"nvidia,tegra234")
    {
        return None;
    }

    // Match the Tegra GPU devfreq device regardless of the platform-bus path.
    let devfreq = sys.join("class/devfreq");
    let gpu = ["17000000.gpu", "17000000.ga10b"]
        .into_iter()
        .find_map(|name| {
            let path = devfreq.join(name);
            path.exists().then_some(path)
        });
    let frequency_hz = gpu.as_ref().and_then(|path| value(&path.join("cur_freq")));
    let load = gpu
        .and_then(|path| value(&path.join("device/load")))
        .or_else(|| value(&sys.join("devices/platform/17000000.gpu/load")));
    Some(TegraGpu {
        frequency_hz,
        // NVIDIA publishes nvgpu's average busy time in per mille.
        load_percent: load
            .filter(|&load| load <= 1000)
            .map(|load| load as f64 / 10.0),
        emc_frequency_hz: value(&sys.join("kernel/debug/bpmp/debug/clk/emc/rate")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_any_card_number_and_only_reads_tegra_counters_on_tegra234() {
        let time = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap();
        let root = std::env::temp_dir().join(format!(
            "agx-graphics-{}-{}",
            std::process::id(),
            time.as_nanos()
        ));
        fs::create_dir(&root).unwrap();
        let write = |name: &str, bytes: &[u8]| {
            let file = root.join(name);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, bytes).unwrap();
        };
        write("class/drm/card7-DP-1/status", b"connected\n");
        write("class/drm/card7-DP-1/modes", b"1920x1080\n");
        write("class/drm/card7-DP-1/enabled", b"enabled\n");
        write("class/devfreq/17000000.gpu/cur_freq", b"306000000\n");
        write("class/devfreq/17000000.gpu/device/load", b"467\n");
        assert!(collect(&root).tegra234.is_none());
        write(
            "firmware/devicetree/base/compatible",
            b"nvidia,p3768-0000\0nvidia,tegra234\0",
        );
        let status = collect(&root);
        assert_eq!(status.displays[0].connector, "card7-DP-1");
        assert_eq!(status.displays[0].advertised_modes, ["1920x1080"]);
        let gpu = status.tegra234.unwrap();
        assert_eq!(gpu.frequency_hz, Some(306_000_000));
        assert_eq!(gpu.load_percent, Some(46.7));
        assert_eq!(gpu.emc_frequency_hz, None);
        fs::remove_dir_all(root).unwrap();
    }
}
