//! Windows integration for PeekMD: single instance (named pipe), "Open with" / context-menu
//! registration under HKCU (no admin), process timing and memory counters for benchmarks.
//! Every function is a no-op (or returns a neutral value) on non-Windows targets.

pub mod capture;
pub mod clipboard;
pub mod instance;
pub mod register;
pub mod net;
pub mod sys;
