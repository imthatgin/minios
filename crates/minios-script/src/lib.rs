#![no_std]
extern crate alloc;

use alloc::{string::String, vec::Vec};

#[derive(Clone, Copy, Debug)]
pub struct Budget {
    pub fuel: u32,
    pub heap_bytes: usize,
}

#[derive(Clone, Debug)]
pub struct Manifest {
    pub id: String,
    pub name: String,
    pub version: String,
    pub entry: String,
    pub uses: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScriptError {
    Manifest,
    Syntax,
    Budget,
    Runtime,
}

pub trait ScriptVm {
    fn load_package(&mut self, manifest_src: &str, entry_src: &str) -> Result<Manifest, ScriptError>;
    fn budget(&self) -> Budget;
}
