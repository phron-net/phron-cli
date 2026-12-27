//! The Phron command line: one command per operation of the public API, built at startup from the API's own description.

mod account;
mod answer;
mod checkout;
mod client;
mod commands;
mod descriptors;
mod envd;
mod guard;
mod inputs;
mod login;
mod ops;
mod sandbox;
mod sessions;
mod ssh_config;
mod tunnel;

pub use answer::run;
pub use client::{Api, Config};
pub use commands::cli;
pub use login::default_path as login_file;
pub use sessions::arguments;
