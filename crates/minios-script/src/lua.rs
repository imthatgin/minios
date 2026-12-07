use std::cell::RefCell;
use std::rc::Rc;

use alloc::{format, string::String, string::ToString, vec, vec::Vec};

use minios_eink::RefreshMode;
use minios_gfx::{Canvas, DrawCmd, Font, FontSet, BLACK, GRAY, WHITE};
use minios_hal::{Button, Event, TouchPhase, WakeReason};
use minios_kernel::{App, AppOut, Ctx};

use piccolo::{
    Callback, CallbackReturn, Closure, Context, Error as LuaError, Executor, Function, IntoValue,
    Lua, Stack, StashedExecutor, StashedTable, Table, Value, Variadic,
};

use crate::{Budget, Manifest, ScriptError};

const CLOCK_BASE_S: u64 = 10 * 3600 + 8 * 60;
const SECONDS_PER_DAY: u64 = 86_400;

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
    clock_s: u32,
}

pub struct AppEnv {
    pub kit_src: &'static str,
    pub fonts: FontSet,
    pub screen_w: u16,
    pub screen_h: u16,
    pub budget: Budget,
}

pub struct LuaApp {
    lua: Lua,
    executor: StashedExecutor,
    on: StashedTable,
    ui_state: Rc<RefCell<UiState>>,
    sys_state: Rc<RefCell<SysState>>,
    budget: Budget,
    fonts: FontSet,
    failed: Option<String>,
    manifest: Manifest,
}

impl LuaApp {
    pub fn new(manifest_src: &str, entry_src: &str, env: AppEnv) -> Result<Self, ScriptError> {
        let AppEnv {
            kit_src,
            fonts,
            screen_w,
            screen_h,
            budget,
        } = env;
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
            clock_s: CLOCK_BASE_S as u32,
        }));

        let (executor, on) = {
            let ui = ui_state.clone();
            let sys = sys_state.clone();
            let fonts_for_modules = fonts.clone();
            let manifest_src = String::from(manifest_src);
            let armed = lua.enter(|ctx| {
                (|| {
                    let ui_module =
                        build_ui_module(ctx, ui, fonts_for_modules, screen_w, screen_h);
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

        if !kit_src.is_empty() {
            let armed: Result<(), ScriptError> = lua.enter(|ctx| {
                (|| {
                    let closure = Closure::load(ctx, Some("kit.lua"), kit_src.as_bytes())
                        .map_err(|_| ScriptError::Syntax("kit.lua parse error".into()))?;
                    ctx.fetch(&executor).restart(ctx, closure.into(), ());
                    Ok(())
                })()
            });
            armed?;
            lua.execute::<()>(&executor)
                .map_err(|e| ScriptError::Runtime(e.to_string()))?;
        }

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
            fonts,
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
            fonts,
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
                let ctx_module = build_ctx_module(ctx, list, budget.draw_commands, fonts);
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
            draw_error_card(canvas, message, &self.fonts);
            return;
        }
        *self.sys_state.borrow_mut() = sys_from_ctx(ctx);
        let list: DrawList = Rc::new(RefCell::new(Vec::new()));
        if let Err(e) = self.render_call(list.clone()) {
            self.fail(e);
            draw_error_card(
                canvas,
                self.failed.as_deref().unwrap_or("unknown"),
                &self.fonts,
            );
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
    fonts: FontSet,
    screen_w: u16,
    screen_h: u16,
) -> Table<'gc> {
    let ui = Table::new(&ctx);
    let width = Callback::from_fn(&ctx, move |ctx, _exec, mut stack| {
        stack.clear();
        stack.replace(ctx, screen_w as i64);
        Ok(CallbackReturn::Return)
    });
    let _ = ui.set(ctx, "width", Value::Function(width.into()));
    let height = Callback::from_fn(&ctx, move |ctx, _exec, mut stack| {
        stack.clear();
        stack.replace(ctx, screen_h as i64);
        Ok(CallbackReturn::Return)
    });
    let _ = ui.set(ctx, "height", Value::Function(height.into()));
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

    let fonts_for_width = fonts.clone();
    let text_width = Callback::from_fn(&ctx, move |ctx, _exec, mut stack| {
        let s = pop_string(ctx, &mut stack, "ui.text_width")?;
        let size = pop_number(ctx, &mut stack, "ui.text_width")?;
        let font = pop_style_font(ctx, &mut stack, &fonts_for_width)?;
        stack.clear();
        stack.replace(ctx, font.text_width(&s, size as f32) as f64);
        Ok(CallbackReturn::Return)
    });
    let _ = ui.set(ctx, "text_width", Value::Function(text_width.into()));

    let fonts_for_height = fonts;
    let text_height = Callback::from_fn(&ctx, move |ctx, _exec, mut stack| {
        let size = pop_number(ctx, &mut stack, "ui.text_height")?;
        stack.clear();
        stack.replace(ctx, fonts_for_height.regular.line_height(size as f32) as f64);
        Ok(CallbackReturn::Return)
    });
    let _ = ui.set(ctx, "text_height", Value::Function(text_height.into()));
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
    let s = state.clone();
    let _ = sys.set(
        ctx,
        "clock_s",
        Value::Function(sys_i64_getter(ctx, s, |st| st.clock_s as i64).into()),
    );
    sys
}

fn build_ctx_module<'gc>(
    ctx: Context<'gc>,
    list: DrawList,
    cap: usize,
    fonts: &FontSet,
) -> Table<'gc> {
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
    let fonts_for_text = fonts.clone();
    let text = Callback::from_fn(&ctx, move |ctx, _exec, mut stack| {
        stack.pop_front();
        let x = pop_number(ctx, &mut stack, "text x")?;
        let y = pop_number(ctx, &mut stack, "text y")?;
        let s = pop_string(ctx, &mut stack, "text content")?;
        let color = pop_string(ctx, &mut stack, "text color")?;
        let size = pop_number(ctx, &mut stack, "text size")?;
        let font = pop_style_font(ctx, &mut stack, &fonts_for_text)?;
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
                size: size as i32,
                font,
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
        clock_s: ((CLOCK_BASE_S + ctx.now_ms / 1000) % SECONDS_PER_DAY) as u32,
    }
}

fn pop_string<'gc>(
    ctx: Context<'gc>,
    stack: &mut Stack<'gc, '_>,
    what: &str,
) -> Result<String, LuaError<'gc>> {
    match stack.pop_front() {
        Value::String(s) => Ok(s.to_str_lossy().into_owned()),
        _ => Err(format!("minios: {what} expects a string").into_value(ctx).into()),
    }
}

fn pop_number<'gc>(
    ctx: Context<'gc>,
    stack: &mut Stack<'gc, '_>,
    what: &str,
) -> Result<f64, LuaError<'gc>> {
    match stack.pop_front() {
        Value::Integer(i) => Ok(i as f64),
        Value::Number(n) => Ok(n),
        _ => Err(format!("minios: {what} expects a number").into_value(ctx).into()),
    }
}

fn pop_style_font<'gc>(
    _ctx: Context<'gc>,
    stack: &mut Stack<'gc, '_>,
    fonts: &FontSet,
) -> Result<Font, LuaError<'gc>> {
    let font = match stack.pop_front() {
        Value::String(s) if s.to_str_lossy() == "bold" => fonts.bold.clone(),
        _ => fonts.regular.clone(),
    };
    Ok(font)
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

fn draw_error_card(canvas: &mut Canvas, message: &str, fonts: &FontSet) {
    canvas.clear(WHITE);
    canvas.rect_fill(0, 0, canvas.width() as i32, 6, BLACK);
    canvas.text_font(&fonts.bold, 24, 24, "App error", BLACK, 40.0);
    canvas.text_font(&fonts.regular, 24, 84, "the app stopped; the os is fine", GRAY, 18.0);
    canvas.line(24, 116, canvas.width() as i32 - 24, 116, BLACK);
    let mut y = 132;
    for line in wrap_text(message, 60) {
        canvas.text_font(&fonts.regular, 24, y, &line, BLACK, 18.0);
        y += 26;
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
    const KIT: &str = include_str!("../../../apps/lib/kit.lua");
    const REGULAR_FONT: &[u8] = include_bytes!("../../../assets/fonts/FiraSans-Regular.ttf");
    const BOLD_FONT: &[u8] = include_bytes!("../../../assets/fonts/FiraSans-Bold.ttf");

    fn test_env() -> AppEnv {
        AppEnv {
            kit_src: KIT,
            fonts: FontSet {
                regular: Font::from_bytes(REGULAR_FONT).expect("regular font"),
                bold: Font::from_bytes(BOLD_FONT).expect("bold font"),
            },
            screen_w: 800,
            screen_h: 480,
            budget: test_budget(),
        }
    }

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
        let app = LuaApp::new(MANIFEST, "function on.render(c) end", test_env()).unwrap();
        assert_eq!(app.manifest().id, "minios.launcher");
        assert_eq!(app.manifest().name, "Launcher");
        assert_eq!(app.manifest().uses.len(), 2);
    }

    #[test]
    fn clock_advances_with_uptime() {
        let entry = "function on.render(c) c:text(0, 0, \"\" .. sys.clock_s(), \"black\", 20) end";
        let mut app = LuaApp::new(MANIFEST, entry, test_env()).unwrap();
        let mut early = Canvas::new(400, 60);
        let mut late = Canvas::new(400, 60);
        let mut ctx = test_ctx();
        app.render(&mut early, &ctx);
        assert!(app.failed_message().is_none(), "{:?}", app.failed_message());
        ctx.now_ms += 3_600_000;
        app.render(&mut late, &ctx);
        let mut differs = false;
        'outer: for y in 0..40 {
            for x in 0..400 {
                if early.get(x, y) != late.get(x, y) {
                    differs = true;
                    break 'outer;
                }
            }
        }
        assert!(differs, "an hour of uptime must change the clock text");
    }

    #[test]
    fn renders_from_lua() {
        let entry = r#"
            local drawn = false
            function on.render(c)
              c:clear("black")
              c:rect_fill(10, 10, 5, 5, "white")
              c:text(20, 20, "hi", "white", 20)
              drawn = true
            end
        "#;
        let mut app = LuaApp::new(MANIFEST, entry, test_env()).unwrap();
        let mut canvas = Canvas::new(100, 100);
        app.render(&mut canvas, &test_ctx());
        assert!(app.failed_message().is_none(), "{:?}", app.failed_message());
        assert_eq!(canvas.get(0, 0), BLACK);
        assert_eq!(canvas.get(12, 12), WHITE);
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
              c:text(0, 0, hits, "black", 16)
            end
        "#;
        let mut app = LuaApp::new(MANIFEST, entry, test_env()).unwrap();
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
    fn kit_button_hit_and_invalidate() {
        let entry = r#"
            local page
            function on.render(c)
              page = kit.column{
                pad = 0,
                children = { kit.button{ text = "Go", id = "go", h = 40 } },
              }
              page:measure(ui.width())
              page:draw(c, 0, 0, ui.width())
            end
            function on.touch(x, y, phase)
              if phase == "up" and page and page:hit(x, y) == "go" then
                ui.invalidate("partial")
              end
            end
        "#;
        let mut app = LuaApp::new(MANIFEST, entry, test_env()).unwrap();
        let ctx = test_ctx();
        let mut canvas = Canvas::new(800, 480);
        app.render(&mut canvas, &ctx);
        assert!(app.failed_message().is_none(), "{:?}", app.failed_message());
        assert!(canvas.get(5, 20) == WHITE, "button interior should be white");
        assert!(canvas.get(0, 20) == BLACK, "button border should be inked");

        let mut out = AppOut::default();
        app.on_event(
            &Event::Touch {
                phase: TouchPhase::Up,
                x: 10,
                y: 20,
            },
            &ctx,
            &mut out,
        );
        assert!(
            out.dirty,
            "kit button tap must invalidate; failed: {:?}",
            app.failed_message()
        );
        assert_eq!(out.mode, RefreshMode::Partial);
    }

    #[test]
    fn kit_label_wraps_to_width() {
        let entry = r#"
            local page
            function on.render(c)
              page = kit.label{ text = "the quick brown fox jumps over the lazy dog", size = 18 }
              page:measure(200)
              page:draw(c, 0, 0, 200)
            end
        "#;
        let mut app = LuaApp::new(MANIFEST, entry, test_env()).unwrap();
        let ctx = test_ctx();
        let mut canvas = Canvas::new(800, 480);
        app.render(&mut canvas, &ctx);
        assert!(app.failed_message().is_none(), "{:?}", app.failed_message());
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
        let mut budget = test_budget();
        budget.draw_commands = 10;
        let mut env = test_env();
        env.budget = budget;
        let mut app = LuaApp::new(MANIFEST, entry, env).unwrap();
        let mut canvas = Canvas::new(100, 100);
        app.render(&mut canvas, &test_ctx());
        assert!(app.failed_message().is_some());
        assert!(canvas.get(0, 16) == WHITE);
        assert!(canvas.get(0, 0) == BLACK);
    }

    #[test]
    fn runtime_error_kills_app() {
        let entry = "function on.render(c) boom() end";
        let mut app = LuaApp::new(MANIFEST, entry, test_env()).unwrap();
        let mut canvas = Canvas::new(100, 100);
        app.render(&mut canvas, &test_ctx());
        assert!(app.failed_message().is_some());
    }
}
