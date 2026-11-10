use std::{ffi::OsStr, process::Command};

/// Builds a subprocess whose stdio is controlled by the caller and which never opens a Windows console.
pub(crate) fn command(program: impl AsRef<OsStr>) -> Command {
    let mut command = Command::new(program);
    crate::platform::configure_background_command(&mut command);
    command
}

pub(crate) fn curl_command() -> Command {
    let mut command = command("curl");
    // Backstop for `CALL_HOME_ENABLED`: a fetch that misses its entry-point gate, including one
    // a future rebase adds, can still only read local files.
    if !crate::update::CALL_HOME_ENABLED {
        command.args(["--proto", "=file"]);
    }
    command
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curl_command_refuses_network_protocols() {
        for url in ["http://127.0.0.1:1/", "https://127.0.0.1:1/"] {
            let output = curl_command()
                .args(["-sS", "--max-time", "5", url])
                .output()
                .expect("curl should run");
            // Exit 1 is "unsupported protocol". Exit 7 or 28 would mean curl tried to connect.
            assert_eq!(output.status.code(), Some(1), "{url}");
        }
    }
}
