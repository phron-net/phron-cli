//! The Phron command line: one command per operation of the public API, built at startup from the API's own description.

mod answer;
mod client;
mod commands;
mod descriptors;
mod envd;
mod guard;
mod ops;
mod sandbox;
mod sessions;
mod tunnel;
mod unmarked;

pub use answer::run;
pub use client::{Api, Config};
pub use commands::cli;
pub use sessions::arguments;
