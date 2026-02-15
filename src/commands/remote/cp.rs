// SPDX-License-Identifier: AGPL-3.0-or-later

use crate::error::CliError;
use crate::plan;

use super::client;

pub fn run(src: &str, dst: Option<&str>) -> Result<(), CliError> {
    let src_is_remote = plan::is_remote_url(src);
    let dst_is_remote = dst.is_some_and(|d| plan::is_remote_url(d));

    match (src_is_remote, dst_is_remote) {
        // Remote → Local
        (true, false) => {
            let token = client::extract_token(src)
                .ok_or_else(|| CliError::new(format!("Invalid hence.run URL: {src}")))?;
            let forms = client::fetch_log(&token)?;

            let output_file = dst
                .map(|d| d.to_string())
                .unwrap_or_else(|| format!("{token}.spl"));

            std::fs::write(&output_file, forms.join("\n") + "\n")
                .map_err(|e| CliError::new(format!("Failed to write {output_file}: {e}")))?;

            println!("Copied {} claims to {output_file}", forms.len());
        }

        // Local → Remote
        (false, true) => {
            let dst_url = dst.unwrap();
            let token = client::extract_token(dst_url)
                .ok_or_else(|| CliError::new(format!("Invalid hence.run URL: {dst_url}")))?;

            // Parse the file through the SPL parser, then re-serialize each rule
            let (theory, _fmt) = plan::parse_file(src)?;
            let mut forms: Vec<String> = Vec::new();
            for rule in theory.rules() {
                forms.push(rule.to_spl());
            }
            // Include superiority relations
            for sup in theory.superiorities() {
                forms.push(format!("(prefer {} {})", sup.superior, sup.inferior));
            }

            client::append_forms(&token, &forms)?;
            println!("Appended {} claims", forms.len());
        }

        // Local → Local
        (false, false) => {
            let dst_file = dst
                .ok_or_else(|| CliError::new("Usage: hence cp <src> <dst>"))?;
            std::fs::copy(src, dst_file)
                .map_err(|e| CliError::new(format!("Failed to copy: {e}")))?;
            println!("Copied {src} to {dst_file}");
        }

        // Remote → Remote (not supported)
        (true, true) => {
            return Err(CliError::new(
                "Cannot copy directly between two remote plans. Copy to local first.",
            ));
        }
    }

    Ok(())
}
