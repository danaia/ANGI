//! Change the mode inside a running Full Desktop session. Apps stay open.
//!
//! `angi-display.c` in the compositor watches the request file. Nothing is saved until the
//! person keeps the change, so signing in again always returns to a mode that worked.
use super::{Display, detect, load};
use crate::{AppWindow, DisplaySettings};
use slint::{ComponentHandle, Timer, TimerMode};
use std::{cell::RefCell, fs, io, path::PathBuf, rc::Rc, time::Duration};

const TRIAL_SECONDS: i32 = 20;

pub(super) fn request_path() -> Option<PathBuf> {
    std::env::var_os("AGX_WAYLAND_DISPLAY_REQUEST")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
}

fn request(path: &std::path::Path, output: &str, mode: &str) -> io::Result<()> {
    super::super::write_private(path, &format!("{output} {mode}\n"))
}

struct Trial {
    display: String,
    output: String,
    mode: String,
    previous: String,
}

pub(super) fn install(ui: &AppWindow, path: PathBuf, state: Rc<RefCell<Option<Display>>>) {
    let view = ui.global::<DisplaySettings>();
    let trial = Rc::new(RefCell::new(None::<Trial>));
    let clock = Rc::new(Timer::default());

    let (weak, file, current, countdown) =
        (ui.as_weak(), path.clone(), trial.clone(), clock.clone());
    view.on_apply(move || {
        let Some(ui) = weak.upgrade() else { return };
        let view = ui.global::<DisplaySettings>();
        let (Some(display), Some(mode)) = (
            detect(),
            state.borrow().as_ref().and_then(|d| d.chosen(&view)),
        ) else {
            return view.set_status("The display changed. Select Detect display.".into());
        };
        let same = state.borrow().as_ref().is_some_and(|d| d.id == display.id);
        if !same || !display.supported(&mode.key()) {
            return view.set_status("The display changed. Select Detect display.".into());
        }
        if display.active.as_ref() == Some(&mode) {
            let saved = display.save(&mode.key()).is_ok();
            return view.set_status(
                if saved {
                    "Saved for this monitor."
                } else {
                    "Could not save these settings."
                }
                .into(),
            );
        }
        let Some(previous) = display.active.as_ref().map(|m| m.key()) else {
            return view
                .set_status("Could not read the current setting, so nothing was changed.".into());
        };
        if request(&file, &display.output, &mode.key()).is_err() {
            return view.set_status("Could not change the display.".into());
        }
        current.replace(Some(Trial {
            display: display.id,
            output: display.output,
            mode: mode.key(),
            previous,
        }));
        view.set_seconds(TRIAL_SECONDS);
        let weak = ui.as_weak();
        countdown.start(TimerMode::Repeated, Duration::from_secs(1), move || {
            let Some(ui) = weak.upgrade() else { return };
            let view = ui.global::<DisplaySettings>();
            match view.get_seconds() {
                ..=1 => view.invoke_confirm(false),
                left => view.set_seconds(left - 1),
            }
        });
    });

    let (weak, file, current) = (ui.as_weak(), path.clone(), trial.clone());
    view.on_confirm(move |keep| {
        let Some(ui) = weak.upgrade() else { return };
        let Some(trial) = current.take() else { return };
        clock.stop();
        let view = ui.global::<DisplaySettings>();
        view.set_seconds(0);
        let display = detect().filter(|d| d.id == trial.display);
        let running = display
            .as_ref()
            .is_some_and(|d| d.active.as_ref().is_some_and(|m| m.key() == trial.mode));
        let kept = keep
            && running
            && display
                .as_ref()
                .is_some_and(|d| d.save(&trial.mode).is_ok());
        if !kept {
            let _ = request(&file, &trial.output, &trial.previous);
        }
        // Give the compositor time to act before reading the mode back.
        let weak = ui.as_weak();
        Timer::single_shot(Duration::from_millis(900), move || {
            let Some(ui) = weak.upgrade() else { return };
            ui.global::<DisplaySettings>().invoke_scan();
            ui.global::<DisplaySettings>().set_status(
                match (kept, keep) {
                    (true, _) => "Saved for this monitor.",
                    (_, true) => {
                        "The monitor did not accept this setting. The previous one is back."
                    }
                    _ => "The previous setting is back.",
                }
                .into(),
            );
        });
    });
    watch_for_another_monitor(ui, path, trial);
}

/// The EDID of each connected output: cheap to read, and different for another monitor.
fn connected() -> Vec<Vec<u8>> {
    let Ok(entries) = fs::read_dir("/sys/class/drm") else {
        return vec![];
    };
    entries
        .flatten()
        .filter(|e| {
            fs::read_to_string(e.path().join("status")).is_ok_and(|s| s.trim() == "connected")
        })
        .filter_map(|e| fs::read(e.path().join("edid")).ok())
        .filter(|edid| !edid.is_empty())
        .collect()
}

/// A monitor plugged in during the session gets its saved mode, or else its own resolution.
fn watch_for_another_monitor(ui: &AppWindow, path: PathBuf, trial: Rc<RefCell<Option<Trial>>>) {
    let (weak, seen, settling) = (ui.as_weak(), RefCell::new(connected()), RefCell::new(false));
    let timer = Rc::new(Timer::default());
    let alive = timer.clone();
    timer.start(TimerMode::Repeated, Duration::from_secs(3), move || {
        let _ = &alive; // The timer lives as long as the desktop.
        let now = connected();
        if *seen.borrow() != now {
            // Act on the next tick, once the compositor has enabled the output.
            seen.replace(now);
            settling.replace(true);
            return;
        }
        if !settling.replace(false) || trial.borrow().is_some() {
            return;
        }
        let (Some(ui), Some(display)) = (weak.upgrade(), detect()) else {
            return;
        };
        if let Some(mode) = display.preferred() {
            if display.active.as_ref().is_none_or(|m| m.key() != mode) {
                let _ = request(&path, &display.output, &mode);
            }
        }
        load(&ui, Some(&display));
    });
}
