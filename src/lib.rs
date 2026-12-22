//! The Phron command line: one command per operation of the public API, built at startup from the API's own description.

mod client;
mod commands;
mod descriptors;
mod ops;

pub use client::{Api, Config};
pub use commands::cli;
