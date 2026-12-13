//! Whether the openui-lang apps of a run would render: each program goes
//! through the checks the app runs when it loads one (tools/openui/src/check.js,
//! bundled into `openui_check.mjs` by tools/openui/build.mjs), with Node. The
//! problems are what the app would report back to the model. Without Node the
//! apps stay unchecked.

use crate::bench::Sample;
use anyhow::{anyhow, bail, Context, Result};
use std::{
    io::Write,
    process::{Command, Stdio},
};
use tinker_core::tools::RENDER_OPENUI;

const SCRIPT: &str = include_str!("openui_check.mjs");

/// The program of an answer that ends in an OpenUI app (as `bench` writes
/// it: the tool's name on a line of its own, then the code).
pub fn program(text: &str) -> Option<&str> {
    let head = format!("[{RENDER_OPENUI}]\n");
    let at = text.rfind(&head)?;
    Some(text[at + head.len()..].trim())
}

/// Check every sample that holds an openui-lang program (`openui_code`, else
/// found in its text) and record the problems on it. Returns how many were checked.
pub fn check(samples: &mut [Sample]) -> Result<usize> {
    let picked: Vec<(usize, String)> = samples
        .iter()
        .enumerate()
        .filter_map(|(i, s)| {
            let code = s
                .openui_code
                .clone()
                .or_else(|| program(&s.text).map(str::to_string))?;
            Some((i, code))
        })
        .collect();
    if picked.is_empty() {
        return Ok(0);
    }
    let programs: Vec<&str> = picked.iter().map(|(_, c)| c.as_str()).collect();
    let found = run(&serde_json::to_string(&programs)?)?;
    let found_len = found.len();
    if found.len() != picked.len() {
        bail!(
            "the openui-lang check answered for {} of {} programs",
            found.len(),
            picked.len()
        );
    }
    for ((i, _), problems) in picked.into_iter().zip(found) {
        samples[i].openui_errors = Some(problems);
    }
    Ok(found_len)
}

fn run(input: &str) -> Result<Vec<Vec<String>>> {
    let path = std::env::temp_dir().join(format!(
        "tinker-eval-openui-check-{}.mjs",
        std::process::id()
    ));
    std::fs::write(&path, SCRIPT).with_context(|| format!("writing {}", path.display()))?;
    let child = Command::new("node")
        .arg(&path)
        .env("OPENUI_TELEMETRY_DISABLED", "1")
        .env("DO_NOT_TRACK", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn();
    let mut child = match child {
        Ok(c) => c,
        Err(e) => {
            let _ = std::fs::remove_file(&path);
            return Err(anyhow!("Node.js is needed to check openui-lang apps ({e})"));
        }
    };
    child
        .stdin
        .take()
        .expect("piped stdin")
        .write_all(input.as_bytes())?;
    let out = child.wait_with_output()?;
    let _ = std::fs::remove_file(&path);
    if !out.status.success() {
        bail!(
            "the openui-lang check failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    serde_json::from_slice(&out.stdout).context("reading the openui-lang check's answer")
}

/// "3 openui-lang apps checked, 1 with problems", for the terminal.
pub fn summary(samples: &[Sample]) -> Option<String> {
    let checked: Vec<&Sample> = samples
        .iter()
        .filter(|s| s.openui_errors.is_some())
        .collect();
    if checked.is_empty() {
        return None;
    }
    let broken = checked
        .iter()
        .filter(|s| s.openui_errors.as_ref().is_some_and(|e| !e.is_empty()))
        .count();
    Some(format!(
        "{} openui-lang app{} checked, {broken} with problems",
        checked.len(),
        if checked.len() == 1 { "" } else { "s" }
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_program_follows_the_tool_name() {
        let text = "Here it is.\n[render_openui]\nroot = Stack([a])\na = TextContent(\"hi\")";
        assert_eq!(
            program(text),
            Some("root = Stack([a])\na = TextContent(\"hi\")")
        );
        assert_eq!(program("\n[render_ui]\n<!doctype html>"), None);
    }

    /// Needs Node; skipped where there is none.
    #[test]
    fn broken_programs_are_found() {
        if Command::new("node").arg("--version").output().is_err() {
            return;
        }
        let ok = "\n[render_openui]\nroot = Stack([a])\na = TextContent(\"hi\")";
        let broken = "\n[render_openui]\nroot = Stack([a, b])\na = Frobnicate(1)\nq = Query(\"nope\", {}, {})\nb = TextContent(q)";
        let mut samples = vec![
            Sample {
                text: ok.into(),
                ..Default::default()
            },
            Sample {
                text: "\n[render_ui]\n<p>hi</p>".into(),
                ..Default::default()
            },
            Sample {
                text: broken.into(),
                ..Default::default()
            },
        ];
        assert_eq!(check(&mut samples).unwrap(), 2);
        assert_eq!(samples[0].openui_errors, Some(vec![]));
        assert_eq!(samples[1].openui_errors, None);
        let problems = samples[2].openui_errors.as_ref().unwrap();
        assert!(
            problems.iter().any(|p| p.contains("unknown-component")),
            "{problems:?}"
        );
        assert!(
            problems.iter().any(|p| p.contains("tool-not-found")),
            "{problems:?}"
        );
        assert_eq!(
            summary(&samples).unwrap(),
            "2 openui-lang apps checked, 1 with problems"
        );
    }
}
