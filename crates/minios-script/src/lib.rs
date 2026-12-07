#![no_std]
extern crate alloc;

#[cfg(feature = "piccolo")]
extern crate std;

use alloc::{string::String, vec::Vec};

#[derive(Clone, Copy, Debug)]
pub struct Budget {
    pub fuel: u32,
    pub heap_bytes: usize,
    pub draw_commands: usize,
}

#[derive(Clone, Debug)]
pub struct Manifest {
    pub id: String,
    pub name: String,
    pub version: String,
    pub entry: String,
    pub uses: Vec<String>,
}

#[derive(Clone, Debug)]
pub enum ScriptError {
    Manifest(String),
    Syntax(String),
    Budget(String),
    Runtime(String),
}

impl ScriptError {
    pub fn message(&self) -> &str {
        match self {
            Self::Manifest(m) => m,
            Self::Syntax(m) => m,
            Self::Budget(m) => m,
            Self::Runtime(m) => m,
        }
    }
}

pub trait ScriptVm {
    fn load_package(&mut self, manifest_src: &str, entry_src: &str) -> Result<Manifest, ScriptError>;
    fn budget(&self) -> Budget;
}

#[cfg(feature = "piccolo")]
pub mod lua;
