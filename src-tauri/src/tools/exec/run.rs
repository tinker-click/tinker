//! Running a shell command.

use crate::tools::{home, truncate};
use serde_json::{json, Value};
use std::{path::PathBuf, time::Duration};

const MAX_OUTPUT_BYTES: usize = 512 * 1024;
const COMMAND_TIMEOUT: Duration = Duration::from_secs(300);

pub async fn run_command(command: &str, cwd: Option<&PathBuf>) -> Result<Value, String> {
    #[cfg(windows)]
    let mut cmd = {
        let mut c = tokio::process::Command::new("powershell.exe");
        c.args(["-NoProfile", "-NonInteractive", "-Command", command]);
        c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        c
    };
    #[cfg(not(windows))]
    let mut cmd = {
        let mut c = tokio::process::Command::new("sh");
        c.args(["-c", command]);
        c
    };
    cmd.current_dir(cwd.cloned().unwrap_or_else(home))
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true);
    let out = tokio::time::timeout(COMMAND_TIMEOUT, cmd.output())
        .await
        .map_err(|_| format!("Command timed out after {}s.", COMMAND_TIMEOUT.as_secs()))?
        .map_err(|e| e.to_string())?;
    let clip = |b: &[u8]| truncate(&String::from_utf8_lossy(b), MAX_OUTPUT_BYTES);
    Ok(json!({
        "exit_code": out.status.code(),
        "stdout": clip(&out.stdout),
        "stderr": clip(&out.stderr),
    }))
}
