//! The service's settings: the verification commands every repository shares.

use super::Controller;
use super::intents::Intent;
use crate::presentation::state::model::CommandsSave;
use crate::presentation::state::store::Change;
use crate::presentation::text::format;

/// The protocol's bounds on the list, on one command's words and on each word's characters.
pub const MAX_COMMANDS: usize = 32;
const MAX_WORDS: usize = 256;
const MAX_WORD_CHARS: usize = 4096;

fn parse(line: &str) -> Result<Vec<String>, String> {
    let argv = format::split_argv(line)?;
    if argv.first().is_some_and(String::is_empty) {
        return Err("Start with the program to run".to_owned());
    }
    if argv.len() > MAX_WORDS {
        return Err(format!("Use at most {MAX_WORDS} words"));
    }
    if argv
        .iter()
        .any(|word| word.chars().count() > MAX_WORD_CHARS)
    {
        return Err(format!("Keep each word within {MAX_WORD_CHARS} characters"));
    }
    Ok(argv)
}

impl Controller {
    /// The configured verification commands, as [`Self::save_verification_commands`] reads them.
    pub fn verification_command_lines(&self) -> Vec<String> {
        let state = self.store.state();
        let commands = &state.settings.verification_commands;
        commands.iter().map(|c| format::command_line(c)).collect()
    }

    /// Replaces the service's whole list. The outcome arrives as the store's
    /// [`CommandsSave`].
    pub fn save_verification_commands(&self, lines: &[String]) -> Result<(), String> {
        if lines.len() > MAX_COMMANDS {
            return Err(format!("Keep at most {MAX_COMMANDS} commands"));
        }
        let commands = lines
            .iter()
            .enumerate()
            .map(|(i, line)| parse(line).map_err(|why| format!("Command {}: {why}", i + 1)))
            .collect::<Result<Vec<_>, _>>()?;
        if self.store.state().settings.verification_commands == commands {
            return Err("Nothing changed".to_owned());
        }
        self.set_commands_save(CommandsSave::Saving(commands.clone()));
        self.emit(Intent::SaveVerificationCommands { commands });
        Ok(())
    }

    /// Nobody waits for the save any more, so a later refusal becomes a notice.
    pub fn leave_verification_commands(&self) {
        self.set_commands_save(CommandsSave::Idle);
    }

    fn set_commands_save(&self, save: CommandsSave) {
        self.store.update(|s| {
            s.commands_save = save;
            ((), vec![Change::CommandsSave])
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::presentation::controller::tests::setup;

    fn lines(commands: &[&str]) -> Vec<String> {
        commands.iter().map(|&c| c.to_owned()).collect()
    }

    #[test]
    fn saving_sends_the_whole_list_and_waits_for_the_service() {
        let (controller, sink) = setup();
        let mut edited = controller.verification_command_lines();
        assert_eq!(edited, ["git diff --check", "npm test -- --runInBand"]);
        assert_eq!(
            controller.save_verification_commands(&edited),
            Err("Nothing changed".into())
        );
        edited[1] = "npm test -- 'a b'".into();
        edited.push("cargo test".into());
        controller.save_verification_commands(&edited).unwrap();
        let commands = vec![
            lines(&["git", "diff", "--check"]),
            lines(&["npm", "test", "--", "a b"]),
            lines(&["cargo", "test"]),
        ];
        assert_eq!(
            sink.intents.borrow().as_slice(),
            [Intent::SaveVerificationCommands {
                commands: commands.clone()
            }]
        );
        assert_eq!(
            controller.store.state().commands_save,
            CommandsSave::Saving(commands)
        );
    }

    #[test]
    fn a_list_the_service_cannot_store_is_refused_before_it_is_sent() {
        let (controller, sink) = setup();
        let error = |commands: &[String]| {
            controller
                .save_verification_commands(commands)
                .expect_err("refused")
        };
        for (command, why) in [
            (String::new(), "Command 2: Enter a command to run"),
            ("npm 'test".into(), "Command 2: Unclosed single quote"),
            ("'' test".into(), "Command 2: Start with the program to run"),
            (
                "x ".repeat(MAX_WORDS + 1),
                "Command 2: Use at most 256 words",
            ),
            (
                "é".repeat(MAX_WORD_CHARS + 1),
                "Command 2: Keep each word within 4096 characters",
            ),
        ] {
            assert_eq!(error(&["make".into(), command]), why);
        }
        assert_eq!(
            error(&vec!["make".to_owned(); MAX_COMMANDS + 1]),
            "Keep at most 32 commands"
        );
        assert!(sink.intents.borrow().is_empty());
        assert_eq!(controller.store.state().commands_save, CommandsSave::Idle);
        let largest = vec!["é".repeat(MAX_WORD_CHARS); MAX_COMMANDS];
        controller.save_verification_commands(&largest).unwrap();
    }
}
