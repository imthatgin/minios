use esp_hal::gpio::Input;

use alloc::vec::Vec;

use minios_eink::RefreshMode;
use minios_gfx::{Plane2, Rect};
use minios_hal::{Battery, Button, Event, Hal};

use crate::epd::Epd;

pub const CLOCK_BASE_S: u32 = 10 * 3600 + 8 * 60;

pub struct StickyHal<'d> {
    epd: Epd<'d>,
    ai: Input<'d>,
    up: Input<'d>,
    down: Input<'d>,
    ai_pressed: bool,
    up_pressed: bool,
    down_pressed: bool,
    boot: esp_hal::time::Instant,
    refresh_errors: u32,
    refresh_count: u32,
}

impl<'d> StickyHal<'d> {
    pub fn new(epd: Epd<'d>, ai: Input<'d>, up: Input<'d>, down: Input<'d>) -> Self {
        Self {
            epd,
            ai,
            up,
            down,
            ai_pressed: false,
            up_pressed: false,
            down_pressed: false,
            boot: esp_hal::time::Instant::now(),
            refresh_errors: 0,
            refresh_count: 0,
        }
    }

    pub fn refresh_errors(&self) -> u32 {
        self.refresh_errors
    }

    pub fn refresh_count(&self) -> u32 {
        self.refresh_count
    }

    fn edge(
        &mut self,
        pressed: bool,
        stable: bool,
        events: &mut Vec<Event>,
        button: Button,
    ) -> bool {
        if stable && !pressed {
            esp_println::println!("btn {:?} press", button);
            events.push(Event::Button { button, down: true });
            return true;
        }
        if !stable && pressed {
            esp_println::println!("btn {:?} release", button);
            events.push(Event::Button { button, down: false });
        }
        pressed
    }
}

impl Hal for StickyHal<'_> {
    fn now_ms(&self) -> u64 {
        self.boot.elapsed().as_millis()
    }

    fn clock_s(&self) -> u32 {
        (CLOCK_BASE_S + (self.now_ms() / 1000) as u32) % 86_400
    }

    fn poll(&mut self, events: &mut Vec<Event>) {
        let ai = self.ai.is_low();
        let up = self.up.is_low();
        let down = self.down.is_low();
        self.ai_pressed = self.edge(self.ai_pressed, ai, events, Button::Ai);
        self.up_pressed = self.edge(self.up_pressed, up, events, Button::Up);
        self.down_pressed = self.edge(self.down_pressed, down, events, Button::Down);
    }

    fn battery(&mut self) -> Battery {
        Battery {
            percent: 76,
            charging: false,
            millivolts: 3700,
        }
    }

    fn refresh(&mut self, plane: &Plane2, rect: Rect, mode: RefreshMode) {
        let start = esp_hal::time::Instant::now();
        match self.epd.refresh(plane, rect, mode) {
            Ok(()) => {
                self.refresh_count += 1;
                esp_println::println!(
                    "refresh {:?} took {}ms",
                    mode,
                    start.elapsed().as_millis()
                );
            }
            Err(e) => {
                self.refresh_errors += 1;
                esp_println::println!("epd refresh failed: {:?}", e);
            }
        }
    }

    fn enter_sleep(&mut self) {
        if let Err(e) = self.epd.standby() {
            esp_println::println!("panel standby failed: {:?}", e);
        }
    }
}
