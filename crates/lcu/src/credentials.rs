use std::{fmt, iter::Peekable, str::Chars};

use crate::{LcuError, Result};
use std::{fs, io::ErrorKind, path::Path};

pub fn read_lockfile(path: &Path) -> Result<Option<LcuCredentials>> {
    match fs::read_to_string(path) {
        Ok(contents) => parse_lockfile(&contents).map(Some),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(None),
        Err(_) => Err(LcuError::LockfileUnavailable),
    }
}

pub fn parse_lockfile(contents: &str) -> Result<LcuCredentials> {
    let mut fields = contents.trim_end_matches(['\r', '\n']).split(':');
    let name = fields.next().unwrap_or_default();
    let pid = fields.next().and_then(|s| s.parse::<u32>().ok());
    let port = fields.next().and_then(|s| s.parse::<u16>().ok());
    let token = fields.next().unwrap_or_default();
    if name.is_empty()
        || pid.unwrap_or_default() == 0
        || token.is_empty()
        || fields.next() != Some("https")
        || fields.next().is_some()
    {
        return Err(LcuError::InvalidLockfile);
    }
    Ok(LcuCredentials {
        port: port
            .filter(|port| *port != 0)
            .ok_or(LcuError::InvalidPort)?,
        token: LcuToken(token.to_owned()),
    })
}

#[derive(Clone, PartialEq, Eq)]
pub struct LcuToken(String);

impl LcuToken {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for LcuToken {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("[REDACTED]")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LcuCredentials {
    port: u16,
    token: LcuToken,
}

impl LcuCredentials {
    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn token(&self) -> &LcuToken {
        &self.token
    }
}

pub fn parse_command_line(command_line: &str) -> Result<LcuCredentials> {
    let mut chars = command_line.chars().peekable();
    let mut port = None;
    let mut token = None;

    while let Some(argument) = next_argument(&mut chars)? {
        if let Some(value) = argument.strip_prefix("--app-port=") {
            if port.is_some() {
                return Err(LcuError::DuplicateCredential);
            }
            port = Some(
                value
                    .parse::<u16>()
                    .ok()
                    .filter(|port| *port != 0)
                    .ok_or(LcuError::InvalidPort)?,
            );
        } else if let Some(value) = argument.strip_prefix("--remoting-auth-token=") {
            if token.is_some() {
                return Err(LcuError::DuplicateCredential);
            }
            if value.is_empty() {
                return Err(LcuError::MissingToken);
            }
            token = Some(LcuToken(value.to_owned()));
        }
    }

    Ok(LcuCredentials {
        port: port.ok_or(LcuError::MissingPort)?,
        token: token.ok_or(LcuError::MissingToken)?,
    })
}

fn next_argument(chars: &mut Peekable<Chars<'_>>) -> Result<Option<String>> {
    while chars
        .next_if(|character| matches!(character, ' ' | '\t'))
        .is_some()
    {}
    if chars.peek().is_none() {
        return Ok(None);
    }

    let mut argument = String::new();
    let mut quoted = false;
    while let Some(character) = chars.next() {
        if !quoted && matches!(character, ' ' | '\t') {
            break;
        }

        // Windows treats backslashes as escapes only immediately before a quote.
        let mut backslashes = usize::from(character == '\\');
        if backslashes != 0 {
            while chars.next_if_eq(&'\\').is_some() {
                backslashes += 1;
            }
            if chars.next_if_eq(&'"').is_none() {
                argument.extend(std::iter::repeat_n('\\', backslashes));
                continue;
            }
            argument.extend(std::iter::repeat_n('\\', backslashes / 2));
        } else if character != '"' {
            argument.push(character);
            continue;
        }

        if backslashes % 2 == 1 || (quoted && chars.next_if_eq(&'"').is_some()) {
            argument.push('"');
        } else {
            quoted = !quoted;
        }
    }

    if quoted {
        return Err(LcuError::UnterminatedQuote);
    }
    Ok(Some(argument))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lockfile_credentials_are_validated_and_redacted() {
        let creds = parse_lockfile("LeagueClient:12:12345:fixture-secret:https\r\n").unwrap();
        assert_eq!(creds.port(), 12345);
        assert_eq!(creds.token().as_str(), "fixture-secret");
        assert!(!format!("{creds:?}").contains("fixture-secret"));
        for invalid in [
            "",
            "x:1:0:fixture-secret:https",
            "x:1:12::https",
            "x:1:12:fixture-secret:http",
            "x:1:12:fixture-secret:https:extra",
        ] {
            let error = parse_lockfile(invalid).unwrap_err();
            assert!(!format!("{error:?} {error}").contains("fixture-secret"));
        }
    }

    #[test]
    fn parses_quoted_windows_arguments_and_redacts_debug() {
        let credentials = parse_command_line(
            r#""C:\Program Files\Riot\LeagueClientUx.exe" "--app-port=12345" --remoting-auth-token="fake test=token""#,
        )
        .unwrap();
        assert_eq!(credentials.port(), 12345);
        assert_eq!(credentials.token().as_str(), "fake test=token");
        assert_eq!(format!("{:?}", credentials.token()), "[REDACTED]");
        assert!(!format!("{credentials:?}").contains("fake test=token"));
    }

    #[test]
    fn ignores_flags_inside_other_arguments() {
        assert_eq!(
            parse_command_line(r#"--other="ignore --app-port=12345" --remoting-auth-token=fake"#),
            Err(LcuError::MissingPort)
        );
    }

    #[test]
    fn handles_escaped_quotes_and_literal_backslashes() {
        let credentials = parse_command_line(
            r#"--app-port=65535 --remoting-auth-token="fixture\path\"quoted\"""#,
        )
        .unwrap();
        assert_eq!(credentials.token().as_str(), "fixture\\path\"quoted\"");
    }

    #[test]
    fn rejects_invalid_or_ambiguous_credentials() {
        for command_line in [
            "--app-port=0",
            "--app-port=65536",
            "--app-port=abc",
            "--app-port=",
        ] {
            assert_eq!(parse_command_line(command_line), Err(LcuError::InvalidPort));
        }
        assert_eq!(
            parse_command_line("--app-port=12345 --remoting-auth-token="),
            Err(LcuError::MissingToken)
        );
        assert_eq!(
            parse_command_line("--app-port=12345 --app-port=12346"),
            Err(LcuError::DuplicateCredential)
        );
        assert_eq!(
            parse_command_line("--remoting-auth-token=fake --remoting-auth-token=fake"),
            Err(LcuError::DuplicateCredential)
        );
        assert_eq!(
            parse_command_line("--app-port=12345 --remoting-auth-token=\"fake"),
            Err(LcuError::UnterminatedQuote)
        );
    }
}
