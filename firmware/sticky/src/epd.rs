use alloc::vec::Vec;

use esp_hal::gpio::{Input, Output};
use esp_hal::spi::master::{Address, Command, DataMode, Spi};
use esp_hal::time::{Duration, Instant};

use minios_eink::RefreshMode;
use minios_gfx::{Plane2, Rect};

pub const W: usize = 800;
pub const H: usize = 480;
const MONO_LEN: usize = W * H / 8;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Controller {
    Uc8179,
    Ssd1677,
    Ssd2677,
}

#[derive(Debug)]
pub enum EpdError {
    Probe,
    BusyTimeout,
}

const LUT_VCOM: [u8; 42] = [
    0x26, 0x0F, 0x18, 0x18, 0x14, 0x01, 0x00, 0x0A, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
];

const LUT_WW: [u8; 42] = [
    0x55, 0x06, 0x0C, 0x17, 0x02, 0x01, 0x2A, 0x02, 0x1C, 0x02, 0x0D, 0x01, 0x80, 0x02, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
];

const LUT_KW: [u8; 42] = [
    0x55, 0x06, 0x0C, 0x17, 0x02, 0x01, 0x2A, 0x02, 0x1C, 0x02, 0x0D, 0x01, 0x80, 0x02, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
];

const LUT_WK: [u8; 42] = [
    0xAA, 0x06, 0x0C, 0x17, 0x02, 0x01, 0x15, 0x02, 0x1C, 0x02, 0x0D, 0x01, 0x40, 0x02, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
];

const LUT_KK: [u8; 42] = [
    0xAA, 0x06, 0x0C, 0x17, 0x02, 0x01, 0x15, 0x02, 0x1C, 0x02, 0x0D, 0x01, 0x40, 0x02, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
];

type PanelSpi<'d> = Spi<'d, esp_hal::Blocking>;

fn raw_cmd(spi: &mut PanelSpi, dc: &mut Output, cs: &mut Output, command: u8) -> Result<(), EpdError> {
    cs.set_low();
    dc.set_low();
    let r = spi.write(&[command]);
    cs.set_high();
    r.map_err(|_| EpdError::Probe)
}

fn raw_stream(
    spi: &mut PanelSpi,
    dc: &mut Output,
    cs: &mut Output,
    bytes: &[u8],
) -> Result<(), EpdError> {
    cs.set_low();
    dc.set_high();
    for chunk in bytes.chunks(1024) {
        if spi.write(chunk).is_err() {
            cs.set_high();
            return Err(EpdError::Probe);
        }
    }
    cs.set_high();
    Ok(())
}

pub struct Epd<'d> {
    spi: PanelSpi<'d>,
    dc: Output<'d>,
    rst: Output<'d>,
    cs: Output<'d>,
    busy: Input<'d>,
    controller: Controller,
    active_mode: Option<RefreshMode>,
    current: Vec<u8>,
    previous: Vec<u8>,
}

impl<'d> Epd<'d> {
    pub fn new(
        spi: PanelSpi<'d>,
        dc: Output<'d>,
        rst: Output<'d>,
        cs: Output<'d>,
        busy: Input<'d>,
    ) -> Result<(Self, Controller), EpdError> {
        let controller = Controller::Uc8179;
        let mut panel = Self {
            spi,
            dc,
            rst,
            cs,
            busy,
            controller,
            active_mode: None,
            current: alloc::vec![0xFF; MONO_LEN],
            previous: alloc::vec![0xFF; MONO_LEN],
        };
        let mut id = [0u8; 1];
        panel.reset_raw(20, 10);
        panel.cs.set_low();
        let _ = panel.spi.half_duplex_read(
            DataMode::Single,
            Command::_8Bit(0x70, DataMode::Single),
            Address::None,
            0,
            &mut id,
        );
        panel.cs.set_high();
        esp_println::println!("epd: psd read 0x{:02X}, using {:?}", id[0], controller);
        Ok((panel, controller))
    }

    fn reset_raw(&mut self, low_ms: u32, high_ms: u32) {
        self.rst.set_low();
        spin_ms(low_ms);
        self.rst.set_high();
        spin_ms(high_ms);
    }

    fn reset(&mut self) {
        self.reset_raw(20, 10);
    }

    fn is_busy(&self) -> bool {
        self.busy.is_high()
    }

    fn wait_ready(&mut self) -> Result<(), EpdError> {
        let start = Instant::now();
        let mut next_log = 0u64;
        while self.is_busy() {
            let elapsed = start.elapsed().as_millis();
            if elapsed >= next_log {
                esp_println::println!(
                    "busy t={} raw={}",
                    elapsed,
                    self.busy.is_high() as u8
                );
                next_log += 500;
            }
            if start.elapsed() > Duration::from_millis(30_000) {
                return Err(EpdError::BusyTimeout);
            }
        }
        Ok(())
    }

    fn cmd(&mut self, command: u8) -> Result<(), EpdError> {
        self.cs.set_low();
        self.dc.set_low();
        let r = self.spi.write(&[command]);
        self.cs.set_high();
        r.map_err(|_| EpdError::Probe)
    }

    fn data(&mut self, bytes: &[u8]) -> Result<(), EpdError> {
        self.cs.set_low();
        self.dc.set_high();
        let r = self.spi.write(bytes);
        self.cs.set_high();
        r.map_err(|_| EpdError::Probe)
    }

    fn data_stream(&mut self, bytes: &[u8]) -> Result<(), EpdError> {
        self.cs.set_low();
        self.dc.set_high();
        for chunk in bytes.chunks(1024) {
            if self.spi.write(chunk).is_err() {
                self.cs.set_high();
                return Err(EpdError::Probe);
            }
        }
        self.cs.set_high();
        Ok(())
    }

    fn reg8(&mut self, command: u8, value: u8) -> Result<(), EpdError> {
        self.cmd(command)?;
        self.data(&[value])
    }

    fn prepare(&mut self, mode: RefreshMode) -> Result<(), EpdError> {
        if self.active_mode == Some(mode) {
            return Ok(());
        }
        self.init_uc8179(mode)?;
        self.active_mode = Some(mode);
        Ok(())
    }

    fn init_uc8179(&mut self, mode: RefreshMode) -> Result<(), EpdError> {
        if mode == RefreshMode::Partial {
            self.reset();
            self.wait_ready()?;
            self.reg8(0x00, 0x1F)?;
            self.cmd(0x04)?;
            spin_ms(100);
            self.wait_ready()?;
            self.reg8(0xE0, 0x02)?;
            self.reg8(0xE5, 0x6E)?;
            return Ok(());
        }

        self.reset();
        self.wait_ready()?;
        esp_println::println!("init: post-reset raw={}", self.busy.is_high() as u8);
        self.cmd(0x01)?;
        self.data(&[0x07, 0x17, 0x3F, 0x3F, 0x09])?;
        self.reg8(0x30, 0x06)?;
        self.reg8(0x82, 0x16)?;
        self.cmd(0x06)?;
        self.data(&[0x17, 0x17, 0x28, 0x17])?;
        esp_println::println!("init: pre-pwron raw={}", self.busy.is_high() as u8);
        self.cmd(0x04)?;
        spin_ms(100);
        self.wait_ready()?;
        esp_println::println!("init: pwron ok raw={}", self.busy.is_high() as u8);
        self.reg8(0x00, 0x3F)?;
        self.cmd(0x61)?;
        self.data(&[0x03, 0x20, 0x01, 0xE0])?;
        self.cmd(0x50)?;
        self.data(&[0x10, 0x07])?;

        let luts: [(u8, &[u8; 42]); 5] = [
            (0x20, &LUT_VCOM),
            (0x21, &LUT_WW),
            (0x22, &LUT_KW),
            (0x23, &LUT_WK),
            (0x24, &LUT_KK),
        ];
        for (command, lut) in luts {
            self.wait_ready()?;
            self.cmd(command)?;
            self.data(lut)?;
        }
        esp_println::println!("init: luts loaded");
        Ok(())
    }

    fn window_uc8179(&mut self) -> Result<(), EpdError> {
        self.cmd(0x50)?;
        self.data(&[0xA9, 0x07])?;
        self.cmd(0x91)?;
        self.cmd(0x90)?;
        self.data(&[0x00, 0x00, 0x03, 0x1F, 0x00, 0x00, 0x01, 0xDF, 0x01])
    }

    fn build_mono(&mut self, plane: &Plane2) {
        self.current.fill(0xFF);
        for y in 0..H {
            let wire_row = (H - 1 - y) * (W / 8);
            for x in 0..W {
                if plane.get(x as u16, y as u16) < 2 {
                    let i = wire_row + x / 8;
                    self.current[i] &= !(0x80 >> (x & 7));
                }
            }
        }
    }

    pub fn refresh(
        &mut self,
        plane: &Plane2,
        _rect: Rect,
        mode: RefreshMode,
    ) -> Result<(), EpdError> {
        let mode = if mode == RefreshMode::FullGray {
            RefreshMode::FullMono
        } else {
            mode
        };
        self.prepare(mode)?;
        self.build_mono(plane);
        self.window_uc8179()?;
        let start = Instant::now();
        {
            let Self {
                spi,
                dc,
                cs,
                current,
                previous,
                ..
            } = self;
            match mode {
                RefreshMode::Partial => {
                    raw_cmd(spi, dc, cs, 0x10)?;
                    raw_stream(spi, dc, cs, previous)?;
                    raw_cmd(spi, dc, cs, 0x13)?;
                    raw_stream(spi, dc, cs, current)?;
                    raw_cmd(spi, dc, cs, 0x12)?;
                }
                _ => {
                    raw_cmd(spi, dc, cs, 0x10)?;
                    raw_stream(spi, dc, cs, current)?;
                    raw_cmd(spi, dc, cs, 0x13)?;
                    raw_stream(spi, dc, cs, current)?;
                    raw_cmd(spi, dc, cs, 0x12)?;
                }
            }
        }
        spin_ms(1);
        self.wait_ready()?;
        esp_println::println!("refresh {:?} took {}ms", mode, start.elapsed().as_millis());
        self.previous.copy_from_slice(&self.current);
        Ok(())
    }

    pub fn standby(&mut self) -> Result<(), EpdError> {
        self.cmd(0x50)?;
        self.data(&[0xF7])?;
        self.cmd(0x02)?;
        self.wait_ready()?;
        self.reg8(0x07, 0xA5)?;
        self.active_mode = None;
        Ok(())
    }
}

fn spin_ms(ms: u32) {
    let start = Instant::now();
    while start.elapsed() < Duration::from_millis(ms as u64) {}
}
