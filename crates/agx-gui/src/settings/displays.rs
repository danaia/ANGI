//! Single physical display settings. Use only timings reported by the connected driver.
use crate::{AppWindow, DisplaySettings};
use slint::{ComponentHandle, ModelRc, SharedString};
use std::{
    cell::RefCell, fs, io, path::PathBuf, process::Command, rc::Rc, sync::Mutex, time::Duration,
};

mod live;

#[derive(Clone, Debug, PartialEq)]
struct Mode {
    width: u16,
    height: u16,
    hz: u16,
}
impl Mode {
    fn parse(line: &str) -> Option<Self> {
        let mut fields = line.split_whitespace();
        fields.next()?.strip_prefix('#')?.parse::<usize>().ok()?;
        let (w, h) = fields.next()?.split_once('x')?;
        let (width, height) = (w.parse().ok()?, h.parse().ok()?);
        let hz = fields.next()?.parse::<f32>().ok()?.round() as u16;
        (width > 0 && height > 0 && hz > 0).then_some(Self { width, height, hz })
    }
    fn key(&self) -> String {
        format!("{}x{}@{}", self.width, self.height, self.hz)
    }
    fn label(&self) -> String {
        format!("{} × {} · {} Hz", self.width, self.height, self.hz)
    }
    fn size(&self) -> (u16, u16) {
        (self.width, self.height)
    }
}

/// The usual name of a screen shape, such as 16:10.
fn shape((width, height): (u16, u16)) -> String {
    let ratio = f32::from(width) / f32::from(height);
    [
        ("16:9", 16. / 9.),
        ("16:10", 1.6),
        ("4:3", 4. / 3.),
        ("5:4", 1.25),
        ("3:2", 1.5),
        ("21:9", 64. / 27.),
    ]
    .iter()
    .find(|(_, r)| (ratio / r - 1.).abs() < 0.02)
    .map_or_else(|| format!("{ratio:.2}:1"), |(name, _)| (*name).into())
}

struct Display {
    output: String,
    id: String,
    name: String,
    modes: Vec<Mode>,
    active: Option<Mode>,
    /// The panel's own size, from the monitor's first detailed timing.
    native: Option<(u16, u16)>,
}

fn native_size(edid: &[u8]) -> Option<(u16, u16)> {
    let d = edid.get(54..72)?;
    let wide = |low: u8, high: u8| u16::from(low) | (u16::from(high & 0xf0) << 4);
    (d[0] != 0 || d[1] != 0).then(|| (wide(d[2], d[4]), wide(d[5], d[7])))
}

fn timings(report: &str) -> Option<(Vec<Mode>, Option<Mode>)> {
    let (connectors, crtcs) = report.split_once("CRTCs:")?;
    let mut modes = vec![];
    for mode in connectors.lines().filter_map(Mode::parse) {
        // The desktop selects whole Hz, so 59.94 and 60 share one choice.
        if !modes.contains(&mode) {
            modes.push(mode);
        }
    }
    let active = crtcs.lines().find_map(Mode::parse);
    (!modes.is_empty()).then_some((modes, active))
}

fn detect() -> Option<Display> {
    let mut connected = fs::read_dir("/sys/class/drm")
        .ok()?
        .flatten()
        .filter(|entry| {
            fs::read_to_string(entry.path().join("status")).is_ok_and(|s| s.trim() == "connected")
        });
    let path = connected.next()?.path();
    if connected.next().is_some() {
        return None;
    }
    let (card, output) = path.file_name()?.to_str()?.split_once('-')?;
    let edid = fs::read(path.join("edid")).ok()?;
    if edid.len() < 128 || !edid.starts_with(&[0, 255, 255, 255, 255, 255, 255, 0]) {
        return None;
    }
    let id = edid[8..18]
        .iter()
        .chain([&edid[127]])
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    let name = edid[54..126]
        .chunks_exact(18)
        .find(|d| d.starts_with(&[0, 0, 0, 0xfc, 0]))
        .and_then(|d| std::str::from_utf8(&d[5..]).ok())
        .map(|s| s.trim().to_owned())
        .unwrap_or_else(|| "Monitor".into());
    let report = Command::new("/usr/bin/modetest")
        .args([
            "-M",
            "nvidia-drm",
            "-D",
            &format!("/dev/dri/{card}"),
            "-c",
            "-p",
        ])
        .output()
        .ok()?;
    if !report.status.success() {
        return None;
    }
    let (modes, active) = timings(std::str::from_utf8(&report.stdout).ok()?)?;
    Some(Display {
        output: output.into(),
        id,
        name,
        modes,
        active,
        native: native_size(&edid),
    })
}

impl Display {
    /// Each resolution once, largest first.
    fn sizes(&self) -> Vec<(u16, u16)> {
        let mut sizes: Vec<_> = self.modes.iter().map(Mode::size).collect();
        sizes.sort_by_key(|&(w, h)| std::cmp::Reverse((u32::from(w) * u32::from(h), w)));
        sizes.dedup();
        sizes
    }
    /// Refresh rates for one resolution, fastest first.
    fn rates(&self, size: (u16, u16)) -> Vec<u16> {
        let mut rates: Vec<_> = self
            .modes
            .iter()
            .filter(|m| m.size() == size)
            .map(|m| m.hz)
            .collect();
        rates.sort_unstable_by(|a, b| b.cmp(a));
        rates
    }
    /// The panel's own resolution at its fastest available rate.
    fn recommended(&self) -> Option<String> {
        let size = self.native?;
        let hz = *self.rates(size).first()?;
        Some(
            Mode {
                width: size.0,
                height: size.1,
                hz,
            }
            .key(),
        )
    }
    fn preferred(&self) -> Option<String> {
        self.saved().or_else(|| self.recommended())
    }
    fn chosen(&self, view: &DisplaySettings) -> Option<Mode> {
        let size = *self.sizes().get(view.get_selected() as usize)?;
        let hz = *self.rates(size).get(view.get_selected_rate() as usize)?;
        Some(Mode {
            width: size.0,
            height: size.1,
            hz,
        })
    }
    fn path(&self) -> Option<PathBuf> {
        super::config_file(&format!("display-{}.conf", self.id))
    }
    fn supported(&self, value: &str) -> bool {
        self.modes.iter().any(|m| m.key() == value)
    }
    fn saved(&self) -> Option<String> {
        let value = fs::read_to_string(self.path()?).ok()?;
        self.supported(&value).then_some(value)
    }
    fn save(&self, value: &str) -> io::Result<()> {
        if !self.supported(value) {
            return Err(io::Error::other("Display mode unavailable"));
        }
        let path = self
            .path()
            .ok_or_else(|| io::Error::other("Account unavailable"))?;
        super::write_private(&path, value)
    }
}

// A trial survives only one exec. The saved preference stays untouched until confirmation.
const TRIAL: &str = "ANGI_DISPLAY_TRIAL";
static NEXT: Mutex<Option<String>> = Mutex::new(None);
pub(crate) fn refresh(command: &mut Command) {
    command.env_remove(TRIAL);
    if let Ok(trial) = std::env::var(TRIAL) {
        command.env_remove("SLINT_DRM_MODE");
        if let Some(display) = detect() {
            if let Some((id, previous)) = trial.split_once('/') {
                if id.starts_with(&format!("{}:", display.id)) && display.supported(previous) {
                    command.env("SLINT_DRM_MODE", previous);
                }
            }
        }
    }
    if let Some(value) = NEXT.lock().unwrap().take() {
        command.env(TRIAL, value);
    }
}

pub(crate) fn initialize() {
    if unsafe { libc::geteuid() } == 0 {
        return;
    }
    let Some(display) = detect() else { return };
    let trial = std::env::var(TRIAL)
        .ok()
        .filter(|s| s.starts_with(&format!("{}:", display.id)));
    let mode = trial
        .as_deref()
        .and_then(|s| s.split_once('/'))
        .and_then(|(s, _)| s.split_once(':'))
        .map(|(_, m)| m.to_owned())
        .filter(|m| display.supported(m))
        .or_else(|| display.saved());
    // Called before the renderer starts, on the single-threaded startup path.
    if let Some(mode) = mode {
        unsafe {
            std::env::set_var("SLINT_DRM_MODE", mode);
        }
    }
}

pub(crate) fn weston_output() {
    if let Some(display) = detect() {
        if let Some(mode) = display.preferred() {
            println!("[output]\nname={}\nmode={mode}", display.output);
        }
    }
}

fn load(ui: &AppWindow, display: Option<&Display>) {
    let view = ui.global::<DisplaySettings>();
    view.set_modes(ModelRc::default());
    view.set_rates(ModelRc::default());
    view.set_selected(0);
    view.set_selected_rate(0);
    view.set_current("".into());
    view.set_status("".into());
    let Some(display) = display else {
        view.set_monitor("No supported display detected".into());
        view.set_status("Connect one monitor and select Detect display.".into());
        return;
    };
    view.set_monitor(format!("{} · {}", display.name, display.output).into());
    if let Some(active) = &display.active {
        view.set_current(format!("Current · {}", active.label()).into());
    }
    let sizes = display.sizes();
    let shown = display
        .active
        .clone()
        .or_else(|| {
            display
                .modes
                .iter()
                .find(|m| Some(m.key()) == display.preferred())
                .cloned()
        })
        .unwrap_or_else(|| display.modes[0].clone());
    let labels: Vec<SharedString> = sizes
        .iter()
        .map(|&size| {
            let native = if Some(size) == display.native {
                " · Native"
            } else {
                ""
            };
            format!("{} × {} · {}{native}", size.0, size.1, shape(size)).into()
        })
        .collect();
    view.set_modes(ModelRc::from(labels.as_slice()));
    view.set_selected(
        sizes
            .iter()
            .position(|&s| s == shown.size())
            .unwrap_or_default() as i32,
    );
    show_rates(&view, display, shown.hz);
    if display.modes.len() == 1 {
        view.set_status(
            "Only one mode reported. Check the cable and monitor power, then detect again.".into(),
        );
    }
}

/// Offers the rates of the chosen resolution, keeping `hz` when it is available.
fn show_rates(view: &DisplaySettings, display: &Display, hz: u16) {
    let Some(&size) = display.sizes().get(view.get_selected() as usize) else {
        return;
    };
    let rates = display.rates(size);
    let labels: Vec<SharedString> = rates.iter().map(|hz| format!("{hz} Hz").into()).collect();
    view.set_rates(ModelRc::from(labels.as_slice()));
    view.set_selected_rate(rates.iter().position(|&r| r == hz).unwrap_or_default() as i32);
    let stretched = display
        .native
        .is_some_and(|native| shape(native) != shape(size));
    view.set_status(
        if stretched {
            "This shape does not match the monitor, so the picture may look stretched."
        } else {
            ""
        }
        .into(),
    );
}

pub(super) fn install(ui: &AppWindow) {
    let view = ui.global::<DisplaySettings>();
    let native = std::env::var("SLINT_BACKEND").is_ok_and(|s| s.starts_with("linuxkms-"));
    let live = live::request_path();
    view.set_native(native);
    view.set_live(live.is_some());
    let state = Rc::new(RefCell::new(None::<Display>));
    let (weak, scan) = (ui.as_weak(), state.clone());
    view.on_scan(move || {
        let Some(ui) = weak.upgrade() else { return };
        let current = detect();
        load(&ui, current.as_ref());
        scan.replace(current);
    });
    let (weak, sizes) = (ui.as_weak(), state.clone());
    view.on_resolution_chosen(move || {
        let Some(ui) = weak.upgrade() else { return };
        if let Some(display) = sizes.borrow().as_ref() {
            show_rates(&ui.global::<DisplaySettings>(), display, u16::MAX);
        }
    });
    if let Some(path) = live {
        live::install(ui, path, state);
        return;
    }
    let weak = ui.as_weak();
    view.on_apply(move || {
        let Some(ui) = weak.upgrade() else { return };
        let view = ui.global::<DisplaySettings>();
        let previous = state.borrow();
        let Some(display) = previous.as_ref() else {
            return;
        };
        let Some(mode) = display.chosen(&view) else {
            return;
        };
        if !detect().is_some_and(|d| d.id == display.id && d.modes.contains(&mode)) {
            view.set_status("The display changed. Select Detect display.".into());
            return;
        }
        if native && Some(&mode) != display.active.as_ref() {
            if super::flush().is_err() {
                view.set_status("Could not save desktop settings.".into());
                return;
            }
            *NEXT.lock().unwrap() = Some(format!(
                "{}:{}/{}",
                display.id,
                mode.key(),
                display.active.as_ref().map(Mode::key).unwrap_or_default()
            ));
            crate::session_refresh::request();
        } else if display.save(&mode.key()).is_err() {
            view.set_status("Could not save this resolution.".into());
        } else {
            view.set_status(
                if native {
                    "Saved for this monitor."
                } else {
                    "Saved for your next sign-in."
                }
                .into(),
            );
        }
    });
    let Ok(trial) = std::env::var(TRIAL) else {
        return;
    };
    if !native {
        return;
    }
    let timer = Rc::new(slint::Timer::default());
    let weak = ui.as_weak();
    let clock = timer.clone();
    view.on_confirm(move |keep| {
        let Some(ui) = weak.upgrade() else { return };
        let view = ui.global::<DisplaySettings>();
        if view.get_seconds() == 0 {
            return;
        }
        let saved = keep
            && detect().is_some_and(|d| {
                d.active.as_ref().is_some_and(|active| {
                    trial.starts_with(&format!("{}:{}/", d.id, active.key()))
                        && d.save(&active.key()).is_ok()
                })
            });
        clock.stop();
        view.set_seconds(0);
        if !saved {
            crate::session_refresh::request();
        }
    });
    view.set_seconds(20);
    let weak = ui.as_weak();
    timer.start(
        slint::TimerMode::Repeated,
        Duration::from_secs(1),
        move || {
            if let Some(ui) = weak.upgrade() {
                let view = ui.global::<DisplaySettings>();
                let left = view.get_seconds();
                if left <= 1 {
                    view.invoke_confirm(false);
                } else {
                    view.set_seconds(left - 1);
                }
            }
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    const REPORT: &str = "Connectors:
  #0 3840x2160 29.97 3840
  #1 2560x1600 60.00 2560
  #2 2560x1600 30.00 2560
  #3 1920x1080 60.00 1920
  #4 1920x1080 59.94 1920
  #5 1280x800 59.81 1280
CRTCs:
61 97 (0,0) (2560x1600)
  #0 2560x1600 60.00 2560
  #0  nan 0 0";

    #[test]
    fn modes_keep_distinct_rates_and_use_the_active_crtc() {
        let (modes, active) = timings(REPORT).unwrap();
        assert_eq!(modes.len(), 5);
        assert_eq!(active.unwrap().key(), "2560x1600@60");
        assert_eq!(modes[2].key(), "2560x1600@30");
        assert_eq!(modes[4].key(), "1280x800@60");
        assert!(timings("Connectors:\nCRTCs:\n#0 nan").is_none());
        assert!(timings("modetest unavailable").is_none());
    }

    #[test]
    fn the_panels_own_size_is_recommended_at_its_fastest_rate() {
        // The start of the SOTSU FlipAction 16's EDID. Its own 120 Hz timing is not offered here.
        let mut edid = vec![0; 128];
        edid[54..72].copy_from_slice(&[
            0xc0, 0xd8, 0x00, 0xa0, 0xa0, 0x40, 0x64, 0x60, 0x50, 0x20, 0x36, 0, 0x59, 0xd7, 0x10,
            0, 0, 0x1a,
        ]);
        assert_eq!(native_size(&edid), Some((2560, 1600)));
        assert_eq!(native_size(&[0; 128]), None);
        let (modes, active) = timings(REPORT).unwrap();
        let mut display = Display {
            id: "x".into(),
            output: "DP-1".into(),
            name: "x".into(),
            modes,
            active,
            native: native_size(&edid),
        };
        assert_eq!(display.recommended().unwrap(), "2560x1600@60");
        assert_eq!(display.sizes()[..2], [(3840, 2160), (2560, 1600)]);
        assert_eq!(display.rates((2560, 1600)), [60, 30]);
        display.native = Some((5120, 2880));
        assert_eq!(display.recommended(), None);
        assert_eq!(shape((1680, 1050)), "16:10");
        assert_eq!(shape((1280, 1024)), "5:4");
    }

    #[test]
    fn settings_show_current_mode_in_both_themes() {
        use slint::{
            Model, PhysicalSize,
            platform::{
                Platform, PlatformError, WindowAdapter,
                software_renderer::{MinimalSoftwareWindow, RepaintBufferType},
            },
        };
        struct Headless(Rc<MinimalSoftwareWindow>);
        impl Platform for Headless {
            fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
                Ok(self.0.clone())
            }
        }
        let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        slint::platform::set_platform(Box::new(Headless(window.clone()))).unwrap();
        let ui = AppWindow::new().unwrap();
        ui.show().unwrap();
        let mut app = crate::App::new();
        ui.set_wins(ModelRc::from(app.view.windows.clone()));
        app.run(&ui, crate::keymap::Cmd::Open(crate::wm::Kind::Settings));
        app.run(&ui, crate::keymap::Cmd::Maximize);
        ui.global::<crate::MouseSettings>().set_page(9);
        let (modes, active) = timings(REPORT).unwrap();
        let display = Display {
            id: "test-panel".into(),
            output: "DP-1".into(),
            name: "FlipAaction16".into(),
            modes,
            active,
            native: Some((2560, 1600)),
        };
        let view = ui.global::<DisplaySettings>();
        view.set_live(true);
        load(&ui, Some(&display));
        assert_eq!(
            view.get_modes().row_data(1).unwrap(),
            "2560 × 1600 · 16:10 · Native"
        );
        assert_eq!(view.get_rates().row_count(), 2);
        assert_eq!(view.get_status(), "");
        view.set_selected(2);
        show_rates(&view, &display, u16::MAX);
        assert_eq!(display.chosen(&view).unwrap().key(), "1920x1080@60");
        assert!(view.get_status().contains("stretched"));
        load(&ui, Some(&display));
        assert_eq!(view.get_selected(), 1);
        assert_eq!(view.get_current(), "Current · 2560 × 1600 · 60 Hz");
        for width in [320, 620, 1280] {
            for dark in [false, true] {
                let height = 720;
                ui.window().set_size(PhysicalSize::new(width, height));
                app.resized(&ui, width as f32, height as f32);
                ui.global::<crate::Theme>().set_dark(dark);
                slint::platform::update_timers_and_animations();
                window.request_redraw();
                window.draw_if_needed(|renderer| {
                    let mut pixels = vec![slint::Rgb8Pixel::default(); (width * height) as usize];
                    renderer.render(&mut pixels, width as usize);
                    if let Some(folder) = std::env::var_os("ANGI_DISPLAY_SCREENSHOTS") {
                        let mut bytes = format!("P6\n{width} {height}\n255\n").into_bytes();
                        bytes.extend(pixels.into_iter().flat_map(|p| [p.r, p.g, p.b]));
                        fs::write(
                            PathBuf::from(folder).join(format!("monitor-{width}-{dark}.ppm")),
                            bytes,
                        )
                        .unwrap();
                    }
                });
            }
        }
        load(&ui, None);
        assert!(!view.get_status().is_empty());
        ui.hide().unwrap();
    }
}
