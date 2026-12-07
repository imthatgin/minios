use std::collections::VecDeque;
use std::time::Instant;

use minios_eink::RefreshMode;
use minios_gfx::{Plane2, Rect, PLANE_PALETTE};
use minios_hal::{Battery, Button, Event, Hal, TouchPhase, WakeReason};

pub const PANEL_W: u16 = 800;
pub const PANEL_H: u16 = 480;
pub const RAIL_H: u16 = 56;
pub const WINDOW_H: u16 = PANEL_H + RAIL_H;

pub struct SimDevice {
    manual_clock: bool,
    now_ms: u64,
    anchor: Instant,
    queue: VecDeque<Event>,
    battery: Battery,
    settled: Vec<u8>,
    refresh_count: u32,
    asleep: bool,
}

impl SimDevice {
    pub fn new(manual_clock: bool, battery_percent: u8, charging: bool) -> Self {
        Self {
            manual_clock,
            now_ms: 0,
            anchor: Instant::now(),
            queue: VecDeque::new(),
            battery: Battery {
                percent: battery_percent,
                charging,
                millivolts: 3700,
            },
            settled: vec![PLANE_PALETTE[3]; PANEL_W as usize * PANEL_H as usize],
            refresh_count: 0,
            asleep: false,
        }
    }

    pub fn advance(&mut self, ms: u64) {
        self.now_ms += ms;
    }

    pub fn push(&mut self, event: Event) {
        self.queue.push_back(event);
    }

    pub fn tap(&mut self, x: u16, y: u16) {
        self.queue.push_back(Event::Touch { phase: TouchPhase::Down, x, y });
        self.queue.push_back(Event::Touch { phase: TouchPhase::Up, x, y });
    }

    pub fn press(&mut self, button: Button) {
        self.queue.push_back(Event::Button { button, down: true });
        self.queue.push_back(Event::Button { button, down: false });
    }

    pub fn set_battery(&mut self, percent: u8) {
        self.battery.percent = percent;
    }

    pub fn toggle_charging(&mut self) {
        self.battery.charging = !self.battery.charging;
    }

    pub fn battery_state(&self) -> Battery {
        self.battery
    }

    pub fn refresh_count(&self) -> u32 {
        self.refresh_count
    }

    pub fn settled_px(&self, x: u16, y: u16) -> u8 {
        self.settled[y as usize * PANEL_W as usize + x as usize]
    }

    pub fn is_asleep(&self) -> bool {
        self.asleep
    }
}

impl Hal for SimDevice {
    fn now_ms(&self) -> u64 {
        if self.manual_clock {
            self.now_ms
        } else {
            self.anchor.elapsed().as_millis() as u64
        }
    }

    fn poll(&mut self, events: &mut Vec<Event>) {
        if !self.queue.is_empty() {
            self.asleep = false;
        }
        events.extend(self.queue.drain(..));
    }

    fn battery(&mut self) -> Battery {
        self.battery
    }

    fn refresh(&mut self, plane: &Plane2, rect: Rect, mode: RefreshMode) {
        for row in 0..rect.h as usize {
            for col in 0..rect.w as usize {
                let x = rect.x as usize + col;
                let y = rect.y as usize + row;
                if x >= PANEL_W as usize || y >= PANEL_H as usize {
                    continue;
                }
                let target = PLANE_PALETTE[plane.get(x as u16, y as u16) as usize] as u32;
                let i = y * PANEL_W as usize + x;
                self.settled[i] = match mode {
                    RefreshMode::Partial => {
                        let old = self.settled[i] as u32;
                        ((old * 3 + target * 13) / 16) as u8
                    }
                    _ => target as u8,
                };
            }
        }
        self.refresh_count += 1;
    }

    fn enter_sleep(&mut self) {
        self.asleep = true;
        if self.manual_clock {
            self.now_ms += 8_000;
            self.queue.push_back(Event::Wake(WakeReason::Touch));
        }
    }
}
