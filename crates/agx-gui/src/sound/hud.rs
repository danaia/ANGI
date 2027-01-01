use super::OutputVolume;
use crate::{AppWindow, VolumeHud};
use slint::ComponentHandle;
use std::time::{Duration, Instant};

const HOLD: Duration = Duration::from_millis(1600);

#[derive(Default)]
pub(super) struct Hud {
    until: Option<Instant>,
    state_file: std::sync::OnceLock<Option<std::path::PathBuf>>,
    #[cfg(feature = "wayland")]
    native: Option<crate::VolumeHudWindow>,
}

impl Hud {
    fn global<'a>(&'a self, ui: &'a AppWindow) -> VolumeHud<'a> {
        #[cfg(feature = "wayland")]
        if let Some(native) = &self.native {
            return native.global::<VolumeHud>();
        }
        ui.global::<VolumeHud>()
    }

    pub(super) fn update(&mut self, ui: &AppWindow) {
        if self.until.is_some_and(|until| Instant::now() >= until) {
            self.global(ui).set_volume_visible(false);
            self.until = None;
        }

        #[cfg(feature = "wayland")]
        {
            if self.native.is_none() && ui.global::<VolumeHud>().get_native_available() {
                ui.global::<VolumeHud>().set_native_available(false);
                match crate::VolumeHudWindow::new().and_then(|native| {
                    native.show()?;
                    crate::graphics::wayland_workspaces::pass_pointer_through(&native);
                    Ok(native)
                }) {
                    Ok(native) => {
                        ui.global::<VolumeHud>().set_volume_visible(false);
                        ui.global::<VolumeHud>().set_dictation(Default::default());
                        self.native = Some(native);
                    }
                    Err(error) => eprintln!("agx-gui: volume overlay: {error}"),
                }
            }
            if let Some(native) = &self.native {
                native.global::<crate::Theme>().set_dark(ui.global::<crate::Theme>().get_dark());
            }
        }
        // Voxtype publishes its state in the same runtime directory as the
        // physical desktop. Other sessions must not display this microphone.
        let path = self.state_file.get_or_init(|| {
            std::env::var_os("XDG_RUNTIME_DIR")
                .map(|dir| std::path::PathBuf::from(dir).join("voxtype/state"))
        });
        if let Some(path) = path {
            let state = std::fs::read_to_string(path).unwrap_or_default();
            let phase = dictation_phase(&state);
            let hud = self.global(ui);
            if hud.get_dictation() != phase {
                hud.set_dictation(phase.into());
            }
        }
    }

    pub(super) fn show(&mut self, ui: &AppWindow, level: OutputVolume) {
        let hud = self.global(ui);
        hud.set_percent(level.percent.clamp(0, 100));
        hud.set_muted(level.muted);
        hud.set_volume_visible(true);
        self.until = Some(Instant::now() + HOLD);
    }
}

fn dictation_phase(state: &str) -> &str {
    match state.trim() {
        phase @ ("recording" | "transcribing") => phase,
        _ => "",
    }
}
