// SPDX-License-Identifier: AGPL-3.0-or-later

use clap::CommandFactory;
use clap_complete::generate;

use crate::commands::app::Cli;
use crate::error::CliError;

pub fn run(shell: clap_complete::Shell) -> Result<(), CliError> {
    let mut cmd = Cli::command();
    generate(shell, &mut cmd, "hence", &mut std::io::stdout());
    Ok(())
}
