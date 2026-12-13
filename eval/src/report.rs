//! The HTML page: one self-contained file, the results embedded as JSON and
//! drawn by the script in `report.html`.

use crate::bench::{ModelSpec, Results};
use crate::prompts::Prompt;
use anyhow::{bail, Result};

const TEMPLATE: &str = include_str!("report.html");

pub fn html(all: &[Results]) -> Result<String> {
    let merged = merge(all)?;
    // `</script>` or `<!--` inside a response must not end the data block.
    let json = serde_json::to_string(&merged)?
        .replace('<', "\\u003c")
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029");
    Ok(TEMPLATE.replace("/*__DATA__*/null", &json))
}

/// Several result files as one: models, prompts and system prompts that match
/// (same model, same prompt text, same system prompt name) are the same row,
/// so their runs add up.
fn merge(all: &[Results]) -> Result<Results> {
    let Some(first) = all.first() else {
        bail!("no results");
    };
    let mut out = Results {
        created: first.created.clone(),
        system: first.system.clone(),
        systems: Vec::new(),
        effort: first.effort.clone(),
        max_tokens: first.max_tokens,
        runs: first.runs,
        models: Vec::new(),
        prompts: Vec::new(),
        samples: Vec::new(),
    };
    for r in all {
        let mm: Vec<usize> = r
            .models
            .iter()
            .map(|m| match out.models.iter().position(|o| same_model(o, m)) {
                Some(i) => i,
                None => {
                    out.models.push(m.clone());
                    out.models.len() - 1
                }
            })
            .collect();
        let pp: Vec<usize> = r
            .prompts
            .iter()
            .map(
                |p| match out.prompts.iter().position(|o| o.prompt == p.prompt) {
                    Some(i) => i,
                    None => {
                        out.prompts.push(Prompt { ..p.clone() });
                        out.prompts.len() - 1
                    }
                },
            )
            .collect();
        // Results from before several system prompts name only the one.
        let names = if r.systems.is_empty() {
            std::slice::from_ref(&r.system)
        } else {
            &r.systems[..]
        };
        let ss: Vec<usize> = names
            .iter()
            .map(|n| match out.systems.iter().position(|o| o == n) {
                Some(i) => i,
                None => {
                    out.systems.push(n.clone());
                    out.systems.len() - 1
                }
            })
            .collect();
        for s in &r.samples {
            let mut s = s.clone();
            s.model = mm[s.model];
            s.prompt = pp[s.prompt];
            s.system = ss.get(s.system).copied().unwrap_or(0);
            out.samples.push(s);
        }
        if r.effort != out.effort {
            out.effort = "mixed".into();
        }
    }
    out.system = out.systems.join(", ");
    // Run numbers restart per file; renumber so each prompt/system/model counts 1..n.
    let mut seen = std::collections::HashMap::new();
    for s in &mut out.samples {
        let n = seen.entry((s.prompt, s.system, s.model)).or_insert(0usize);
        s.run = *n;
        *n += 1;
    }
    out.runs = seen.values().copied().max().unwrap_or(1);
    Ok(out)
}

fn same_model(a: &ModelSpec, b: &ModelSpec) -> bool {
    a.provider == b.provider && a.model == b.model && a.login == b.login
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bench::Sample;

    fn results(systems: &[&str], system: &str) -> Results {
        let n = systems.len().max(1);
        Results {
            created: "2026-10-26T10:00:00Z".into(),
            system: system.into(),
            systems: systems.iter().map(|s| s.to_string()).collect(),
            effort: "high".into(),
            max_tokens: 100,
            runs: 1,
            models: vec![ModelSpec {
                provider: "anthropic".into(),
                model: "m".into(),
                login: String::new(),
            }],
            prompts: vec![Prompt {
                id: "a".into(),
                title: "a".into(),
                prompt: "hi".into(),
            }],
            samples: (0..n)
                .map(|si| Sample {
                    system: si,
                    ok: true,
                    ..Default::default()
                })
                .collect(),
        }
    }

    #[test]
    fn system_prompts_line_up_across_files() {
        // An old file names its one system prompt; a new one lists two.
        let merged = merge(&[
            results(&[], "compact"),
            results(&["original", "compact"], ""),
        ])
        .unwrap();
        assert_eq!(merged.systems, ["compact", "original"]);
        let by_system: Vec<(usize, usize)> =
            merged.samples.iter().map(|s| (s.system, s.run)).collect();
        assert_eq!(by_system, [(0, 0), (1, 0), (0, 1)]);
        assert_eq!(merged.runs, 2);
    }
}
