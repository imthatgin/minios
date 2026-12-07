use std::num::NonZeroU32;
use std::thread;
use std::time::Duration;

use minios_gfx::{Canvas, FontSet};
use minios_hal::{Button, Event, TouchPhase};
use minios_kernel::{App, Kernel, SplashApp};
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalSize;
use winit::event::{ElementState, KeyEvent, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop, OwnedDisplayHandle};
use winit::keyboard::{Key, NamedKey};
use winit::window::{Window, WindowId};

use crate::bmp::write_bmp;
use crate::device::{PANEL_H, PANEL_W, RAIL_H, SimDevice, WINDOW_H};

pub fn run() {
    let event_loop = EventLoop::new().unwrap();
    let mut sim = SimWindow::new();
    event_loop.run_app(&mut sim).unwrap();
}

fn shell_or_fallback() -> Box<dyn App> {
    match crate::script::shell() {
        Ok(app) => Box::new(app),
        Err(e) => {
            eprintln!("lua shell failed to load: {}", e.message());
            Box::new(SplashApp::new())
        }
    }
}

struct SimWindow {
    context: Option<softbuffer::Context<OwnedDisplayHandle>>,
    surface: Option<softbuffer::Surface<OwnedDisplayHandle, Window>>,
    device: SimDevice,
    kernel: Kernel,
    app: Box<dyn App>,
    fonts: FontSet,
    view: Canvas,
    cursor: (i32, i32),
}

impl SimWindow {
    fn new() -> Self {
        Self {
            context: None,
            surface: None,
            device: SimDevice::new(false, 76, false),
            kernel: Kernel::new(PANEL_W, PANEL_H),
            app: shell_or_fallback(),
            fonts: crate::script::fonts(),
            view: Canvas::new(PANEL_W, WINDOW_H),
            cursor: (0, 0),
        }
    }

    fn save_snapshot(&self) {
        let dir = std::path::Path::new("/tmp/opencode/minios-sim");
        let _ = std::fs::create_dir_all(dir);
        let path = dir.join("manual.bmp");
        write_bmp(&path, PANEL_W, PANEL_H, |x, y| {
            self.device.settled_px(x, y)
        })
        .unwrap();
        println!("snapshot: {}", path.display());
    }

    fn present(&mut self) {
        {
            let device = &self.device;
            let kernel = &self.kernel;
            let fonts = &self.fonts;
            let view = &mut self.view;
            draw_view(device, kernel, fonts, view);
        }
        let Some(surface) = self.surface.as_mut() else {
            return;
        };
        let Ok(mut buffer) = surface.buffer_mut() else {
            return;
        };
        let view = &self.view;
        let stride = PANEL_W as usize;
        for y in 0..WINDOW_H as usize {
            for x in 0..stride {
                buffer[y * stride + x] = gray_pixel(view.get(x as u16, y as u16));
            }
        }
        let _ = buffer.present();
    }
}

impl ApplicationHandler for SimWindow {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.surface.is_some() {
            return;
        }
        let window = event_loop
            .create_window(
                Window::default_attributes()
                    .with_title("minios simulator")
                    .with_inner_size(PhysicalSize::new(PANEL_W as u32, WINDOW_H as u32))
                    .with_resizable(false),
            )
            .unwrap();
        let context = softbuffer::Context::new(event_loop.owned_display_handle()).unwrap();
        let mut surface = softbuffer::Surface::new(&context, window).unwrap();
        surface
            .resize(
                NonZeroU32::new(PANEL_W as u32).unwrap(),
                NonZeroU32::new(WINDOW_H as u32).unwrap(),
            )
            .unwrap();
        self.context = Some(context);
        self.surface = Some(surface);
        self.kernel.boot(&mut self.device, self.app.as_mut());
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor = (position.x as i32, position.y as i32);
            }
            WindowEvent::MouseInput { state, button: MouseButton::Left, .. } => {
                let (x, y) = self.cursor;
                if y < PANEL_H as i32 {
                    let phase = match state {
                        ElementState::Pressed => TouchPhase::Down,
                        ElementState::Released => TouchPhase::Up,
                    };
                    self.device
                        .push(Event::Touch { phase, x: x as u16, y: y as u16 });
                } else if let Some(button) = rail_button_at(x, y) {
                    let down = state == ElementState::Pressed;
                    self.device.push(Event::Button { button, down });
                }
            }
            WindowEvent::KeyboardInput { event: KeyEvent { logical_key, state, .. }, .. } => {
                if state == ElementState::Released {
                    return;
                }
                match logical_key {
                    Key::Named(NamedKey::Escape) => event_loop.exit(),
                    Key::Named(NamedKey::ArrowUp) => self.device.press(Button::Up),
                    Key::Named(NamedKey::ArrowDown) => self.device.press(Button::Down),
                    Key::Named(NamedKey::Space) => self.device.press(Button::Ai),
                    Key::Character(ref c) => match c.as_str() {
                        "q" => event_loop.exit(),
                        "c" => self.device.toggle_charging(),
                        "s" => self.save_snapshot(),
                        "t" => self.device.advance_clock(3600),
                        d => {
                            if let Ok(digit) = d.parse::<u8>() {
                                let percent = if d == "0" { 100 } else { digit * 10 };
                                self.device.set_battery(percent);
                            }
                        }
                    },
                    _ => {}
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, _event_loop: &ActiveEventLoop) {
        self.kernel.step(&mut self.device, self.app.as_mut());
        self.present();
        thread::sleep(Duration::from_millis(4));
    }
}

fn draw_view(device: &SimDevice, kernel: &Kernel, fonts: &FontSet, view: &mut Canvas) {
    for y in 0..PANEL_H as i32 {
        for x in 0..PANEL_W as i32 {
            view.set(x, y, device.settled_px(x as u16, y as u16));
        }
    }
    let rail_y = PANEL_H as i32;
    view.rect_fill(0, rail_y, PANEL_W as i32, RAIL_H as i32, 0xF0);
    for (_button, label, bx) in rail_buttons() {
        view.rect_fill(bx, rail_y + 8, 140, 36, 0xFF);
        view.rect_stroke(bx, rail_y + 8, 140, 36, 0x00);
        let tw = fonts.regular.text_width(label, 16.0) as i32;
        view.text_font(&fonts.regular, bx + (140 - tw) / 2, rail_y + 18, label, 0x00, 16.0);
    }
    let battery = device.battery_state();
    let pct = format!("{}%", battery.percent);
    let pw = fonts.regular.text_width(&pct, 13.0) as i32;
    view.text_font(&fonts.regular, 796 - pw, rail_y + 22, &pct, 0x00, 13.0);
    if battery.charging {
        view.rect_fill(748, rail_y + 24, 4, 8, 0x00);
    }
    if device.is_asleep() && !kernel.is_asleep() {
        view.rect_fill(758, rail_y + 24, 4, 8, 0x00);
    }
}

fn rail_buttons() -> [(Button, &'static str, i32); 3] {
    [
        (Button::Up, "UP", 32),
        (Button::Ai, "AI", 356),
        (Button::Down, "DOWN", 600),
    ]
}

fn rail_button_at(x: i32, y: i32) -> Option<Button> {
    let rail_y = PANEL_H as i32 + 8;
    if y < rail_y || y >= rail_y + 36 {
        return None;
    }
    rail_buttons()
        .into_iter()
        .find(|(_, _, bx)| x >= *bx && x < *bx + 140)
        .map(|(button, _, _)| button)
}

fn gray_pixel(gray: u8) -> u32 {
    let c = gray as u32;
    (c << 16) | (c << 8) | c
}
