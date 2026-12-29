//! Substrate Node Template CLI library.
#![warn(missing_docs)]

#[cfg(test)]
mod babe_verifier_tests;
mod benchmarking;
mod chain_spec;
mod cli;
mod command;
mod derive_genesis;
#[cfg(test)]
mod host_functions_tests;
mod insert_hybrid_key;
#[cfg(test)]
mod revert_tests;
mod rpc;
mod service;

fn main() -> sc_cli::Result<()> {
    command::run()
}
