#![no_std]
extern crate alloc;

use alloc::vec::Vec;
use minios_eink::RefreshMode;
use minios_gfx::{Plane2, Rect};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TouchPhase {
    Down,
    Move,
    Up,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Up,
    Down,
    Ai,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WakeReason {
    Touch,
    Button,
    Timer,
}

#[derive(Clone, Copy, Debug)]
pub enum Event {
    Touch { phase: TouchPhase, x: u16, y: u16 },
    Button { button: Button, down: bool },
    Wake(WakeReason),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Battery {
    pub percent: u8,
    pub charging: bool,
    pub millivolts: u16,
}

pub trait Hal {
    fn now_ms(&self) -> u64;
    fn clock_s(&self) -> u32;
    fn poll(&mut self, events: &mut Vec<Event>);
    fn battery(&mut self) -> Battery;
    fn refresh(&mut self, plane: &Plane2, rect: Rect, mode: RefreshMode);
    fn enter_sleep(&mut self);
}
