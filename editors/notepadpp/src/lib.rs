//! A Notepad++ plugin that formats and lints VHDL with vfl.
//!
//! The formatter and linter run inside the plugin, so no `vfl` executable
//! is needed. [`engine`] does the work and [`docs`] writes the
//! documentation; both are portable. The Notepad++ glue only builds on
//! Windows.

pub mod docs;
pub mod engine;
pub mod icons;
pub mod menu;
pub mod overrides;
pub mod parity;
pub mod trace;
pub mod update;
pub mod worker;

#[cfg(windows)]
mod panel;
#[cfg(windows)]
mod plugin;
#[cfg(windows)]
mod tools;
#[cfg(windows)]
mod win;
