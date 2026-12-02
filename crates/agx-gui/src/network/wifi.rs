//! Run the system Wi-Fi service's asynchronous scan and connect operations.
use agx_net::{AccessPoint, Reply, Request, Security, Status};
use std::{
    thread,
    time::{Duration, Instant},
};

/// ISO 3166-1 choices for setting the Wi-Fi regulatory domain.
pub(crate) fn countries() -> Vec<(&'static str, &'static str)> {
    let mut countries: Vec<_> = include_str!("iso3166.tab")
        .lines()
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| line.split_once('\t'))
        .collect();
    countries.sort_unstable_by_key(|(code, name)| (*code != "US", *name));
    countries
}

pub(crate) fn security(index: i32) -> Security {
    match index {
        0 => Security::Open,
        1 => Security::Wpa2,
        2 => Security::Wpa3,
        3 => Security::Owe,
        _ => Security::Unsupported,
    }
}

pub(crate) fn security_index(security: Security) -> i32 {
    match security {
        Security::Open => 0,
        Security::Wpa2 => 1,
        Security::Wpa3 => 2,
        Security::Owe => 3,
        Security::Unsupported => -1,
    }
}

pub(super) fn call(request: &Request) -> Result<Reply, String> {
    let reply = agx_net::request(request).map_err(|error| error.to_string())?;
    if reply.ok {
        Ok(reply)
    } else {
        Err(reply.message)
    }
}

fn wait(
    timeout: Duration,
    ready: impl Fn(&Status) -> bool,
    timeout_message: &str,
) -> Result<Status, String> {
    let deadline = Instant::now() + timeout;
    loop {
        let status = call(&Request::Status)?.status;
        if ready(&status) {
            return Ok(status);
        }
        if Instant::now() >= deadline {
            return Err(timeout_message.into());
        }
        thread::sleep(Duration::from_millis(350));
    }
}

/// The greeter can become visible before the wireless control socket exists.
pub(crate) fn first_boot_scan(country: &str) -> Result<Vec<AccessPoint>, String> {
    let status = call(&Request::Status)?.status;
    if !status.interface_present
        || status.busy
        || status.scanning
        || matches!(status.phase.as_str(), "Starting" | "Unavailable")
    {
        return Ok(Vec::new());
    }
    if status.country == country {
        scan_nearby()
    } else {
        scan(country)
    }
}

pub(crate) fn scan(country: &str) -> Result<Vec<AccessPoint>, String> {
    call(&Request::Country {
        country: country.trim().into(),
    })?;
    scan_nearby()
}

fn scan_nearby() -> Result<Vec<AccessPoint>, String> {
    call(&Request::Scan)?;
    let status = wait(
        Duration::from_secs(20),
        |status| !status.scanning,
        "Wi-Fi scan timed out. Try again.",
    )?;
    Ok(ranked_networks(status.access_points))
}

fn ranked_networks(mut rows: Vec<AccessPoint>) -> Vec<AccessPoint> {
    rows.retain(|row| row.security != Security::Unsupported);
    rows.sort_by(|a, b| b.signal_dbm.cmp(&a.signal_dbm));
    let mut unique = Vec::<AccessPoint>::new();
    for row in rows {
        if !unique
            .iter()
            .any(|point| point.ssid_hex == row.ssid_hex && point.security == row.security)
        {
            unique.push(row);
        }
    }
    unique
}

pub(crate) fn connect(
    country: String,
    ssid_hex: String,
    request: Request,
) -> Result<String, String> {
    call(&Request::Country {
        country: country.trim().into(),
    })?;
    call(&request)?;
    drop(request);
    let status = wait(
        Duration::from_secs(65),
        |status| {
            status.error.is_some()
                || (status.phase == "Connected"
                    && status
                        .saved
                        .iter()
                        .any(|row| row.current && row.ssid_hex == ssid_hex))
        },
        "This computer did not obtain a Wi-Fi address. Check the network settings and try again.",
    )?;
    if let Some(error) = status.error {
        Err(error)
    } else {
        Ok(status.ssid.unwrap_or_else(|| "Wi-Fi".into()))
    }
}

pub(crate) fn reconnect() -> Option<String> {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        if let Ok(reply) = call(&Request::Status) {
            if reply.status.phase == "Connected" {
                return reply.status.ssid;
            }
            if reply.status.saved.is_empty() {
                return None;
            }
        }
        if Instant::now() >= deadline {
            return None;
        }
        thread::sleep(Duration::from_millis(350));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strongest_compatible_radio_wins_and_removes_duplicate_hotspots() {
        let point = |ssid: &str, signal_dbm, security| AccessPoint {
            ssid: ssid.into(),
            ssid_hex: agx_net::hex(ssid.as_bytes()),
            bssid: String::new(),
            frequency: 2412,
            signal_dbm,
            security,
        };
        let ranked = ranked_networks(vec![
            point("Home", -80, Security::Wpa2),
            point("Guest", -63, Security::Open),
            point("Unsupported", -31, Security::Unsupported),
            point("Home", -49, Security::Wpa2),
        ]);
        assert_eq!(ranked.len(), 2);
        assert_eq!((ranked[0].ssid.as_str(), ranked[0].signal_dbm), ("Home", -49));
        assert_eq!((ranked[1].ssid.as_str(), ranked[1].signal_dbm), ("Guest", -63));
    }
}
