use alloc::vec;
use alloc::vec::Vec;

use esp_hal::gpio::{Input, Output};
use esp_hal::spi::master::{Address, Command, DataMode, Spi};
use esp_hal::time::{Duration, Instant};

use minios_eink::RefreshMode;
use minios_gfx::{Plane2, Rect};

pub const W: usize = 800;
pub const H: usize = 480;
const MONO_LEN: usize = W * H / 8;
const FRAME_2BPP_LEN: usize = W * H / 4;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Controller {
    Ssd1677,
    Ssd2677,
}

#[derive(Debug)]
pub enum EpdError {
    Probe,
    BusyTimeout,
}

type PanelSpi<'d> = Spi<'d, esp_hal::Blocking>;

fn raw_cmd(spi: &mut PanelSpi, dc: &mut Output, cs: &mut Output, command: u8) -> Result<(), EpdError> {
    cs.set_low();
    dc.set_low();
    let r = spi.write(&[command]);
    cs.set_high();
    r.map_err(|_| EpdError::Probe)
}

fn raw_data(
    spi: &mut PanelSpi,
    dc: &mut Output,
    cs: &mut Output,
    bytes: &[u8],
) -> Result<(), EpdError> {
    cs.set_low();
    dc.set_high();
    let r = spi.write(bytes);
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

fn raw_reg8(
    spi: &mut PanelSpi,
    dc: &mut Output,
    cs: &mut Output,
    command: u8,
    value: u8,
) -> Result<(), EpdError> {
    raw_cmd(spi, dc, cs, command)?;
    raw_data(spi, dc, cs, &[value])
}

fn raw_window_1677(spi: &mut PanelSpi, dc: &mut Output, cs: &mut Output) -> Result<(), EpdError> {
    raw_cmd(spi, dc, cs, 0x44)?;
    raw_data(spi, dc, cs, &[0x1F, 0x03, 0x00, 0x00])?;
    raw_cmd(spi, dc, cs, 0x45)?;
    raw_data(spi, dc, cs, &[0x00, 0x00, 0xDF, 0x01])?;
    raw_cmd(spi, dc, cs, 0x4E)?;
    raw_data(spi, dc, cs, &[0x1F, 0x03])?;
    raw_cmd(spi, dc, cs, 0x4F)?;
    raw_data(spi, dc, cs, &[0x00, 0x00])
}

pub struct Epd<'d> {
    spi: PanelSpi<'d>,
    dc: Output<'d>,
    rst: Output<'d>,
    cs: Output<'d>,
    busy: Input<'d>,
    controller: Controller,
    busy_level: bool,
    busy_timeout: Duration,
    active_mode: Option<RefreshMode>,
    powered_2677: bool,
    current: Vec<u8>,
    previous: Vec<u8>,
    gray: Vec<u8>,
    dtm1: Vec<u8>,
    dtm2: Vec<u8>,
    stream: Vec<u8>,
}

impl<'d> Epd<'d> {
    pub fn new(
        spi: PanelSpi<'d>,
        dc: Output<'d>,
        rst: Output<'d>,
        cs: Output<'d>,
        busy: Input<'d>,
    ) -> Result<(Self, Controller), EpdError> {
        let mut panel = Self {
            spi,
            dc,
            rst,
            cs,
            busy,
            controller: Controller::Ssd1677,
            busy_level: true,
            busy_timeout: Duration::from_millis(8_000),
            active_mode: None,
            powered_2677: false,
            current: vec![0xFF; MONO_LEN],
            previous: vec![0xFF; MONO_LEN],
            gray: vec![0xFF; FRAME_2BPP_LEN],
            dtm1: vec![0xFF; MONO_LEN],
            dtm2: vec![0xFF; MONO_LEN],
            stream: vec![0x00; FRAME_2BPP_LEN],
        };
        let controller = panel.probe()?;
        panel.controller = controller;
        match controller {
            Controller::Ssd1677 => {
                panel.busy_level = true;
                panel.busy_timeout = Duration::from_millis(8_000);
            }
            Controller::Ssd2677 => {
                panel.busy_level = false;
                panel.busy_timeout = Duration::from_millis(30_000);
            }
        }
        Ok((panel, controller))
    }

    fn probe(&mut self) -> Result<Controller, EpdError> {
        self.reset_raw(20, 10);
        let mut id = [0u8; 1];
        self.cs.set_low();
        let ok = self.spi.half_duplex_read(
            DataMode::Single,
            Command::_8Bit(0x70, DataMode::Single),
            Address::None,
            0,
            &mut id,
        );
        self.cs.set_high();
        ok.map_err(|_| EpdError::Probe)?;
        esp_println::println!("epd probe: chip id 0x{:02X}", id[0]);
        if id[0] == 0x07 {
            Ok(Controller::Ssd2677)
        } else {
            Ok(Controller::Ssd1677)
        }
    }

    fn reset_raw(&mut self, low_ms: u32, high_ms: u32) {
        self.rst.set_low();
        spin_ms(low_ms);
        self.rst.set_high();
        spin_ms(high_ms);
    }

    fn reset(&mut self) {
        match self.controller {
            Controller::Ssd1677 => self.reset_raw(10, 10),
            Controller::Ssd2677 => self.reset_raw(20, 10),
        }
    }

    fn is_busy(&self) -> bool {
        if self.busy_level {
            self.busy.is_high()
        } else {
            self.busy.is_low()
        }
    }

    fn wait_ready(&mut self) -> Result<(), EpdError> {
        let start = Instant::now();
        while self.is_busy() {
            if start.elapsed() > self.busy_timeout {
                return Err(EpdError::BusyTimeout);
            }
        }
        Ok(())
    }

    fn cmd(&mut self, command: u8) -> Result<(), EpdError> {
        raw_cmd(&mut self.spi, &mut self.dc, &mut self.cs, command)
    }

    fn data(&mut self, bytes: &[u8]) -> Result<(), EpdError> {
        raw_data(&mut self.spi, &mut self.dc, &mut self.cs, bytes)
    }

    fn reg8(&mut self, command: u8, value: u8) -> Result<(), EpdError> {
        self.cmd(command)?;
        self.data(&[value])
    }

    fn prepare(&mut self, mode: RefreshMode) -> Result<(), EpdError> {
        if self.active_mode == Some(mode) {
            return Ok(());
        }
        match self.controller {
            Controller::Ssd1677 => self.init_1677(mode),
            Controller::Ssd2677 => self.init_2677(),
        }?;
        self.active_mode = Some(mode);
        self.powered_2677 = false;
        Ok(())
    }

    fn init_1677(&mut self, mode: RefreshMode) -> Result<(), EpdError> {
        let border = match mode {
            RefreshMode::FullGray => 0x00,
            RefreshMode::Partial => 0x80,
            RefreshMode::FullMono => 0x01,
        };
        if mode != RefreshMode::FullGray {
            self.reset();
            self.wait_ready()?;
        }
        if matches!(mode, RefreshMode::FullMono | RefreshMode::FullGray) {
            self.cmd(0x12)?;
            self.wait_ready()?;
        }
        self.reg8(0x18, 0x80)?;
        self.reg8(0x3C, border)?;
        self.cmd(0x0C)?;
        self.data(&[0xAE, 0xC7, 0xC3, 0xC0, 0x80])?;
        self.cmd(0x01)?;
        self.data(&[0xDF, 0x01, 0x02])?;
        self.reg8(0x11, 0x02)?;
        raw_window_1677(&mut self.spi, &mut self.dc, &mut self.cs)?;
        self.wait_ready()
    }

    fn init_2677(&mut self) -> Result<(), EpdError> {
        self.reset();
        self.wait_ready()?;
        self.cmd(0x00)?;
        self.data(&[0x2F, 0x0E])?;
        self.wait_ready()?;
        self.cmd(0x06)?;
        self.data(&[0x0F, 0x8B, 0x93, 0xC1])?;
        self.reg8(0xE7, 0xC1)?;
        self.reg8(0x30, 0x08)?;
        self.reg8(0x50, 0x77)?;
        self.cmd(0x62)?;
        self.data(&[0x76, 0x76, 0x76, 0x5A, 0x9D, 0x8A, 0x76, 0x62])?;
        self.cmd(0x61)?;
        self.data(&[0x03, 0x20, 0x02, 0xA8])?;
        self.reg8(0xE0, 0x10)?;
        self.cmd(0x65)?;
        self.data(&[0x00, 0x00, 0x00, 0x00])?;
        self.reg8(0xE9, 0x01)?;
        self.wait_ready()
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

    fn build_gray_planes(&mut self, plane: &Plane2) {
        self.dtm1.fill(0xFF);
        self.dtm2.fill(0xFF);
        for y in 0..H {
            let wire_row = (H - 1 - y) * (W / 8);
            for x in 0..W {
                let gray = plane.get(x as u16, y as u16);
                let i = wire_row + x / 8;
                let mask = 0x80u8 >> (x & 7);
                if gray & 2 != 0 {
                    self.dtm1[i] &= !mask;
                }
                if gray & 1 != 0 {
                    self.dtm2[i] &= !mask;
                }
            }
        }
    }

    fn build_gray_2677(&mut self, plane: &Plane2) {
        self.gray.fill(0xFF);
        for y in 0..H {
            let wire_row = (H - 1 - y) * (W / 4);
            for x in 0..W {
                let gray = plane.get(x as u16, y as u16);
                let i = wire_row + x / 4;
                let shift = 6 - 2 * (x & 3);
                let mask = !(0x3u8 << shift);
                self.gray[i] = (self.gray[i] & mask) | (gray << shift);
            }
        }
    }

    fn pack_interleave(&mut self) {
        let mut o = 0;
        for i in 0..MONO_LEN {
            let high = self.previous[i];
            let low = self.current[i];
            self.stream[o] = 0;
            self.stream[o + 1] = 0;
            for bit in 0..8u32 {
                let pair = (((high >> (7 - bit)) & 1) << 1) | ((low >> (7 - bit)) & 1);
                if bit < 4 {
                    self.stream[o] |= pair << (6 - bit * 2);
                } else {
                    self.stream[o + 1] |= pair << (14 - bit * 2);
                }
            }
            o += 2;
        }
    }

    fn pack_mono_expand(&mut self) {
        let mut o = 0;
        for i in 0..MONO_LEN {
            let mono = self.current[i];
            self.stream[o] = 0;
            self.stream[o + 1] = 0;
            for bit in 0..8u32 {
                let pair: u8 = if (mono >> (7 - bit)) & 1 != 0 { 0x3 } else { 0x0 };
                if bit < 4 {
                    self.stream[o] |= pair << (6 - bit * 2);
                } else {
                    self.stream[o + 1] |= pair << (14 - bit * 2);
                }
            }
            o += 2;
        }
    }

    fn read_half_duplex(&mut self, command: u8, buf: &mut [u8]) {
        self.cs.set_low();
        let _ = self.spi.half_duplex_read(
            DataMode::Single,
            Command::_8Bit(command as u16, DataMode::Single),
            Address::None,
            0,
            buf,
        );
        self.cs.set_high();
    }

    pub fn refresh(
        &mut self,
        plane: &Plane2,
        _rect: Rect,
        mode: RefreshMode,
    ) -> Result<(), EpdError> {
        self.prepare(mode)?;
        let result = match self.controller {
            Controller::Ssd1677 => self.refresh_1677(plane, mode),
            Controller::Ssd2677 => self.refresh_2677(plane, mode),
        };
        if result.is_err() {
            self.active_mode = None;
        }
        result
    }

    fn refresh_1677(&mut self, plane: &Plane2, mode: RefreshMode) -> Result<(), EpdError> {
        match mode {
            RefreshMode::FullGray => {
                self.build_gray_planes(plane);
                let Self {
                    spi, dc, cs, dtm1, dtm2, ..
                } = self;
                raw_window_1677(spi, dc, cs)?;
                raw_cmd(spi, dc, cs, 0x24)?;
                raw_stream(spi, dc, cs, dtm1)?;
                raw_cmd(spi, dc, cs, 0x26)?;
                raw_stream(spi, dc, cs, dtm2)?;
                raw_cmd(spi, dc, cs, 0x1A)?;
                raw_data(spi, dc, cs, &[0x67, 0x00])?;
                raw_reg8(spi, dc, cs, 0x22, 0xD7)?;
                raw_cmd(spi, dc, cs, 0x20)?;
                self.wait_ready()?;
                self.sync_mono_from_plane(plane);
            }
            RefreshMode::FullMono => {
                self.build_mono(plane);
                let Self {
                    spi, dc, cs, current, ..
                } = self;
                raw_window_1677(spi, dc, cs)?;
                raw_cmd(spi, dc, cs, 0x26)?;
                raw_stream(spi, dc, cs, current)?;
                raw_cmd(spi, dc, cs, 0x24)?;
                raw_stream(spi, dc, cs, current)?;
                raw_reg8(spi, dc, cs, 0x22, 0xF4)?;
                raw_cmd(spi, dc, cs, 0x20)?;
                self.wait_ready()?;
                self.sync_mono_from_plane(plane);
            }
            RefreshMode::Partial => {
                self.build_mono(plane);
                {
                    let Self {
                        spi,
                        dc,
                        cs,
                        current,
                        previous,
                        ..
                    } = self;
                    raw_window_1677(spi, dc, cs)?;
                    raw_cmd(spi, dc, cs, 0x26)?;
                    raw_stream(spi, dc, cs, previous)?;
                    raw_cmd(spi, dc, cs, 0x24)?;
                    raw_stream(spi, dc, cs, current)?;
                    raw_cmd(spi, dc, cs, 0x21)?;
                    raw_data(spi, dc, cs, &[0x00, 0x00])?;
                    raw_reg8(spi, dc, cs, 0x22, 0xFC)?;
                    raw_cmd(spi, dc, cs, 0x20)?;
                }
                self.wait_ready()?;
                self.sync_mono_from_plane(plane);
                let Self {
                    spi, dc, cs, current, ..
                } = self;
                raw_cmd(spi, dc, cs, 0x26)?;
                raw_stream(spi, dc, cs, current)?;
                raw_cmd(spi, dc, cs, 0x24)?;
                raw_stream(spi, dc, cs, current)?;
            }
        }
        Ok(())
    }

    fn refresh_2677(&mut self, plane: &Plane2, mode: RefreshMode) -> Result<(), EpdError> {
        let mut temp = [0u8; 1];
        self.read_half_duplex(0x40, &mut temp);
        let temp = temp[0];
        let waveform = match mode {
            RefreshMode::FullGray => {
                if temp <= 15 {
                    0xF1
                } else {
                    0xFA
                }
            }
            RefreshMode::Partial => {
                if temp <= 10 {
                    0x08
                } else if temp <= 20 {
                    0x0F
                } else if temp <= 30 {
                    0x19
                } else {
                    0x23
                }
            }
            RefreshMode::FullMono => {
                if temp <= 10 {
                    0xE8
                } else if temp <= 20 {
                    0xEB
                } else if temp <= 30 {
                    0xEE
                } else {
                    0xF1
                }
            }
        };
        self.reg8(0xE0, 0x12)?;
        self.reg8(0xE6, waveform)?;
        self.cmd(0xA5)?;
        self.wait_ready()?;
        spin_ms(10);

        match mode {
            RefreshMode::FullGray => {
                self.build_gray_2677(plane);
                self.stream.copy_from_slice(&self.gray);
            }
            RefreshMode::FullMono => {
                self.build_mono(plane);
                self.pack_mono_expand();
            }
            RefreshMode::Partial => {
                self.build_mono(plane);
                self.pack_interleave();
            }
        }
        let Self {
            spi, dc, cs, stream, ..
        } = self;
        raw_cmd(spi, dc, cs, 0x10)?;
        raw_stream(spi, dc, cs, stream)?;

        if !self.powered_2677 {
            self.cmd(0x04)?;
            self.wait_ready()?;
            self.powered_2677 = true;
        }
        self.cmd(0x12)?;
        self.data(&[0x00])?;
        self.wait_ready()?;
        if mode == RefreshMode::FullGray {
            self.cmd(0x02)?;
            self.data(&[0x00])?;
            self.wait_ready()?;
            self.powered_2677 = false;
        }
        self.sync_mono_from_plane(plane);
        Ok(())
    }

    fn sync_mono_from_plane(&mut self, plane: &Plane2) {
        self.build_mono(plane);
        self.previous.copy_from_slice(&self.current);
    }

    pub fn standby(&mut self) -> Result<(), EpdError> {
        match self.controller {
            Controller::Ssd1677 => {
                self.reg8(0x22, 0x03)?;
                self.cmd(0x20)?;
                self.wait_ready()?;
                self.active_mode = None;
                Ok(())
            }
            Controller::Ssd2677 => {
                if self.powered_2677 {
                    self.cmd(0x02)?;
                    self.data(&[0x00])?;
                    self.wait_ready()?;
                    self.powered_2677 = false;
                }
                self.active_mode = None;
                Ok(())
            }
        }
    }
}

fn spin_ms(ms: u32) {
    let start = Instant::now();
    while start.elapsed() < Duration::from_millis(ms as u64) {}
}
