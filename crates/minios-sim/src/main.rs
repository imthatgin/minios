mod bmp;
mod device;
mod script;

#[cfg(feature = "window")]
mod window;

use std::path::PathBuf;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--headless") {
        let out_dir = match args.iter().position(|a| a == "--out-dir") {
            Some(i) if i + 1 < args.len() => PathBuf::from(&args[i + 1]),
            _ => PathBuf::from("/tmp/opencode/minios-sim"),
        };
        let summary = if args.iter().any(|a| a == "rust") {
            script::boot_tap_wake(&out_dir)
        } else if args.iter().any(|a| a == "lua") {
            script::boot_tap_wake_lua(&out_dir)
        } else {
            script::boot_shell(&out_dir)
        };
        for path in &summary.snapshots {
            println!("snapshot: {}", path.display());
        }
        println!("refreshes: {}", summary.refreshes);
        println!(
            "battery: {}% ({:.2} mAh spent)",
            summary.battery_percent, summary.mah_spent
        );
        return;
    }
    #[cfg(feature = "window")]
    window::run();
    #[cfg(not(feature = "window"))]
    println!("rebuild with --features window for the interactive simulator");
}
