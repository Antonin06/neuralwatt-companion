//! The API key lives in the system keychain, never in a file.

const SERVICE: &str = "studio.antonin.quota-companion";

#[cfg(target_os = "macos")]
pub use macos::{delete, load, save};
#[cfg(not(target_os = "macos"))]
pub use other::{delete, load, save};

/// Goes through Apple's `security` tool. Without a Team ID, macOS ties a keychain
/// item to the exact build that created it and asks for the user's password after
/// each update. `security` keeps the same identity, so it never asks. The cost:
/// other programs running as the user can read the key through it too.
#[cfg(target_os = "macos")]
mod macos {
    use super::SERVICE;
    use std::fmt::Write as _;
    use std::io::{Error, Result, Write as _};
    use std::process::{Command, Output, Stdio};

    const SECURITY: &str = "/usr/bin/security";
    /// Not "neuralwatt": early builds created that item themselves, so reading it would prompt.
    const ACCOUNT: &str = "api-key";
    /// Exit code of `security` when the item does not exist.
    const NOT_FOUND: i32 = 44;

    pub fn load() -> Result<Option<String>> {
        load_from(ACCOUNT)
    }

    pub fn save(key: &str) -> Result<()> {
        save_to(ACCOUNT, key)
    }

    pub fn delete() -> Result<()> {
        delete_from(ACCOUNT)
    }

    fn load_from(account: &str) -> Result<Option<String>> {
        let output = Command::new(SECURITY)
            .args(["find-generic-password", "-s", SERVICE, "-a", account, "-w"])
            .output()?;
        if output.status.code() == Some(NOT_FOUND) {
            return Ok(None);
        }
        check(&output)?;
        let key = String::from_utf8(output.stdout).map_err(Error::other)?;
        Ok(Some(key.trim_end_matches('\n').to_owned()))
    }

    fn save_to(account: &str, key: &str) -> Result<()> {
        // Sent on stdin: other programs can see command-line arguments.
        // In hexadecimal: nothing to escape.
        let mut command = format!("add-generic-password -U -s {SERVICE} -a {account} -X ");
        for byte in key.bytes() {
            write!(command, "{byte:02x}").expect("writing to a string");
        }
        command.push('\n');
        let mut child = Command::new(SECURITY)
            .arg("-i")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()?;
        let mut stdin = child.stdin.take().expect("stdin is piped");
        let sent = stdin.write_all(command.as_bytes());
        drop(stdin);
        let output = child.wait_with_output()?;
        sent?;
        check(&output)
    }

    fn delete_from(account: &str) -> Result<()> {
        let output = Command::new(SECURITY)
            .args(["delete-generic-password", "-s", SERVICE, "-a", account])
            .output()?;
        if output.status.code() == Some(NOT_FOUND) {
            return Ok(());
        }
        check(&output)
    }

    fn check(output: &Output) -> Result<()> {
        if output.status.success() {
            return Ok(());
        }
        Err(Error::other(format!("security: {}", output.status)))
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        /// Uses the real keychain, under an account of its own.
        #[test]
        fn saves_replaces_and_deletes() {
            let account = format!("test-{}", std::process::id());
            assert_eq!(load_from(&account).unwrap(), None);
            save_to(&account, "first").unwrap();
            save_to(&account, r#"sk-"two"\ $x"#).unwrap();
            let replaced = load_from(&account);
            delete_from(&account).unwrap();
            assert_eq!(replaced.unwrap().as_deref(), Some(r#"sk-"two"\ $x"#));
            assert_eq!(load_from(&account).unwrap(), None);
            delete_from(&account).unwrap();
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod other {
    use super::SERVICE;
    use keyring::{Entry, Error};

    fn entry() -> Result<Entry, Error> {
        Entry::new(SERVICE, "neuralwatt")
    }

    pub fn load() -> Result<Option<String>, Error> {
        match entry()?.get_password() {
            Ok(key) => Ok(Some(key)),
            Err(Error::NoEntry) => Ok(None),
            Err(e) => Err(e),
        }
    }

    pub fn save(key: &str) -> Result<(), Error> {
        entry()?.set_password(key)
    }

    pub fn delete() -> Result<(), Error> {
        match entry()?.delete_credential() {
            Err(Error::NoEntry) => Ok(()),
            other => other,
        }
    }
}
