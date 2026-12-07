use std::cell::RefCell;
use std::rc::Rc;

use alloc::{format, string::String, string::ToString, vec, vec::Vec};

use minios_eink::RefreshMode;
use minios_gfx::{Canvas, DrawCmd, BLACK, GRAY, WHITE};
use minios_hal::{Button, Event, TouchPhase, WakeReason};
use minios_kernel::{App, AppOut, Ctx};

use piccolo::{
    Callback, CallbackReturn, Closure, Context, Error as LuaError, Executor, Function, IntoValue,
    Lua, StashedExecutor, StashedTable, Table, Value, Variadic,
};

use crate::{Budget, Manifest, ScriptError};

type DrawList = Rc<RefCell<Vec<DrawCmd>>>;

#[derive(Clone, Copy)]
struct UiState {
    dirty: bool,
    mode: RefreshMode,
}

#[derive(Clone, Copy)]
struct SysState {
    battery_percent: u8,
    battery_charging: bool,
    uptime_s: u64,
    sleep_in_s: u64,
    refreshes: u32,
    partials_since_full: u32,
    last_mode: RefreshMode,
    last_refresh_ms: u32,
}

pub struct LuaApp {
    lua: Lua,
    executor: StashedExecutor,
    on: StashedTable,
    ui_state: Rc<RefCell<UiState>>,
    sys_state: Rc<RefCell<SysState>>,
    budget: Budget,
    failed: Option<String>,
    manifest: Manifest,
}

impl LuaApp {
    pub fn new(
        manifest_src: &str,
        entry_src: &str,
        screen_w: u16,
        screen_h: u16,
        budget: Budget,
    ) -> Result<Self, ScriptError> {
        let mut lua = Lua::core();
        let ui_state = Rc::new(RefCell::new(UiState {
            dirty: false,
            mode: RefreshMode::Partial,
        }));
        let sys_state = Rc::new(RefCell::new(SysState {
            battery_percent: 0,
            battery_charging: false,
            uptime_s: 0,
            sleep_in_s: 0,
            refreshes: 0,
            partials_since_full: 0,
            last_mode: RefreshMode::Partial,
            last_refresh_ms: 0,
        }));

        let (executor, on) = {
            let ui = ui_state.clone();
            let sys = sys_state.clone();
            let manifest_src = String::from(manifest_src);
            let armed = lua.enter(|ctx| {
                (|| {
                    let ui_module = build_ui_module(ctx, ui, screen_w, screen_h);
                    let sys_module = build_sys_module(ctx, sys);
                    install_global(ctx, "ui", ui_module)?;
                    install_global(ctx, "sys", sys_module)?;
                    let on = Table::new(&ctx);
                    install_global(ctx, "on", on)?;
                    let executor = ctx.stash(Executor::new(ctx));
                    arm_manifest(ctx, &executor, &manifest_src)?;
                    Ok((executor, ctx.stash(on)))
                })()
            });
            let (executor, on) = armed?;
            lua.execute::<()>(&executor)
                .map_err(|e| ScriptError::Manifest(e.to_string()))?;
            (executor, on)
        };

        let manifest = read_manifest(&mut lua)?;

        let armed: Result<(), ScriptError> = lua.enter(|ctx| {
            (|| {
                let closure = Closure::load(ctx, Some("main.lua"), entry_src.as_bytes())
                    .map_err(|_| ScriptError::Syntax("main.lua parse error".into()))?;
                ctx.fetch(&executor).restart(ctx, closure.into(), ());
                Ok(())
            })()
        });
        armed?;
        lua.execute::<()>(&executor)
            .map_err(|e| ScriptError::Runtime(e.to_string()))?;

        Ok(Self {
            lua,
            executor,
            on,
            ui_state,
            sys_state,
            budget,
            failed: None,
            manifest,
        })
    }

    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    pub fn failed_message(&self) -> Option<&str> {
        self.failed.as_deref()
    }

    fn fail(&mut self, error: ScriptError) {
        if self.failed.is_none() {
            self.failed = Some(error.message().into());
        }
    }

    fn call_handler(&mut self, handler: &str, args: HandlerArgs) -> Result<(), ScriptError> {
        let LuaApp {
            lua, executor, on, ..
        } = self;
        let armed: Result<bool, ScriptError> = lua.enter(|ctx| {
            (|| {
                let table = ctx.fetch(on);
                let handler_key = Value::String(ctx.intern(handler.as_bytes()));
                let function = match table.get(ctx, handler_key) {
                    Value::Function(f) => f,
                    _ => return Ok(false),
                };
                ctx.fetch(executor).restart(ctx, function, Variadic(args.into_values(ctx)));
                Ok(true)
            })()
        });
        match armed {
            Err(e) => Err(e),
            Ok(false) => Ok(()),
            Ok(true) => lua
                .execute::<()>(executor)
                .map_err(|e| ScriptError::Runtime(e.to_string())),
        }
    }

    fn render_call(&mut self, list: DrawList) -> Result<(), ScriptError> {
        let LuaApp {
            lua,
            executor,
            on,
            budget,
            ..
        } = self;
        let armed: Result<bool, ScriptError> = lua.enter(|ctx| {
            (|| {
                let table = ctx.fetch(on);
                let function = match table.get(ctx, "render") {
                    Value::Function(f) => f,
                    _ => {
                        return Err(ScriptError::Runtime(
                            "app has no on.render handler".into(),
                        ))
                    }
                };
                let ctx_module = build_ctx_module(ctx, list, budget.draw_commands);
                ctx.fetch(executor).restart(ctx, function, (ctx_module,));
                Ok(true)
            })()
        });
        match armed {
            Err(e) => Err(e),
            Ok(true) => lua
                .execute::<()>(executor)
                .map_err(|e| ScriptError::Runtime(e.to_string())),
            Ok(false) => Ok(()),
        }
    }
}

impl App for LuaApp {
    fn on_event(&mut self, event: &Event, ctx: &Ctx, out: &mut AppOut) {
        if self.failed.is_some() {
            return;
        }
        *self.sys_state.borrow_mut() = sys_from_ctx(ctx);
        let result = match event {
            Event::Touch { phase, x, y } => self.call_handler(
                "touch",
                HandlerArgs::Touch {
                    x: *x,
                    y: *y,
                    phase: touch_phase_str(phase),
                },
            ),
            Event::Button { button, down } => self.call_handler(
                "button",
                HandlerArgs::Button {
                    name: button_str(button),
                    down: *down,
                },
            ),
            Event::Wake(reason) => self.call_handler(
                "wake",
                HandlerArgs::Wake {
                    reason: wake_reason_str(reason),
                },
            ),
        };
        if let Err(e) = result {
            self.fail(e);
        }
        if self.ui_state.borrow().dirty {
            out.request(self.ui_state.borrow().mode);
        }
        self.ui_state.borrow_mut().dirty = false;
    }

    fn render(&mut self, canvas: &mut Canvas, ctx: &Ctx) {
        if let Some(message) = &self.failed {
            draw_error_card(canvas, message);
            return;
        }
        *self.sys_state.borrow_mut() = sys_from_ctx(ctx);
        let list: DrawList = Rc::new(RefCell::new(Vec::new()));
        if let Err(e) = self.render_call(list.clone()) {
            self.fail(e);
            draw_error_card(canvas, self.failed.as_deref().unwrap_or("unknown"));
            return;
        }
        let cmds = list.borrow();
        for cmd in cmds.iter() {
            canvas.apply(cmd);
        }
    }
}

enum HandlerArgs {
    Touch { x: u16, y: u16, phase: &'static str },
    Button { name: &'static str, down: bool },
    Wake { reason: &'static str },
}

impl HandlerArgs {
    fn into_values<'gc>(self, ctx: Context<'gc>) -> Vec<Value<'gc>> {
        match self {
            Self::Touch { x, y, phase } => vec![
                Value::Integer(x as i64),
                Value::Integer(y as i64),
                ctx.intern(phase.as_bytes()).into_value(ctx),
            ],
            Self::Button { name, down } => vec![
                ctx.intern(name.as_bytes()).into_value(ctx),
                Value::Boolean(down),
            ],
            Self::Wake { reason } => vec![ctx.intern(reason.as_bytes()).into_value(ctx)],
        }
    }
}

fn install_global<'gc, V: IntoValue<'gc>>(
    ctx: Context<'gc>,
    name: &'static str,
    value: V,
) -> Result<(), ScriptError> {
    ctx.set_global(name, value)
        .map(|_| ())
        .map_err(|_| ScriptError::Runtime(format!("cannot set global {name}")))
}

fn arm_manifest<'gc>(
    ctx: Context<'gc>,
    executor: &StashedExecutor,
    manifest_src: &str,
) -> Result<(), ScriptError> {
    let closure = Closure::load(ctx, Some("manifest.lua"), manifest_src.as_bytes())
        .map_err(|_| ScriptError::Manifest("manifest.lua parse error".into()))?;
    let capture = Callback::from_fn(&ctx, |ctx, _exec, mut stack| {
        let value = stack.pop_front();
        ctx.set_global("__minios_manifest", value)
            .map_err(|_| "cannot store manifest".into_value(ctx))?;
        Ok(CallbackReturn::Return)
    });
    let composed = Function::compose(&ctx, [closure.into(), capture.into()]);
    ctx.fetch(executor).restart(ctx, composed, ());
    Ok(())
}

fn read_manifest(lua: &mut Lua) -> Result<Manifest, ScriptError> {
    let result: Result<Manifest, ScriptError> = lua.enter(|ctx| {
        (|| {
            let table = match ctx.get_global("__minios_manifest") {
                Value::Table(t) => t,
                _ => {
                    return Err(ScriptError::Manifest(
                        "manifest.lua must return a table".into(),
                    ))
                }
            };
            let id = required_field(ctx, table, "id")?;
            let name = required_field(ctx, table, "name")?;
            let version = required_field(ctx, table, "version")?;
            let entry = required_field(ctx, table, "entry")?;
            let mut uses = Vec::new();
            if let Value::Table(uses_table) = table.get(ctx, "uses") {
                for i in 1..=64 {
                    match uses_table.get(ctx, i as i64) {
                        Value::String(s) => uses.push(s.to_str_lossy().into_owned()),
                        _ => break,
                    }
                }
            }
            Ok(Manifest {
                id,
                name,
                version,
                entry,
                uses,
            })
        })()
    });
    result
}

fn required_field<'gc>(
    _ctx: Context<'gc>,
    table: Table<'gc>,
    key: &'static str,
) -> Result<String, ScriptError> {
    match table.get(_ctx, key) {
        Value::String(s) => Ok(s.to_str_lossy().into_owned()),
        _ => Err(ScriptError::Manifest(format!(
            "manifest field {key} must be a string"
        ))),
    }
}

fn build_ui_module<'gc>(
    ctx: Context<'gc>,
    state: Rc<RefCell<UiState>>,
    screen_w: u16,
    screen_h: u16,
) -> Table<'gc> {
    let ui = Table::new(&ctx);
    let _ = ui.set(ctx, "width", screen_w as i64);
    let _ = ui.set(ctx, "height", screen_h as i64);
    let invalidate = Callback::from_fn(&ctx, move |ctx, _exec, mut stack| {
        let (mode,): (String,) = stack.consume(ctx)?;
        let mode = match mode.as_str() {
            "full" => RefreshMode::FullMono,
            "gray" => RefreshMode::FullGray,
            "partial" => RefreshMode::Partial,
            other => {
                return Err(format!("ui.invalidate: unknown mode {other}")
                    .into_value(ctx)
                    .into())
            }
        };
        let mut st = state.borrow_mut();
        st.dirty = true;
        st.mode = mode;
        Ok(CallbackReturn::Return)
    });
    let _ = ui.set(ctx, "invalidate", Value::Function(invalidate.into()));
    ui
}

fn sys_i64_getter<'gc, F>(ctx: Context<'gc>, state: Rc<RefCell<SysState>>, f: F) -> Callback<'gc>
where
    F: 'static + Fn(&SysState) -> i64,
{
    Callback::from_fn(&ctx, move |ctx, _exec, mut stack| {
        stack.clear();
        let value = f(&state.borrow());
        stack.replace(ctx, value);
        Ok(CallbackReturn::Return)
    })
}

fn sys_bool_getter<'gc, F>(ctx: Context<'gc>, state: Rc<RefCell<SysState>>, f: F) -> Callback<'gc>
where
    F: 'static + Fn(&SysState) -> bool,
{
    Callback::from_fn(&ctx, move |ctx, _exec, mut stack| {
        stack.clear();
        let value = f(&state.borrow());
        stack.replace(ctx, value);
        Ok(CallbackReturn::Return)
    })
}

fn sys_str_getter<'gc, F>(ctx: Context<'gc>, state: Rc<RefCell<SysState>>, f: F) -> Callback<'gc>
where
    F: 'static + Fn(&SysState) -> &'static str,
{
    Callback::from_fn(&ctx, move |ctx, _exec, mut stack| {
        stack.clear();
        let value = f(&state.borrow());
        stack.replace(ctx, value);
        Ok(CallbackReturn::Return)
    })
}

fn build_sys_module<'gc>(ctx: Context<'gc>, state: Rc<RefCell<SysState>>) -> Table<'gc> {
    let sys = Table::new(&ctx);
    let s = state.clone();
    let _ = sys.set(
        ctx,
        "battery_percent",
        Value::Function(sys_i64_getter(ctx, s, |st| st.battery_percent as i64).into()),
    );
    let s = state.clone();
    let _ = sys.set(
        ctx,
        "battery_charging",
        Value::Function(sys_bool_getter(ctx, s, |st| st.battery_charging).into()),
    );
    let s = state.clone();
    let _ = sys.set(
        ctx,
        "uptime_s",
        Value::Function(sys_i64_getter(ctx, s, |st| st.uptime_s as i64).into()),
    );
    let s = state.clone();
    let _ = sys.set(
        ctx,
        "sleep_in_s",
        Value::Function(sys_i64_getter(ctx, s, |st| st.sleep_in_s as i64).into()),
    );
    let s = state.clone();
    let _ = sys.set(
        ctx,
        "refreshes",
        Value::Function(sys_i64_getter(ctx, s, |st| st.refreshes as i64).into()),
    );
    let s = state.clone();
    let _ = sys.set(
        ctx,
        "partials_since_full",
        Value::Function(sys_i64_getter(ctx, s, |st| st.partials_since_full as i64).into()),
    );
    let s = state.clone();
    let _ = sys.set(
        ctx,
        "last_mode",
        Value::Function(sys_str_getter(ctx, s, |st| refresh_mode_str(st.last_mode)).into()),
    );
    let s = state.clone();
    let _ = sys.set(
        ctx,
        "last_refresh_ms",
        Value::Function(sys_i64_getter(ctx, s, |st| st.last_refresh_ms as i64).into()),
    );
    sys
}

fn build_ctx_module<'gc>(ctx: Context<'gc>, list: DrawList, cap: usize) -> Table<'gc> {
    let module = Table::new(&ctx);

    let l = list.clone();
    let clear = Callback::from_fn(&ctx, move |ctx, _exec, mut stack| {
        let (_, color): (Value, String) = stack.consume(ctx)?;
        let gray = color_value(ctx, &color)?;
        push_cmd(ctx, &l, cap, DrawCmd::Clear { gray })
    });
    let _ = module.set(ctx, "clear", Value::Function(clear.into()));

    let l = list.clone();
    let line = Callback::from_fn(&ctx, move |ctx, _exec, mut stack| {
        let (_, x0, y0, x1, y1, color): (Value, i64, i64, i64, i64, String) =
            stack.consume(ctx)?;
        let gray = color_value(ctx, &color)?;
        push_cmd(
            ctx,
            &l,
            cap,
            DrawCmd::Line {
                x0: x0 as i32,
                y0: y0 as i32,
                x1: x1 as i32,
                y1: y1 as i32,
                gray,
            },
        )
    });
    let _ = module.set(ctx, "line", Value::Function(line.into()));

    let l = list.clone();
    let rect_fill = Callback::from_fn(&ctx, move |ctx, _exec, mut stack| {
        let (_, x, y, w, h, color): (Value, i64, i64, i64, i64, String) = stack.consume(ctx)?;
        let gray = color_value(ctx, &color)?;
        push_cmd(
            ctx,
            &l,
            cap,
            DrawCmd::RectFill {
                x: x as i32,
                y: y as i32,
                w: w as i32,
                h: h as i32,
                gray,
            },
        )
    });
    let _ = module.set(ctx, "rect_fill", Value::Function(rect_fill.into()));

    let l = list.clone();
    let rect_stroke = Callback::from_fn(&ctx, move |ctx, _exec, mut stack| {
        let (_, x, y, w, h, color): (Value, i64, i64, i64, i64, String) = stack.consume(ctx)?;
        let gray = color_value(ctx, &color)?;
        push_cmd(
            ctx,
            &l,
            cap,
            DrawCmd::RectStroke {
                x: x as i32,
                y: y as i32,
                w: w as i32,
                h: h as i32,
                gray,
            },
        )
    });
    let _ = module.set(ctx, "rect_stroke", Value::Function(rect_stroke.into()));

    let l = list.clone();
    let circle_fill = Callback::from_fn(&ctx, move |ctx, _exec, mut stack| {
        let (_, cx, cy, r, color): (Value, i64, i64, i64, String) = stack.consume(ctx)?;
        let gray = color_value(ctx, &color)?;
        push_cmd(
            ctx,
            &l,
            cap,
            DrawCmd::CircleFill {
                cx: cx as i32,
                cy: cy as i32,
                r: r as i32,
                gray,
            },
        )
    });
    let _ = module.set(ctx, "circle_fill", Value::Function(circle_fill.into()));

    let l = list.clone();
    let circle_stroke = Callback::from_fn(&ctx, move |ctx, _exec, mut stack| {
        let (_, cx, cy, r, color): (Value, i64, i64, i64, String) = stack.consume(ctx)?;
        let gray = color_value(ctx, &color)?;
        push_cmd(
            ctx,
            &l,
            cap,
            DrawCmd::CircleStroke {
                cx: cx as i32,
                cy: cy as i32,
                r: r as i32,
                gray,
            },
        )
    });
    let _ = module.set(ctx, "circle_stroke", Value::Function(circle_stroke.into()));

    let l = list.clone();
    let text = Callback::from_fn(&ctx, move |ctx, _exec, mut stack| {
        let (_, x, y, s, color, scale): (Value, i64, i64, String, String, i64) =
            stack.consume(ctx)?;
        let gray = color_value(ctx, &color)?;
        push_cmd(
            ctx,
            &l,
            cap,
            DrawCmd::Text {
                x: x as i32,
                y: y as i32,
                text: s,
                gray,
                scale: scale as i32,
            },
        )
    });
    let _ = module.set(ctx, "text", Value::Function(text.into()));

    module
}

fn push_cmd<'gc>(
    ctx: Context<'gc>,
    list: &DrawList,
    cap: usize,
    cmd: DrawCmd,
) -> Result<CallbackReturn<'gc>, LuaError<'gc>> {
    let mut l = list.borrow_mut();
    if l.len() >= cap {
        return Err("draw budget exceeded".into_value(ctx).into());
    }
    l.push(cmd);
    Ok(CallbackReturn::Return)
}

fn color_value<'gc>(ctx: Context<'gc>, name: &str) -> Result<u8, LuaError<'gc>> {
    match name {
        "black" => Ok(BLACK),
        "dark" => Ok(minios_gfx::DARK),
        "gray" => Ok(GRAY),
        "light" => Ok(minios_gfx::LIGHT),
        "white" => Ok(WHITE),
        other => Err(format!("unknown color {other}").into_value(ctx).into()),
    }
}

fn sys_from_ctx(ctx: &Ctx) -> SysState {
    SysState {
        battery_percent: ctx.battery.percent,
        battery_charging: ctx.battery.charging,
        uptime_s: ctx.now_ms / 1000,
        sleep_in_s: ctx.idle_ms_left / 1000,
        refreshes: ctx.refreshes,
        partials_since_full: ctx.partials_since_full,
        last_mode: ctx.last_mode,
        last_refresh_ms: ctx.last_refresh_ms,
    }
}

fn touch_phase_str(phase: &TouchPhase) -> &'static str {
    match phase {
        TouchPhase::Down => "down",
        TouchPhase::Move => "move",
        TouchPhase::Up => "up",
    }
}

fn button_str(button: &Button) -> &'static str {
    match button {
        Button::Up => "up",
        Button::Down => "down",
        Button::Ai => "ai",
    }
}

fn wake_reason_str(reason: &WakeReason) -> &'static str {
    match reason {
        WakeReason::Touch => "touch",
        WakeReason::Button => "button",
        WakeReason::Timer => "timer",
    }
}

fn refresh_mode_str(mode: RefreshMode) -> &'static str {
    match mode {
        RefreshMode::FullMono => "full mono",
        RefreshMode::FullGray => "full gray",
        RefreshMode::Partial => "partial",
    }
}

fn draw_error_card(canvas: &mut Canvas, message: &str) {
    canvas.clear(WHITE);
    canvas.rect_fill(0, 0, canvas.width() as i32, 8, BLACK);
    canvas.text(24, 24, "App error", BLACK, 4);
    canvas.text(24, 72, "the app stopped; the os is fine", GRAY, 2);
    canvas.line(24, 104, canvas.width() as i32 - 24, 104, BLACK);
    let mut y = 120;
    for line in wrap_text(message, 46) {
        canvas.text(24, y, &line, BLACK, 2);
        y += 24;
        if y > 440 {
            break;
        }
    }
}

fn wrap_text(text: &str, width: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in text.split(' ') {
        if !line.is_empty() && line.chars().count() + word.chars().count() + 1 > width {
            lines.push(core::mem::take(&mut line));
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(word);
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    const MANIFEST: &str = include_str!("../../../apps/launcher/manifest.lua");

    fn test_budget() -> Budget {
        Budget {
            fuel: 100_000,
            heap_bytes: 1024 * 1024,
            draw_commands: 20_000,
        }
    }

    fn test_ctx() -> Ctx {
        Ctx {
            now_ms: 5_000,
            battery: minios_hal::Battery {
                percent: 76,
                charging: true,
                millivolts: 3900,
            },
            refreshes: 3,
            partials_since_full: 1,
            last_mode: RefreshMode::Partial,
            last_refresh_ms: 260,
            idle_ms_left: 9_000,
        }
    }

    #[test]
    fn loads_manifest() {
        let app = LuaApp::new(
            MANIFEST,
            "function on.render(c) end",
            800,
            480,
            test_budget(),
        )
        .unwrap();
        assert_eq!(app.manifest().id, "minios.launcher");
        assert_eq!(app.manifest().name, "Launcher");
        assert_eq!(app.manifest().uses.len(), 2);
    }

    #[test]
    fn renders_from_lua() {
        let entry = r#"
            local drawn = false
            function on.render(c)
              c:clear("black")
              c:rect_fill(10, 10, 5, 5, "white")
              c:text(20, 20, "hi", "white", 2)
              drawn = true
            end
        "#;
        let mut app =
            LuaApp::new(MANIFEST, entry, 100, 100, test_budget()).unwrap();
        let mut canvas = Canvas::new(100, 100);
        app.render(&mut canvas, &test_ctx());
        assert_eq!(canvas.get(0, 0), BLACK);
        assert_eq!(canvas.get(12, 12), WHITE);
        assert!(app.failed_message().is_none());
    }

    #[test]
    fn events_flow_through_lua() {
        let entry = r#"
            local hits = 0
            function on.touch(x, y, phase)
              hits = hits + 1
            end
            function on.button(name, down)
              if name == "ai" and down then
                ui.invalidate("gray")
              end
            end
            function on.render(c)
              c:clear("white")
              c:text(0, 0, hits, "black", 1)
            end
        "#;
        let mut app = LuaApp::new(MANIFEST, entry, 100, 100, test_budget()).unwrap();
        let mut out = AppOut::default();
        let ctx = test_ctx();
        app.on_event(
            &Event::Touch {
                phase: TouchPhase::Down,
                x: 10,
                y: 10,
            },
            &ctx,
            &mut out,
        );
        assert!(
            !out.dirty,
            "touch must not invalidate; failed: {:?}",
            app.failed_message()
        );
        app.on_event(
            &Event::Button {
                button: Button::Ai,
                down: true,
            },
            &ctx,
            &mut out,
        );
        assert!(
            out.dirty,
            "ai button must invalidate; failed: {:?}",
            app.failed_message()
        );
        assert_eq!(out.mode, RefreshMode::FullGray);
    }

    #[test]
    fn budget_kills_app_into_error_card() {
        let entry = r#"
            function on.render(c)
              for i = 1, 100 do
                c:rect_fill(i, i, 4, 4, "black")
              end
            end
        "#;
        let budget = Budget {
            fuel: 100_000,
            heap_bytes: 1024 * 1024,
            draw_commands: 10,
        };
        let mut app = LuaApp::new(MANIFEST, entry, 100, 100, budget).unwrap();
        let mut canvas = Canvas::new(100, 100);
        app.render(&mut canvas, &test_ctx());
        assert!(app.failed_message().is_some());
        assert!(canvas.get(0, 16) == WHITE);
        assert!(canvas.get(0, 0) == BLACK);
    }

    #[test]
    fn runtime_error_kills_app() {
        let entry = "function on.render(c) boom() end";
        let mut app = LuaApp::new(MANIFEST, entry, 100, 100, test_budget()).unwrap();
        let mut canvas = Canvas::new(100, 100);
        app.render(&mut canvas, &test_ctx());
        assert!(app.failed_message().is_some());
    }
}
