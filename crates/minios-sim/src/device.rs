use std::collections::VecDeque;
use std::time::Instant;

use minios_eink::RefreshMode;
use minios_gfx::{Plane2, Rect, PLANE_PALETTE};
use minios_hal::{Battery, Button, Event, Hal, TouchPhase, WakeReason};

pub const PANEL_W: u16 = 800;
pub const PANEL_H: u16 = 480;
pub const RAIL_H: u16 = 56;
pub const WINDOW_H: u16 = PANEL_H + RAIL_H;

const CLOCK_BASE_S: u64 = 10 * 3600 + 8 * 60;
const SECONDS_PER_DAY: u64 = 86_400;
const BATTERY_CAPACITY_MAH: f32 = 750.0;
const AWAKE_MA: f32 = 40.0;
const ASLEEP_MA: f32 = 0.8;
const CHARGE_PERCENT_PER_HOUR: f32 = 120.0;

fn refresh_cost_mah(mode: RefreshMode) -> f32 {
    match mode {
        RefreshMode::FullMono => 0.12,
        RefreshMode::FullGray => 0.35,
        RefreshMode::Partial => 0.04,
    }
}

pub struct SimDevice {
    manual_clock: bool,
    now_ms: u64,
    anchor: Instant,
    clock_offset_s: u64,
    queue: VecDeque<Event>,
    battery: Battery,
    battery_f: f32,
    last_tick_ms: u64,
    mah_spent: f32,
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
            clock_offset_s: 0,
            queue: VecDeque::new(),
            battery: Battery {
                percent: battery_percent,
                charging,
                millivolts: 3700,
            },
            battery_f: battery_percent as f32,
            last_tick_ms: 0,
            mah_spent: 0.0,
            settled: vec![PLANE_PALETTE[3]; PANEL_W as usize * PANEL_H as usize],
            refresh_count: 0,
            asleep: false,
        }
    }

    pub fn advance(&mut self, ms: u64) {
        self.now_ms += ms;
    }

    pub fn advance_clock(&mut self, seconds: u64) {
        self.clock_offset_s += seconds;
    }

    pub fn push(&mut self, event: Event) {
        self.queue.push_back(event);
    }

    pub fn tap(&mut self, x: u16, y: u16) {
        self.queue.push_back(Event::Touch { phase: TouchPhase::Down, x, y });
        self.queue.push_back(Event::Touch { phase: TouchPhase::Up, x, y });
    }

    pub fn swipe(&mut self, x0: u16, y: u16, x1: u16, y1: u16) {
        let mid = (x0 + x1) / 2;
        self.queue.push_back(Event::Touch { phase: TouchPhase::Down, x: x0, y });
        self.queue.push_back(Event::Touch { phase: TouchPhase::Move, x: mid, y: y1 });
        self.queue.push_back(Event::Touch { phase: TouchPhase::Up, x: x1, y: y1 });
    }

    pub fn press(&mut self, button: Button) {
        self.queue.push_back(Event::Button { button, down: true });
        self.queue.push_back(Event::Button { button, down: false });
    }

    pub fn set_battery(&mut self, percent: u8) {
        self.battery_f = percent as f32;
        self.battery.percent = percent;
    }

    pub fn toggle_charging(&mut self) {
        self.battery.charging = !self.battery.charging;
    }

    pub fn battery_state(&self) -> Battery {
        self.battery
    }

    pub fn mah_spent(&self) -> f32 {
        self.mah_spent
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

    fn tick(&mut self) {
        let now = self.now_ms();
        let dt_ms = now.saturating_sub(self.last_tick_ms);
        self.last_tick_ms = now;
        if dt_ms == 0 {
            return;
        }
        let hours = dt_ms as f32 / 3_600_000.0;
        if self.battery.charging {
            self.battery_f = (self.battery_f + CHARGE_PERCENT_PER_HOUR * hours).min(100.0);
        } else {
            let amps = if self.asleep { ASLEEP_MA } else { AWAKE_MA };
            let spent = amps * hours;
            self.mah_spent += spent;
            self.battery_f = (self.battery_f - spent / BATTERY_CAPACITY_MAH * 100.0).max(0.0);
        }
        self.battery.percent = self.battery_f.floor() as u8;
    }

    fn spend_refresh(&mut self, mode: RefreshMode) {
        let cost = refresh_cost_mah(mode);
        self.mah_spent += cost;
        if !self.battery.charging {
            self.battery_f = (self.battery_f - cost / BATTERY_CAPACITY_MAH * 100.0).max(0.0);
            self.battery.percent = self.battery_f.floor() as u8;
        }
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

    fn clock_s(&self) -> u32 {
        let elapsed_s = if self.manual_clock {
            self.now_ms / 1000
        } else {
            self.anchor.elapsed().as_secs()
        };
        ((CLOCK_BASE_S + elapsed_s + self.clock_offset_s) % SECONDS_PER_DAY) as u32
    }

    fn poll(&mut self, events: &mut Vec<Event>) {
        self.tick();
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
        self.spend_refresh(mode);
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
