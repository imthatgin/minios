use std::path::{Path, PathBuf};

use minios_gfx::{Font, FontSet};
use minios_hal::Button;
use minios_kernel::{App, Kernel, SplashApp};
use minios_script::lua::{AppEnv, LuaApp};
use minios_script::{Budget, ScriptError};

use crate::bmp::write_bmp;
use crate::device::{PANEL_H, PANEL_W, SimDevice};

pub const KIT: &str = include_str!("../../../apps/lib/kit.lua");
pub const LAUNCHER_MANIFEST: &str = include_str!("../../../apps/launcher/manifest.lua");
pub const LAUNCHER_MAIN: &str = include_str!("../../../apps/launcher/main.lua");
pub const SHELL_MANIFEST: &str = include_str!("../../../apps/shell/manifest.lua");
pub const SHELL_MAIN: &str = include_str!("../../../apps/shell/main.lua");
const REGULAR_FONT: &[u8] = include_bytes!("../../../assets/fonts/FiraSans-Regular.ttf");
const BOLD_FONT: &[u8] = include_bytes!("../../../assets/fonts/FiraSans-Bold.ttf");

pub fn fonts() -> FontSet {
    FontSet {
        regular: Font::from_bytes(REGULAR_FONT).expect("regular font"),
        bold: Font::from_bytes(BOLD_FONT).expect("bold font"),
    }
}

pub fn app_budget() -> Budget {
    Budget {
        fuel: 100_000,
        heap_bytes: 2 * 1024 * 1024,
        draw_commands: 20_000,
    }
}

pub fn app_env() -> AppEnv {
    AppEnv {
        kit_src: KIT,
        fonts: fonts(),
        screen_w: PANEL_W,
        screen_h: PANEL_H,
        budget: app_budget(),
    }
}

pub fn lua_launcher() -> Result<LuaApp, ScriptError> {
    LuaApp::new(LAUNCHER_MANIFEST, LAUNCHER_MAIN, app_env())
}

pub fn shell() -> Result<LuaApp, ScriptError> {
    LuaApp::new(SHELL_MANIFEST, SHELL_MAIN, app_env())
}

pub struct ScriptSummary {
    pub snapshots: Vec<PathBuf>,
    pub refreshes: u32,
}

pub fn boot_tap_wake(out_dir: &Path) -> ScriptSummary {
    let mut app = SplashApp::new();
    run_pipeline(&mut app, out_dir, "")
}

pub fn boot_tap_wake_lua(out_dir: &Path) -> ScriptSummary {
    let mut app = lua_launcher().expect("embedded launcher must load");
    run_pipeline(&mut app, out_dir, "lua-")
}

pub fn boot_shell(out_dir: &Path) -> ScriptSummary {
    let mut app = shell().expect("embedded shell must load");
    let mut device = SimDevice::new(true, 76, true);
    let mut kernel = Kernel::new(PANEL_W, PANEL_H);
    let mut snapshots = Vec::new();

    std::fs::create_dir_all(out_dir).unwrap();
    kernel.boot(&mut device, &mut app);
    snapshots.push(snapshot(out_dir, "shell-boot", &device));

    device.advance(400);
    kernel.step(&mut device, &mut app);

    device.press(Button::Up);
    device.advance(120);
    kernel.step(&mut device, &mut app);
    device.advance(400);
    kernel.step(&mut device, &mut app);
    snapshots.push(snapshot(out_dir, "shell-page", &device));

    device.press(Button::Ai);
    device.advance(120);
    kernel.step(&mut device, &mut app);
    device.advance(400);
    kernel.step(&mut device, &mut app);
    snapshots.push(snapshot(out_dir, "shell-gray", &device));

    device.advance(12_000);
    kernel.step(&mut device, &mut app);
    kernel.step(&mut device, &mut app);
    device.advance(400);
    kernel.step(&mut device, &mut app);
    snapshots.push(snapshot(out_dir, "shell-wake", &device));

    ScriptSummary {
        snapshots,
        refreshes: device.refresh_count(),
    }
}

fn run_pipeline(app: &mut dyn App, out_dir: &Path, prefix: &str) -> ScriptSummary {
    let mut device = SimDevice::new(true, 76, false);
    let mut kernel = Kernel::new(PANEL_W, PANEL_H);
    let mut snapshots = Vec::new();

    std::fs::create_dir_all(out_dir).unwrap();
    kernel.boot(&mut device, app);
    snapshots.push(snapshot(out_dir, &format!("{prefix}boot"), &device));

    device.advance(400);
    kernel.step(&mut device, app);

    device.tap(400, 240);
    device.advance(120);
    kernel.step(&mut device, app);
    device.advance(400);
    kernel.step(&mut device, app);
    snapshots.push(snapshot(out_dir, &format!("{prefix}page"), &device));

    device.press(Button::Ai);
    device.advance(120);
    kernel.step(&mut device, app);
    device.advance(400);
    kernel.step(&mut device, app);
    snapshots.push(snapshot(out_dir, &format!("{prefix}gray"), &device));

    device.advance(12_000);
    kernel.step(&mut device, app);
    kernel.step(&mut device, app);
    device.advance(400);
    kernel.step(&mut device, app);
    snapshots.push(snapshot(out_dir, &format!("{prefix}wake"), &device));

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

    fn assert_pipeline(summary: &ScriptSummary, prefix: &str) {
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
        for path in &summary.snapshots {
            assert!(path.to_string_lossy().contains(prefix));
        }
    }

    #[test]
    fn boot_tap_wake_pipeline() {
        let dir = std::env::temp_dir().join("minios-sim-test-rust");
        let _ = std::fs::remove_dir_all(&dir);
        assert_pipeline(&boot_tap_wake(&dir), "");
    }

    #[test]
    fn boot_tap_wake_lua_pipeline() {
        let dir = std::env::temp_dir().join("minios-sim-test-lua");
        let _ = std::fs::remove_dir_all(&dir);
        assert_pipeline(&boot_tap_wake_lua(&dir), "lua-");
    }

    #[test]
    fn shell_pipeline() {
        let dir = std::env::temp_dir().join("minios-sim-test-shell");
        let _ = std::fs::remove_dir_all(&dir);
        assert_pipeline(&boot_shell(&dir), "shell-");
    }

    #[test]
    fn lua_card_content_reaches_panel() {
        let dir = std::env::temp_dir().join("minios-sim-test-content");
        let _ = std::fs::remove_dir_all(&dir);
        let summary = boot_tap_wake_lua(&dir);
        let boot = std::fs::read(&summary.snapshots[0]).unwrap();
        let body = &boot[54..];
        assert!(body.iter().any(|&b| b < 8), "boot card must have ink");
    }
}
