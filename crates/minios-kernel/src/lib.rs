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
    pub clock_s: u32,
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
    settled: Option<Plane2>,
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
            settled: None,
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
        let clock = hal.clock_s();
        self.last_activity = now;
        let ctx = self.ctx(now, clock, battery);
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
                let clock = hal.clock_s();
                let ctx = self.ctx(now, clock, battery);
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
                    let clock = hal.clock_s();
                    let mut out = AppOut::default();
                    for event in &events {
                        let ctx = self.ctx(now, clock, battery);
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
                let clock = hal.clock_s();
                let ctx = self.ctx(now, clock, battery);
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
        let full = Rect::new(0, 0, self.canvas.width(), self.canvas.height());
        let rect = match self.settled.as_ref().and_then(|s| s.diff_rect(&plane)) {
            Some(dirty) => {
                let dirty_area = dirty.w as u64 * dirty.h as u64;
                let full_area = full.w as u64 * full.h as u64;
                if dirty_area * 10 >= full_area * 6 {
                    full
                } else {
                    dirty
                }
            }
            None => {
                if !mode.is_full() {
                    self.dirty_at = None;
                    self.last_activity = now;
                    return;
                }
                full
            }
        };
        hal.refresh(&plane, rect, mode);
        self.settled = Some(plane);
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

    fn ctx(&self, now: u64, clock: u32, battery: Battery) -> Ctx {
        let idle_ms_left = IDLE_SLEEP_MS.saturating_sub(now.saturating_sub(self.last_activity));
        Ctx {
            now_ms: now,
            clock_s: clock,
            battery,
            refreshes: self.refreshes,
            partials_since_full: self.partials_since_full,
            last_mode: self.last_mode,
            last_refresh_ms: self.last_refresh_ms,
            idle_ms_left,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use minios_gfx::BLACK;

    struct MockHal {
        now: u64,
        events: Vec<Event>,
        log: Vec<(Rect, RefreshMode)>,
    }

    impl MockHal {
        fn new() -> Self {
            Self {
                now: 0,
                events: Vec::new(),
                log: Vec::new(),
            }
        }
    }

    impl Hal for MockHal {
        fn now_ms(&self) -> u64 {
            self.now
        }
        fn clock_s(&self) -> u32 {
            36_480
        }
        fn poll(&mut self, events: &mut Vec<Event>) {
            events.extend(self.events.drain(..));
        }
        fn battery(&mut self) -> Battery {
            Battery::default()
        }
        fn refresh(&mut self, _plane: &Plane2, rect: Rect, mode: RefreshMode) {
            self.log.push((rect, mode));
        }
        fn enter_sleep(&mut self) {}
    }

    struct BoxApp {
        shift: i32,
        draw_box: bool,
    }

    impl App for BoxApp {
        fn on_event(&mut self, event: &Event, _ctx: &Ctx, out: &mut AppOut) {
            match event {
                Event::Button { button: minios_hal::Button::Ai, down: true } => {
                    out.request(RefreshMode::FullGray);
                }
                _ => {
                    self.shift += 1;
                    out.request(RefreshMode::Partial);
                }
            }
        }
        fn render(&mut self, canvas: &mut Canvas, _ctx: &Ctx) {
            canvas.clear(WHITE);
            if self.draw_box {
                canvas.rect_fill(10 + self.shift, 10, 5, 5, BLACK);
            }
        }
    }

    struct WideApp {
        on: bool,
    }

    impl App for WideApp {
        fn on_event(&mut self, _event: &Event, _ctx: &Ctx, out: &mut AppOut) {
            self.on = !self.on;
            out.request(RefreshMode::Partial);
        }
        fn render(&mut self, canvas: &mut Canvas, _ctx: &Ctx) {
            canvas.clear(WHITE);
            if self.on {
                canvas.rect_fill(10, 10, 780, 300, BLACK);
            }
        }
    }

    fn quiesce(hal: &mut MockHal, kernel: &mut Kernel, app: &mut dyn App) {
        hal.now += 500;
        kernel.step(hal, app);
    }

    #[test]
    fn boot_is_a_full_refresh() {
        let mut hal = MockHal::new();
        let mut kernel = Kernel::new(800, 480);
        let mut app = BoxApp {
            shift: 0,
            draw_box: true,
        };
        kernel.boot(&mut hal, &mut app);
        assert_eq!(hal.log.len(), 1);
        assert_eq!(hal.log[0].1, RefreshMode::FullMono);
        assert_eq!(hal.log[0].0, Rect::new(0, 0, 800, 480));
    }

    #[test]
    fn partial_of_identical_content_is_skipped() {
        let mut hal = MockHal::new();
        let mut kernel = Kernel::new(800, 480);
        let mut app = BoxApp {
            shift: 0,
            draw_box: false,
        };
        kernel.boot(&mut hal, &mut app);
        assert_eq!(hal.log.len(), 1);

        hal.events
            .push(Event::Button { button: minios_hal::Button::Up, down: true });
        kernel.step(&mut hal, &mut app);
        quiesce(&mut hal, &mut kernel, &mut app);
        assert_eq!(
            hal.log.len(),
            1,
            "partial with unchanged pixels must not reach the panel"
        );
    }

    #[test]
    fn partial_sends_only_the_dirty_rect() {
        let mut hal = MockHal::new();
        let mut kernel = Kernel::new(800, 480);
        let mut app = BoxApp {
            shift: 0,
            draw_box: true,
        };
        kernel.boot(&mut hal, &mut app);

        hal.events
            .push(Event::Button { button: minios_hal::Button::Up, down: true });
        kernel.step(&mut hal, &mut app);
        quiesce(&mut hal, &mut kernel, &mut app);

        assert_eq!(hal.log.len(), 2);
        assert_eq!(hal.log[1].1, RefreshMode::Partial);
        assert_eq!(hal.log[1].0, Rect::new(10, 10, 6, 5));
    }

    #[test]
    fn large_dirty_rect_upgrades_to_full_window() {
        let mut hal = MockHal::new();
        let mut kernel = Kernel::new(800, 480);
        let mut app = WideApp { on: true };
        kernel.boot(&mut hal, &mut app);

        hal.events
            .push(Event::Button { button: minios_hal::Button::Up, down: true });
        kernel.step(&mut hal, &mut app);
        quiesce(&mut hal, &mut kernel, &mut app);

        assert_eq!(hal.log.len(), 2);
        assert_eq!(hal.log[1].0, Rect::new(0, 0, 800, 480));
    }

    #[test]
    fn explicit_full_refresh_reaches_the_panel_even_if_unchanged() {
        let mut hal = MockHal::new();
        let mut kernel = Kernel::new(800, 480);
        let mut app = BoxApp {
            shift: 0,
            draw_box: true,
        };
        kernel.boot(&mut hal, &mut app);

        hal.events
            .push(Event::Button { button: minios_hal::Button::Ai, down: true });
        kernel.step(&mut hal, &mut app);
        quiesce(&mut hal, &mut kernel, &mut app);

        assert_eq!(hal.log.len(), 2);
        assert_eq!(hal.log[1].1, RefreshMode::FullGray);
        assert_eq!(hal.log[1].0, Rect::new(0, 0, 800, 480));
    }
}
