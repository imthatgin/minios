#![no_std]

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RefreshMode {
    FullMono,
    FullGray,
    Partial,
}

impl RefreshMode {
    pub const fn duration_ms(self) -> u32 {
        match self {
            RefreshMode::FullMono => 600,
            RefreshMode::FullGray => 1500,
            RefreshMode::Partial => 260,
        }
    }

    pub const fn is_full(self) -> bool {
        matches!(self, RefreshMode::FullMono | RefreshMode::FullGray)
    }
}

pub const PARTIALS_BEFORE_FULL: u32 = 6;
