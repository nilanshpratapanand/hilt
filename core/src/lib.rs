//! Hilt core: everything that touches files. No UI code lives here, so it can be
//! unit-tested on any OS.

pub mod adapter;
pub mod agent;
pub mod analyze;
pub mod archive;
pub mod catalog;
pub mod depgraph;
pub mod deploy;
pub mod detect;
pub mod error;
pub mod fingerprint;
pub mod fixes;
pub mod fixreport;
pub mod fixtrust;
pub mod framework;
pub mod games;
pub mod inventory;
pub mod licence;
pub mod library;
pub mod looks;
pub mod manifest;
pub mod memory;
pub mod memscript;
pub mod modinfo;
pub mod recipe;
pub mod paths;
pub mod planner;
pub mod profiles;
pub mod provider;
#[cfg(windows)]
pub mod process;
pub mod refconfig;
pub mod reshade;
pub mod cloudsaves;
pub mod saves;
pub mod store;
pub mod trainers;
pub mod vortex;

pub use error::{Error, Result};
