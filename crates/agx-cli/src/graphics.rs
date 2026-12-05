use agx_core::{DisplayConnector, graphics_status};
use clap::Subcommand;

#[derive(Subcommand)]
pub(crate) enum Action {
    /// Show DRM devices, connectors and available Tegra GPU counters
    Status,
    /// List display connectors and their advertised modes
    Displays,
}

pub(crate) fn run(action: Option<Action>, json: bool) -> Result<(), serde_json::Error> {
    let status = graphics_status();
    match (action.unwrap_or(Action::Status), json) {
        (Action::Status, true) => println!("{}", serde_json::to_string(&status)?),
        (Action::Displays, true) => println!("{}", serde_json::to_string(&status.displays)?),
        (Action::Status, false) => {
            for device in status.devices {
                println!(
                    "{}  {}",
                    device.node,
                    device.driver.as_deref().unwrap_or("Unknown driver")
                );
            }
            if let Some(gpu) = status.tegra234 {
                println!("NVIDIA Tegra T234");
                if let Some(hz) = gpu.frequency_hz {
                    println!("GPU frequency  {:.1} MHz", hz as f64 / 1_000_000.0);
                }
                if let Some(load) = gpu.load_percent {
                    println!("GPU load  {load:.1}%");
                }
                if let Some(hz) = gpu.emc_frequency_hz {
                    println!(
                        "Memory controller frequency  {:.1} MHz",
                        hz as f64 / 1_000_000.0
                    );
                }
            }
            print_displays(&status.displays);
        }
        (Action::Displays, false) => print_displays(&status.displays),
    }
    Ok(())
}

fn print_displays(displays: &[DisplayConnector]) {
    if displays.is_empty() {
        println!("No DRM display connectors found.");
    }
    for display in displays {
        println!("{}  {}", display.connector, display.status);
        if !display.advertised_modes.is_empty() {
            println!(
                "  Advertised modes  {}",
                display.advertised_modes.join(", ")
            );
        }
    }
}
