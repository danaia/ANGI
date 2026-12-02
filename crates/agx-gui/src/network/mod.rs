mod tailscale;
pub(crate) mod wifi;

use crate::{App, AppWindow, NetworkSettings, WifiChoice};
use agx_net::{AccessPoint, Request, Status};
use slint::{ComponentHandle, Model, ModelRc, SharedString, Timer, TimerMode, VecModel};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};
use zeroize::Zeroizing;

pub(super) fn install(ui: &AppWindow, app: &Rc<RefCell<App>>) -> (Timer, Timer) {
    let page = ui.global::<NetworkSettings>();
    let weak = ui.as_weak();
    page.on_scan(move |country| {
        if let Some(ui) = weak.upgrade() {
            run_wifi(&ui, "Scanning for Wi-Fi networks…", move || {
                wifi::scan(country.as_str()).map(|rows| WifiUpdate {
                    message: if rows.is_empty() {
                        "No nearby networks found."
                    } else {
                        "Choose a nearby network."
                    }
                    .into(),
                    rows: Some(rows),
                })
            });
        }
    });
    let weak = ui.as_weak();
    page.on_connect(move |country, index, ssid, security, password, hidden| {
        let Some(ui) = weak.upgrade() else { return };
        let (ssid_hex, security) = if hidden {
            (agx_net::hex(ssid.as_bytes()), wifi::security(security))
        } else {
            let Some(point) = ui
                .global::<NetworkSettings>()
                .get_choices()
                .row_data(index as usize)
            else {
                return;
            };
            (point.id.to_string(), wifi::security(point.security))
        };
        let request = Request::Connect {
            ssid_hex: ssid_hex.clone(),
            security,
            password: Zeroizing::new(password.to_string()),
            hidden,
        };
        run_wifi(&ui, "Connecting to Wi-Fi…", move || {
            wifi::connect(country.to_string(), ssid_hex, request)
                .map(|name| WifiUpdate::message(format!("Connected to {name}.")))
        });
    });
    let weak = ui.as_weak();
    page.on_use_saved(move |id| {
        if let Some(ui) = weak.upgrade() {
            run_wifi(&ui, "Switching Wi-Fi networks…", move || {
                wifi::call(&Request::SelectSaved { id })
                    .map(|reply| WifiUpdate::message(reply.message))
            });
        }
    });
    let weak = ui.as_weak();
    page.on_disconnect_wifi(move || {
        if let Some(ui) = weak.upgrade() {
            run_wifi(&ui, "Disconnecting Wi-Fi…", || {
                wifi::call(&Request::Disconnect).map(|reply| WifiUpdate::message(reply.message))
            });
        }
    });

    let weak = ui.as_weak();
    let checked_country = Cell::new(false);
    let checking = Rc::new(Cell::new(false));
    let (sender, receiver) = std::sync::mpsc::channel();
    let timer = Timer::default();
    timer.start(TimerMode::Repeated, Duration::from_secs(2), move || {
        let Some(ui) = weak.upgrade() else { return };
        let page = ui.global::<NetworkSettings>();
        while let Ok(status) = receiver.try_recv() {
            checking.set(false);
            if !page.get_wifi_busy() {
                checked_country.set(show_wifi(&page, status, checked_country.get()));
            }
        }
        if page.get_active() && !page.get_wifi_busy() && !checking.replace(true) {
            let sender = sender.clone();
            std::thread::spawn(move || {
                let _ = sender.send(wifi::call(&Request::Status).map(|result| result.status));
            });
        }
    });
    (timer, tailscale::install(ui, app))
}

struct WifiUpdate {
    message: String,
    rows: Option<Vec<AccessPoint>>,
}

impl WifiUpdate {
    fn message(message: String) -> Self {
        Self {
            message,
            rows: None,
        }
    }
}

fn run_wifi(
    ui: &AppWindow,
    status: &str,
    action: impl FnOnce() -> Result<WifiUpdate, String> + Send + 'static,
) {
    let page = ui.global::<NetworkSettings>();
    if page.get_wifi_busy() {
        return;
    }
    page.set_wifi_busy(true);
    page.set_wifi_message(status.into());
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        let result = action();
        let status = wifi::call(&Request::Status).map(|reply| reply.status);
        let _ = weak.upgrade_in_event_loop(move |ui| {
            let page = ui.global::<NetworkSettings>();
            page.set_wifi_busy(false);
            show_wifi(&page, status, true);
            match result {
                Ok(update) => {
                    if let Some(rows) = update.rows {
                        page.set_nearby(model(rows.iter().map(|row| {
                            SharedString::from(format!(
                                "{} · {} · {} dBm",
                                row.ssid,
                                row.security.label(),
                                row.signal_dbm
                            ))
                        })));
                        page.set_choices(model(rows.into_iter().map(|row| WifiChoice {
                            id: row.ssid_hex.into(),
                            security: wifi::security_index(row.security),
                            signal_dbm: row.signal_dbm,
                        })));
                    }
                    page.set_wifi_message(update.message.into());
                }
                Err(error) => page.set_wifi_message(error.into()),
            }
        });
    });
}

fn show_wifi(page: &NetworkSettings, status: Result<Status, String>, country_set: bool) -> bool {
    let Ok(status) = status else {
        page.set_wifi_available(false);
        page.set_wifi_connected(false);
        page.set_wifi_status("Wi-Fi service is unavailable.".into());
        return country_set;
    };
    page.set_wifi_available(status.interface_present);
    let connected = status.phase == "Connected";
    page.set_wifi_connected(connected);
    let text = if !status.interface_present {
        "No Wi-Fi adapter detected.".to_owned()
    } else if let Some(ssid) = status.ssid.as_ref().filter(|_| connected) {
        format!("Connected to {ssid}")
    } else {
        status.error.unwrap_or(status.message)
    };
    page.set_wifi_status(text.into());
    let names: Vec<SharedString> = status
        .saved
        .iter()
        .map(|row| {
            if row.current {
                format!("{} · Connected", row.ssid).into()
            } else {
                row.ssid.as_str().into()
            }
        })
        .collect();
    let ids = status.saved.iter().map(|row| row.id);
    if !page.get_saved().iter().eq(names.iter().cloned())
        || !page.get_saved_ids().iter().eq(ids.clone())
    {
        page.set_saved(model(names.into_iter()));
        page.set_saved_ids(model(ids));
    }
    if !country_set {
        page.set_country(status.country.into());
    }
    true
}

fn model<T: Clone + 'static>(rows: impl Iterator<Item = T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(rows.collect::<Vec<_>>()))
}
