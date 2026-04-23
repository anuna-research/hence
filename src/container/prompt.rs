// SPDX-License-Identifier: AGPL-3.0-or-later

//! Prompt delivery strategies for agent container sessions (REQ-005.7).
//!
//! Determines how the initial prompt is delivered to an agent: as a CLI flag,
//! via keystroke injection into the agent's TUI, or not at all.

use std::io::Write;
use std::thread;
use std::time::Duration;

use crate::error::CliError;
use crate::providers::registry::ProviderDefinition;

// ---------------------------------------------------------------------------
// Types
// ---------------------------------------------------------------------------

/// Method of delivering the initial prompt to an agent.
pub enum PromptDelivery {
    /// Append prompt as a CLI argument via the provider's `initial_prompt_flag`.
    CliFlag {
        /// The CLI flag (e.g. "-p").
        flag: String,
        /// The prompt text.
        prompt: String,
    },
    /// Type prompt into the agent's TUI after a startup delay.
    KeystrokeInjection {
        /// The prompt text.
        #[allow(dead_code)]
        prompt: String,
        /// Delay before starting injection (ms).
        #[allow(dead_code)]
        delay_ms: u64,
        /// Delay between each keystroke (ms).
        #[allow(dead_code)]
        keystroke_delay_ms: u64,
    },
    /// No prompt delivery (agent starts without initial context).
    None,
}

// ---------------------------------------------------------------------------
// Delivery planning
// ---------------------------------------------------------------------------

/// Determine the prompt delivery strategy for a given provider and prompt.
///
/// - If the provider has `initial_prompt_flag` and does NOT use keystroke
///   injection, returns `CliFlag`.
/// - If the provider uses keystroke injection, returns `KeystrokeInjection`
///   with a 2000ms startup delay.
/// - Otherwise returns `None`.
pub fn plan_delivery(provider: &ProviderDefinition, prompt: &str) -> PromptDelivery {
    if let Some(flag) = provider.initial_prompt_flag
        && !provider.use_keystroke_injection
    {
        return PromptDelivery::CliFlag {
            flag: flag.to_string(),
            prompt: prompt.to_string(),
        };
    }

    if provider.use_keystroke_injection {
        return PromptDelivery::KeystrokeInjection {
            prompt: prompt.to_string(),
            delay_ms: 2000,
            keystroke_delay_ms: provider.keystroke_delay_ms,
        };
    }

    PromptDelivery::None
}

// ---------------------------------------------------------------------------
// Command-line argument building
// ---------------------------------------------------------------------------

/// Build the full argument list for launching an agent.
///
/// Starts with the provider's `default_args`, adds `auto_approve_flag` if
/// present, and appends the prompt flag and prompt text for `CliFlag` delivery.
pub fn build_command_args(provider: &ProviderDefinition, delivery: &PromptDelivery) -> Vec<String> {
    let mut args: Vec<String> = provider
        .default_args
        .iter()
        .map(|s| s.to_string())
        .collect();

    if let Some(flag) = provider.auto_approve_flag {
        args.push(flag.to_string());
    }

    if let PromptDelivery::CliFlag { flag, prompt } = delivery {
        if !flag.is_empty() {
            args.push(flag.clone());
        }
        args.push(prompt.clone());
    }

    args
}

// ---------------------------------------------------------------------------
// Keystroke injection
// ---------------------------------------------------------------------------

/// Inject prompt text into a PTY master by writing characters one at a time.
///
/// Each character is written individually with `keystroke_delay_ms` between
/// them.  A newline is appended at the end to submit the prompt.
#[allow(dead_code)]
pub fn inject_keystrokes(
    master: &mut dyn Write,
    prompt: &str,
    keystroke_delay_ms: u64,
) -> Result<(), CliError> {
    let delay = Duration::from_millis(keystroke_delay_ms);

    for ch in prompt.chars() {
        let mut buf = [0u8; 4];
        let encoded = ch.encode_utf8(&mut buf);
        master
            .write_all(encoded.as_bytes())
            .map_err(|e| CliError::new(format!("Failed to inject keystroke: {e}")))?;
        master
            .flush()
            .map_err(|e| CliError::new(format!("Failed to flush PTY master: {e}")))?;
        thread::sleep(delay);
    }

    // Send newline to submit the prompt.
    master
        .write_all(b"\n")
        .map_err(|e| CliError::new(format!("Failed to inject newline: {e}")))?;
    master
        .flush()
        .map_err(|e| CliError::new(format!("Failed to flush PTY master: {e}")))?;

    Ok(())
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    /// Helper to build a minimal provider for testing.
    fn test_provider(
        initial_prompt_flag: Option<&'static str>,
        use_keystroke_injection: bool,
        auto_approve_flag: Option<&'static str>,
        default_args: &'static [&'static str],
        keystroke_delay_ms: u64,
    ) -> ProviderDefinition {
        ProviderDefinition {
            id: "test",
            name: "Test Provider",
            cli: "test-cli",
            install_command: None,
            doc_url: None,
            version_args: &["--version"],
            auto_approve_flag,
            initial_prompt_flag,
            resume_flag: None,
            default_args,
            use_keystroke_injection,
            keystroke_delay_ms,
            icon: None,
        }
    }

    // -- plan_delivery tests ------------------------------------------------

    #[test]
    fn plan_delivery_cli_flag() {
        let provider = test_provider(Some("-p"), false, None, &[], 0);
        let delivery = plan_delivery(&provider, "do the thing");

        match delivery {
            PromptDelivery::CliFlag { flag, prompt } => {
                assert_eq!(flag, "-p");
                assert_eq!(prompt, "do the thing");
            }
            _ => panic!("expected CliFlag delivery"),
        }
    }

    #[test]
    fn plan_delivery_keystroke_injection() {
        let provider = test_provider(None, true, None, &[], 12);
        let delivery = plan_delivery(&provider, "build feature X");

        match delivery {
            PromptDelivery::KeystrokeInjection {
                prompt,
                delay_ms,
                keystroke_delay_ms,
            } => {
                assert_eq!(prompt, "build feature X");
                assert_eq!(delay_ms, 2000);
                assert_eq!(keystroke_delay_ms, 12);
            }
            _ => panic!("expected KeystrokeInjection delivery"),
        }
    }

    #[test]
    fn plan_delivery_keystroke_injection_even_with_flag() {
        // When use_keystroke_injection is true, it takes precedence even if
        // initial_prompt_flag is set.
        let provider = test_provider(Some("-p"), true, None, &[], 15);
        let delivery = plan_delivery(&provider, "prompt text");

        match delivery {
            PromptDelivery::KeystrokeInjection {
                prompt,
                delay_ms,
                keystroke_delay_ms,
            } => {
                assert_eq!(prompt, "prompt text");
                assert_eq!(delay_ms, 2000);
                assert_eq!(keystroke_delay_ms, 15);
            }
            _ => panic!("expected KeystrokeInjection delivery"),
        }
    }

    #[test]
    fn plan_delivery_none() {
        let provider = test_provider(None, false, None, &[], 0);
        let delivery = plan_delivery(&provider, "anything");

        match delivery {
            PromptDelivery::None => {}
            _ => panic!("expected None delivery"),
        }
    }

    // -- build_command_args tests -------------------------------------------

    #[test]
    fn build_command_args_with_default_args_and_auto_approve() {
        let provider = test_provider(
            Some("-p"),
            false,
            Some("--dangerously-skip-permissions"),
            &["--verbose"],
            0,
        );
        let delivery = PromptDelivery::CliFlag {
            flag: "-p".into(),
            prompt: "do stuff".into(),
        };
        let args = build_command_args(&provider, &delivery);

        assert_eq!(
            args,
            vec![
                "--verbose",
                "--dangerously-skip-permissions",
                "-p",
                "do stuff",
            ]
        );
    }

    #[test]
    fn build_command_args_keystroke_delivery_no_prompt_in_args() {
        let provider = test_provider(None, true, Some("--yolo"), &["chat"], 12);
        let delivery = PromptDelivery::KeystrokeInjection {
            prompt: "build it".into(),
            delay_ms: 2000,
            keystroke_delay_ms: 12,
        };
        let args = build_command_args(&provider, &delivery);

        // Keystroke injection does not add prompt to CLI args.
        assert_eq!(args, vec!["chat", "--yolo"]);
    }

    #[test]
    fn build_command_args_none_delivery() {
        let provider = test_provider(None, false, None, &[], 0);
        let delivery = PromptDelivery::None;
        let args = build_command_args(&provider, &delivery);

        assert!(args.is_empty());
    }

    #[test]
    fn build_command_args_no_auto_approve() {
        let provider = test_provider(Some("-p"), false, None, &[], 0);
        let delivery = PromptDelivery::CliFlag {
            flag: "-p".into(),
            prompt: "task".into(),
        };
        let args = build_command_args(&provider, &delivery);

        assert_eq!(args, vec!["-p", "task"]);
    }

    #[test]
    fn build_command_args_with_goose_provider() {
        // Goose has default_args: ["run", "-s"] and initial_prompt_flag: "-t"
        let provider = test_provider(Some("-t"), false, None, &["run", "-s"], 0);
        let delivery = plan_delivery(&provider, "implement login page");
        let args = build_command_args(&provider, &delivery);

        assert_eq!(args, vec!["run", "-s", "-t", "implement login page"]);
    }

    // -- inject_keystrokes tests --------------------------------------------

    #[test]
    fn inject_keystrokes_writes_chars_and_newline() {
        let mut buf: Vec<u8> = Vec::new();
        inject_keystrokes(&mut buf, "hi", 0).unwrap();

        // Should contain 'h', 'i', '\n'
        assert_eq!(buf, b"hi\n");
    }

    #[test]
    fn inject_keystrokes_handles_empty_prompt() {
        let mut buf: Vec<u8> = Vec::new();
        inject_keystrokes(&mut buf, "", 0).unwrap();

        // Should contain just the trailing newline.
        assert_eq!(buf, b"\n");
    }

    #[test]
    fn inject_keystrokes_handles_unicode() {
        let mut buf: Vec<u8> = Vec::new();
        inject_keystrokes(&mut buf, "cafe\u{0301}", 0).unwrap();

        // The combining acute accent is multi-byte in UTF-8.
        // Check it round-trips via String.
        let written = String::from_utf8(buf).unwrap();
        assert!(written.ends_with('\n'));
        assert_eq!(written.len(), "cafe\u{0301}\n".len());
    }
}
