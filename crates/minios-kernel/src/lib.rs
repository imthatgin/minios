#![no_std]
extern crate alloc;

mod splash;

use alloc::vec::Vec;
use minios_eink::{RefreshMode, PARTIALS_BEFORE_FULL};
use minios_gfx::{Canvas, Plane2, Rect, WHITE};
use minios_hal::{Battery, Event, Hal, WakeReason};

pub use splash::SplashApp;

pub const QUIESCE_MS: u64 = 280;
pub const IDLE_SLEEP_MS: u64 = 12_000;

#[derive(Clone, Copy, Debug)]
pub struct Ctx {
    pub now_ms: u64,
    pub battery: Battery,
    pub refreshes: u32,
    pub partials_since_full: u32,
    pub last_mode: RefreshMode,
    pub last_refresh_ms: u32,
    pub idle_ms_left: u64,
}

#[derive(Clone, Copy, Debug)]
pub struct AppOut {
    pub dirty: bool,
    pub mode: RefreshMode,
}

impl AppOut {
    pub fn request(&mut self, mode: RefreshMode) {
        self.dirty = true;
        self.mode = mode;
    }
}

impl Default for AppOut {
    fn default() -> Self {
        Self {
            dirty: false,
            mode: RefreshMode::Partial,
        }
    }
}

pub trait App {
    fn on_event(&mut self, event: &Event, ctx: &Ctx, out: &mut AppOut);
    fn render(&mut self, canvas: &mut Canvas, ctx: &Ctx);
}

enum PowerState {
    Awake,
    Asleep,
}

pub struct Kernel {
    canvas: Canvas,
    dirty_at: Option<u64>,
    requested: RefreshMode,
    last_activity: u64,
    power: PowerState,
    refreshes: u32,
    partials_since_full: u32,
    last_mode: RefreshMode,
    last_refresh_ms: u32,
}

impl Kernel {
    pub fn new(w: u16, h: u16) -> Self {
        Self {
            canvas: Canvas::new(w, h),
            dirty_at: None,
            requested: RefreshMode::Partial,
            last_activity: 0,
            power: PowerState::Awake,
            refreshes: 0,
            partials_since_full: 0,
            last_mode: RefreshMode::FullMono,
            last_refresh_ms: 0,
        }
    }

    pub fn is_asleep(&self) -> bool {
        matches!(self.power, PowerState::Asleep)
    }

    pub fn boot(&mut self, hal: &mut dyn Hal, app: &mut dyn App) {
        let now = hal.now_ms();
        let battery = hal.battery();
        self.last_activity = now;
        let ctx = self.ctx(now, battery);
        app.render(&mut self.canvas, &ctx);
        self.commit(hal, RefreshMode::FullMono, now);
        self.power = PowerState::Awake;
    }

    pub fn step(&mut self, hal: &mut dyn Hal, app: &mut dyn App) {
        let mut events = Vec::new();
        hal.poll(&mut events);
        let now = hal.now_ms();

        match self.power {
            PowerState::Asleep => {
                let Some(event) = events.into_iter().next() else {
                    return;
                };
                let reason = match event {
                    Event::Wake(reason) => reason,
                    Event::Touch { .. } => WakeReason::Touch,
                    Event::Button { .. } => WakeReason::Button,
                };
                self.power = PowerState::Awake;
                self.last_activity = now;
                let battery = hal.battery();
                let ctx = self.ctx(now, battery);
                let mut out = AppOut::default();
                app.on_event(&Event::Wake(reason), &ctx, &mut out);
                if out.dirty {
                    self.requested = out.mode;
                    self.dirty_at = Some(now);
                }
            }
            PowerState::Awake => {
                if !events.is_empty() {
                    self.last_activity = now;
                    let battery = hal.battery();
                    let mut out = AppOut::default();
                    for event in &events {
                        let ctx = self.ctx(now, battery);
                        app.on_event(event, &ctx, &mut out);
                    }
                    if out.dirty {
                        self.requested = out.mode;
                        self.dirty_at = Some(now);
                    }
                }
            }
        }

        if let Some(dirty_at) = self.dirty_at {
            if now >= dirty_at + QUIESCE_MS {
                let battery = hal.battery();
                let ctx = self.ctx(now, battery);
                self.canvas.clear(WHITE);
                app.render(&mut self.canvas, &ctx);
                let mut mode = self.requested;
                if !mode.is_full() && self.partials_since_full >= PARTIALS_BEFORE_FULL {
                    mode = RefreshMode::FullMono;
                }
                self.commit(hal, mode, now);
            }
        }

        if self.dirty_at.is_none() && now >= self.last_activity + IDLE_SLEEP_MS {
            self.power = PowerState::Asleep;
            hal.enter_sleep();
        }
    }

    pub fn run(&mut self, hal: &mut dyn Hal, app: &mut dyn App) {
        self.boot(hal, app);
        loop {
            self.step(hal, app);
        }
    }

    fn commit(&mut self, hal: &mut dyn Hal, mode: RefreshMode, now: u64) {
        let plane = Plane2::from_canvas(&self.canvas);
        let rect = Rect::new(0, 0, self.canvas.width(), self.canvas.height());
        hal.refresh(&plane, rect, mode);
        self.refreshes = self.refreshes.saturating_add(1);
        if mode.is_full() {
            self.partials_since_full = 0;
        } else {
            self.partials_since_full = self.partials_since_full.saturating_add(1);
        }
        self.last_mode = mode;
        self.last_refresh_ms = mode.duration_ms();
        self.dirty_at = None;
        self.last_activity = now;
    }

    fn ctx(&self, now: u64, battery: Battery) -> Ctx {
        let idle_ms_left = IDLE_SLEEP_MS.saturating_sub(now.saturating_sub(self.last_activity));
        Ctx {
            now_ms: now,
            battery,
            refreshes: self.refreshes,
            partials_since_full: self.partials_since_full,
            last_mode: self.last_mode,
            last_refresh_ms: self.last_refresh_ms,
            idle_ms_left,
        }
    }
}
