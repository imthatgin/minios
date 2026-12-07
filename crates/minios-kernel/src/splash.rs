use alloc::{format, string::String};
use minios_eink::RefreshMode;
use minios_gfx::{Canvas, BLACK, GRAY, WHITE};
use minios_hal::{Button, Event, TouchPhase, WakeReason};

use crate::{App, AppOut, Ctx, IDLE_SLEEP_MS};

const MARGIN: i32 = 24;
const TITLE_SCALE: i32 = 5;
const TEXT_SCALE: i32 = 2;
const LINE_H: i32 = 40;

pub struct SplashApp {
    page: u8,
    wake_line: &'static str,
}

impl SplashApp {
    pub fn new() -> Self {
        Self {
            page: 0,
            wake_line: "",
        }
    }
}

impl Default for SplashApp {
    fn default() -> Self {
        Self::new()
    }
}

impl App for SplashApp {
    fn on_event(&mut self, event: &Event, _ctx: &Ctx, out: &mut AppOut) {
        match event {
            Event::Touch { phase: TouchPhase::Down, .. } => {
                self.page ^= 1;
                out.request(RefreshMode::Partial);
            }
            Event::Button { button: Button::Ai, down: true } => {
                self.page = 1;
                out.request(RefreshMode::FullGray);
            }
            Event::Button { down: true, .. } => {
                self.page ^= 1;
                out.request(RefreshMode::Partial);
            }
            Event::Wake(reason) => {
                self.wake_line = match reason {
                    WakeReason::Touch => "woke: touch",
                    WakeReason::Button => "woke: button",
                    WakeReason::Timer => "woke: timer",
                };
                self.page = 0;
                out.request(RefreshMode::FullMono);
            }
            _ => {}
        }
    }

    fn render(&mut self, canvas: &mut Canvas, ctx: &Ctx) {
        canvas.clear(WHITE);
        canvas.rect_fill(0, 0, canvas.width() as i32, 8, BLACK);
        canvas.text(MARGIN, MARGIN, "Minios", BLACK, TITLE_SCALE);
        canvas.text(
            MARGIN,
            MARGIN + 8 * TITLE_SCALE + 8,
            "0.1 on reTerminal Sticky",
            GRAY,
            TEXT_SCALE,
        );

        let pct = format!(
            "{}{}",
            ctx.battery.percent,
            if ctx.battery.charging { " +" } else { "" }
        );
        let pw = Canvas::text_width(&pct, TEXT_SCALE + 1);
        let px = canvas.width() as i32 - MARGIN - pw - 12;
        canvas.rect_stroke(px, MARGIN, pw + 12, 8 * (TEXT_SCALE + 1) + 8, BLACK);
        canvas.text(px + 6, MARGIN + 4, &pct, BLACK, TEXT_SCALE + 1);

        canvas.line(MARGIN, 140, canvas.width() as i32 - MARGIN, 140, BLACK);

        if self.page == 0 {
            self.home(canvas, ctx);
        } else {
            self.stats(canvas, ctx);
        }

        let foot_y = canvas.height() as i32 - 40;
        canvas.line(MARGIN, foot_y - 8, canvas.width() as i32 - MARGIN, foot_y - 8, GRAY);
        canvas.text(MARGIN, foot_y, self.wake_line, GRAY, TEXT_SCALE);
        let hint = "tap / up-down: page   ai: gray";
        let hw = Canvas::text_width(hint, 1);
        canvas.text(canvas.width() as i32 - MARGIN - hw, foot_y, hint, GRAY, 1);
    }
}

impl SplashApp {
    fn home(&mut self, canvas: &mut Canvas, ctx: &Ctx) {
        let charge = if ctx.battery.charging { "charging" } else { "on battery" };
        let lines = [
            format!("battery   {}% {}", ctx.battery.percent, charge),
            format!("uptime    {}s", ctx.now_ms / 1000),
            format!("sleep in  {}s", ctx.idle_ms_left / 1000),
            format!("refreshes {}", ctx.refreshes),
        ];
        for (i, line) in lines.iter().enumerate() {
            canvas.text(MARGIN, 170 + i as i32 * LINE_H, line, BLACK, TEXT_SCALE);
        }
        let notes = [
            String::from("tap or up / down switches page"),
            String::from("ai requests a grayscale repaint"),
            format!("idle for {}s puts the system to sleep", IDLE_SLEEP_MS / 1000),
        ];
        for (i, note) in notes.iter().enumerate() {
            canvas.text(MARGIN, 350 + i as i32 * 20, note, GRAY, 1);
        }
    }

    fn stats(&mut self, canvas: &mut Canvas, ctx: &Ctx) {
        canvas.text(MARGIN, 170, "Refresh log", BLACK, 3);
        let lines = [
            format!("total        {}", ctx.refreshes),
            format!("since full   {}", ctx.partials_since_full),
            format!("last mode    {}", mode_name(ctx.last_mode)),
            format!("last took    {}ms", ctx.last_refresh_ms),
            format!("battery      {}%", ctx.battery.percent),
        ];
        for (i, line) in lines.iter().enumerate() {
            canvas.text(MARGIN, 240 + i as i32 * LINE_H, line, BLACK, TEXT_SCALE);
        }
    }
}

fn mode_name(mode: RefreshMode) -> &'static str {
    match mode {
        RefreshMode::FullMono => "full mono",
        RefreshMode::FullGray => "full gray",
        RefreshMode::Partial => "partial",
    }
}
