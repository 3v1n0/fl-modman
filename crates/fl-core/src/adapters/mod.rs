//! The host OS behind `ports`: the filesystem edge, game discovery and the native [`Host`].

pub mod detect;
pub mod fs;
mod host;
pub mod update;

use crate::ports::Host;

/// The host this build runs on.
pub static HOST: &dyn Host = &host::Native;
