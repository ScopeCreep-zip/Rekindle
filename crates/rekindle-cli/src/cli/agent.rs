//! Explicit automation credentials and administrator-reviewed grants.

use clap::Subcommand;

#[derive(Subcommand)]
pub enum AgentCmd {
    /// Create or read this device's separate automation credential; print its public key.
    Key { name: String },
    /// Authorize a public key after the Host's trust-changing review.
    Register {
        name: String,
        #[arg(long)]
        public_key: String,
        /// Scope names, repeatable or comma-separated.
        #[arg(long, value_delimiter = ',', required = true)]
        capability: Vec<String>,
    },
    /// Revoke a device-local grant, including its durable authority.
    Revoke { name: String },
}

#[cfg(test)]
#[path = "agent_tests.rs"]
mod tests;
