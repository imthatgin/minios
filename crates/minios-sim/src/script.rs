use std::path::{Path, PathBuf};

use minios_hal::Button;
use minios_kernel::{Kernel, SplashApp};

use crate::bmp::write_bmp;
use crate::device::{PANEL_H, PANEL_W, SimDevice};

pub struct ScriptSummary {
    pub snapshots: Vec<PathBuf>,
    pub refreshes: u32,
}

pub fn boot_tap_wake(out_dir: &Path) -> ScriptSummary {
    let mut device = SimDevice::new(true, 76, false);
    let mut kernel = Kernel::new(PANEL_W, PANEL_H);
    let mut app = SplashApp::new();
    let mut snapshots = Vec::new();

    std::fs::create_dir_all(out_dir).unwrap();
    kernel.boot(&mut device, &mut app);
    snapshots.push(snapshot(out_dir, "boot", &device));

    device.advance(400);
    kernel.step(&mut device, &mut app);

    device.tap(400, 240);
    device.advance(120);
    kernel.step(&mut device, &mut app);
    device.advance(400);
    kernel.step(&mut device, &mut app);
    snapshots.push(snapshot(out_dir, "page", &device));

    device.press(Button::Ai);
    device.advance(120);
    kernel.step(&mut device, &mut app);
    device.advance(400);
    kernel.step(&mut device, &mut app);
    snapshots.push(snapshot(out_dir, "gray", &device));

    device.advance(12_000);
    kernel.step(&mut device, &mut app);
    kernel.step(&mut device, &mut app);
    device.advance(400);
    kernel.step(&mut device, &mut app);
    snapshots.push(snapshot(out_dir, "wake", &device));

    ScriptSummary {
        snapshots,
        refreshes: device.refresh_count(),
    }
}

fn snapshot(dir: &Path, name: &str, device: &SimDevice) -> PathBuf {
    let path = dir.join(format!("{name}.bmp"));
    write_bmp(&path, PANEL_W, PANEL_H, |x, y| device.settled_px(x, y)).unwrap();
    path
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boot_tap_wake_pipeline() {
        let dir = std::env::temp_dir().join("minios-sim-test");
        let _ = std::fs::remove_dir_all(&dir);
        let summary = boot_tap_wake(&dir);

        assert_eq!(summary.refreshes, 4);
        assert_eq!(summary.snapshots.len(), 4);

        let boot = std::fs::read(&summary.snapshots[0]).unwrap();
        let page = std::fs::read(&summary.snapshots[1]).unwrap();
        let gray = std::fs::read(&summary.snapshots[2]).unwrap();
        let wake = std::fs::read(&summary.snapshots[3]).unwrap();

        assert_eq!(&boot[0..2], b"BM");
        assert_eq!(boot.len(), 54 + 800 * 480 * 3);
        assert_ne!(boot, page);
        assert_ne!(page, gray);
        assert_ne!(gray, wake);
    }
}
