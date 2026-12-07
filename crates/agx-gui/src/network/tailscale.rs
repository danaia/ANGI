use crate::{keymap::Cmd, wm::Kind};
use serde_json::Value;
use std::process::Command;

pub(super) fn settings(action: &str) -> Result<Value, String> {
    let output = Command::new("/usr/bin/python3")
        .args(["-I", "/usr/libexec/agx-agent/tailnet.py", action])
        .output()
        .map_err(|_| "Tailscale settings are unavailable.".to_owned())?;
    let response: Value = serde_json::from_slice(&output.stdout)
        .map_err(|_| "Tailscale settings are unavailable.".to_owned())?;
    if let Some(error) = response["error"].as_str() {
        return Err(error.into());
    }
    Ok(response)
}

/// Report active Linux tunnel interfaces. Userspace Tailscale has its own status.
pub(super) fn vpn_activity() -> String {
    let interfaces = Command::new("/usr/bin/python3")
        .args(["-I", "/usr/libexec/agx-agent/network_vpn.py"])
        .output()
        .ok()
        .filter(|output| output.status.success())
        .and_then(|output| serde_json::from_slice::<Vec<String>>(&output.stdout).ok());
    match interfaces {
        None => "VPN activity is unavailable.".into(),
        Some(interfaces) if interfaces.is_empty() => {
            "No other active VPN interfaces detected.".into()
        }
        Some(interfaces) => interfaces.join(" · "),
    }
}

pub(super) fn install(
    ui: &crate::AppWindow,
    app: &std::rc::Rc<std::cell::RefCell<crate::App>>,
) -> slint::Timer {
    use crate::NetworkSettings;
    use slint::{ComponentHandle, Timer, TimerMode};
    use std::{
        cell::Cell,
        rc::Rc,
        sync::mpsc,
        time::{Duration, Instant},
    };

    let (sender, receiver) = mpsc::channel();
    let in_progress = Rc::new(Cell::new(false));
    let weak = ui.as_weak();
    let action_sender = sender.clone();
    let action_progress = in_progress.clone();
    ui.global::<NetworkSettings>()
        .on_tailscale_action(move |action| {
            let Some(ui) = weak.upgrade() else { return };
            if action_progress.replace(true) {
                return;
            }
            let page = ui.global::<NetworkSettings>();
            page.set_tailscale_busy(true);
            page.set_tailscale_status("Updating Tailscale…".into());
            let sender = action_sender.clone();
            let action = action.to_string();
            std::thread::spawn(move || {
                let _ = sender.send((settings(&action), vpn_activity()));
            });
        });

    let weak = ui.as_weak();
    let app = app.clone();
    let mut last_poll = None::<Instant>;
    let timer = Timer::default();
    timer.start(TimerMode::Repeated, Duration::from_millis(250), move || {
        let Some(ui) = weak.upgrade() else { return };
        let page = ui.global::<NetworkSettings>();
        while let Ok((response, vpn)) = receiver.try_recv() {
            in_progress.set(false);
            page.set_tailscale_busy(false);
            page.set_vpn_status(vpn.into());
            match response {
                Ok(response) => {
                    page.set_tailscale_state(
                        response["backend"].as_str().unwrap_or_default().into(),
                    );
                    page.set_tailscale_login(response["login"].as_bool().unwrap_or(false));
                    page.set_tailscale_pending(response["pending"].as_bool().unwrap_or(false) || response["url"].is_string());
                    page.set_tailscale_status(response["text"].as_str().unwrap_or_default().into());
                    if let Some(url) = response["url"]
                        .as_str()
                        .filter(|url| url.starts_with("https://login.tailscale.com/"))
                        && let Ok(mut app) = app.try_borrow_mut()
                    {
                        app.run(&ui, Cmd::Open(Kind::Web));
                        app.browser_open(&ui, url);
                    }
                }
                Err(error) => page.set_tailscale_status(error.into()),
            }
            last_poll = Some(Instant::now());
        }
        if page.get_active()
            && last_poll.is_none_or(|last| last.elapsed() >= Duration::from_secs(4))
            && !in_progress.replace(true)
        {
            let sender = sender.clone();
            std::thread::spawn(move || {
                let _ = sender.send((settings("status"), vpn_activity()));
            });
        }
    });
    timer
}
