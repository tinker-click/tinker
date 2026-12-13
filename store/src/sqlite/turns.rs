//! Turn records and the `/stats` report.

use super::SqliteStore;
use crate::db::Result;
use crate::model::*;
use crate::params;

/// A `turns` row joined with its prompt, for the statistics.
struct TurnRow {
    started_at: i64,
    /// Time the agent was actually working: wall clock minus waiting for the user.
    active_ms: i64,
    first_token_ms: Option<i64>,
    steps: i64,
    tool_calls: i64,
    html_bytes: i64,
    input: i64,
    output: i64,
    cache_read: i64,
    cache_write: i64,
    library: bool,
    fresh: bool,
    outcome: String,
    provider: String,
    model: String,
    prompt: String,
    /// The system prompt's library id, and the JSON array of its sections sent.
    system_prompt: Option<String>,
    prompt_sections: Option<String>,
    /// JSON arrays: sections missed, and tools a first turn left unused.
    prompt_misses: Option<String>,
    tools_unused: Option<String>,
    /// JSON arrays: the tools added because the model asked, and each call
    /// that asked (objects; NULL before library version 29).
    tools_granted: Option<String>,
    tool_requests: Option<String>,
}

/// A JSON array column, empty when NULL or unreadable.
fn list(column: &Option<String>) -> Vec<String> {
    column
        .as_deref()
        .and_then(|s| serde_json::from_str(s).ok())
        .unwrap_or_default()
}

fn avg(v: &[i64]) -> i64 {
    if v.is_empty() {
        0
    } else {
        v.iter().sum::<i64>() / v.len() as i64
    }
}

/// The value below which `pct` percent of the (unsorted) samples fall.
fn percentile(v: &[i64], pct: usize) -> i64 {
    if v.is_empty() {
        return 0;
    }
    let mut s = v.to_vec();
    s.sort_unstable();
    s[((s.len() - 1) * pct + 50) / 100]
}

fn clip(s: &str, max: usize) -> String {
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    match s.char_indices().nth(max) {
        Some((i, _)) => format!("{}…", &s[..i]),
        None => s,
    }
}

impl SqliteStore {
    pub fn insert_turn(&self, t: &TurnRecord) -> Result<()> {
        self.db().execute(
            "INSERT INTO turns(owner, prompt_id, app_id, provider, model, effort, source, fresh, outcome,
                 started_at, duration_ms, wait_ms, lookup_ms, first_token_ms, steps, tool_calls,
                 renders, html_bytes, input_tokens, output_tokens, cache_read, cache_write,
                 system_prompt, prompt_sections, prompt_hash, prompt_misses, tools_unused,
                 tools_offered, tools_called, tools_granted, tool_requests)
             VALUES (owner(), ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24, ?25, ?26, ?27, ?28, ?29, ?30)",
            params![
                t.prompt_id,
                t.app_id,
                t.provider,
                t.model,
                t.effort,
                if t.from_library { "library" } else { "model" },
                t.fresh,
                t.outcome,
                t.started_at,
                t.duration_ms,
                t.wait_ms,
                t.lookup_ms,
                t.first_token_ms,
                t.steps,
                t.tool_calls,
                t.renders,
                t.html_bytes,
                t.usage.input as i64,
                t.usage.output as i64,
                t.usage.cache_read as i64,
                t.usage.cache_write as i64,
                t.system_prompt,
                t.system_prompt
                    .as_ref()
                    .map(|_| serde_json::to_string(&t.prompt_sections).unwrap_or_default()),
                t.prompt_hash,
                t.system_prompt
                    .as_ref()
                    .map(|_| serde_json::to_string(&t.prompt_misses).unwrap_or_default()),
                t.tools_unused
                    .as_ref()
                    .map(|u| serde_json::to_string(u).unwrap_or_default()),
                t.tools_offered
                    .as_ref()
                    .map(|u| serde_json::to_string(u).unwrap_or_default()),
                t.tools_called
                    .as_ref()
                    .map(|u| serde_json::to_string(u).unwrap_or_default()),
                t.tools_granted
                    .as_ref()
                    .map(|u| serde_json::to_string(u).unwrap_or_default()),
                t.tool_requests
                    .as_ref()
                    .map(|u| serde_json::to_string(u).unwrap_or_default()),
            ],
        )?;
        Ok(())
    }

    /// Everything `/stats` shows of this owner's own requests, as one JSON
    /// document (also what the model analyses). Durations are in milliseconds,
    /// times in Unix seconds.
    pub fn stats(&self) -> Result<serde_json::Value> {
        self.stats_of(false)
    }

    /// The same report for every owner in the file together: what an
    /// administrator's `/stats` shows on a server. Nobody's prompts or app
    /// titles are in it, only the numbers, and how many people made them.
    pub fn system_stats(&self) -> Result<serde_json::Value> {
        self.stats_of(true)
    }

    /// How much one owner's library holds, in bytes: their files, and every version of
    /// their apps (also of deleted ones, until they are purged). What a server limits
    /// each account to; read from the sizes kept beside the rows, not from the data.
    pub fn bytes_of(&self, owner: &str) -> Result<u64> {
        let bytes: i64 = self.db().query_row(
            "SELECT COALESCE((SELECT SUM(size) FROM vfiles WHERE owner = ?1), 0)
                  + COALESCE((SELECT SUM(v.html_bytes) FROM app_versions v
                              JOIN apps a ON a.id = v.app_id WHERE a.owner = ?1), 0)",
            [owner],
            |r| r.get(0),
        )?;
        Ok(bytes.max(0) as u64)
    }

    fn stats_of(&self, everyone: bool) -> Result<serde_json::Value> {
        use serde_json::json;
        use std::collections::BTreeMap;

        // The rows each query reads: this owner's, or everyone's.
        let whose = |column: &str| {
            if everyone {
                "1".to_string()
            } else {
                format!("{column} = owner()")
            }
        };
        // What people typed, or the title of what they made: their own only.
        let text = |s: &str| {
            if everyone {
                serde_json::Value::Null
            } else {
                clip(s, 80).into()
            }
        };

        let conn = self.db();
        let rows: Vec<TurnRow> = conn
            .prepare(&format!(
                "SELECT t.started_at, MAX(t.duration_ms - t.wait_ms, 0), t.first_token_ms, t.steps,
                        t.tool_calls, t.html_bytes, t.input_tokens, t.output_tokens, t.cache_read,
                        t.cache_write, t.source = 'library', t.fresh, t.outcome,
                        COALESCE(t.provider, ''), COALESCE(t.model, ''), COALESCE(p.text, ''),
                        t.system_prompt, t.prompt_sections, t.prompt_misses, t.tools_unused,
                        t.tools_granted, t.tool_requests
                 FROM turns t LEFT JOIN prompts p ON p.id = t.prompt_id
                 WHERE {}
                 ORDER BY t.id DESC LIMIT {}",
                whose("t.owner"),
                if everyone { 50_000 } else { 5000 },
            ))?
            .query_map(params![], |r| {
                Ok(TurnRow {
                    started_at: r.get(0)?,
                    active_ms: r.get(1)?,
                    first_token_ms: r.get(2)?,
                    steps: r.get(3)?,
                    tool_calls: r.get(4)?,
                    html_bytes: r.get(5)?,
                    input: r.get(6)?,
                    output: r.get(7)?,
                    cache_read: r.get(8)?,
                    cache_write: r.get(9)?,
                    library: r.get(10)?,
                    fresh: r.get(11)?,
                    outcome: r.get(12)?,
                    provider: r.get(13)?,
                    model: r.get(14)?,
                    prompt: r.get(15)?,
                    system_prompt: r.get(16)?,
                    prompt_sections: r.get(17)?,
                    prompt_misses: r.get(18)?,
                    tools_unused: r.get(19)?,
                    tools_granted: r.get(20)?,
                    tool_requests: r.get(21)?,
                })
            })?
            .collect::<Result<_>>()?;

        let ok = |r: &&TurnRow| r.outcome == "ok";
        let built: Vec<&TurnRow> = rows.iter().filter(|r| !r.library).filter(ok).collect();
        let reopened: Vec<&TurnRow> = rows.iter().filter(|r| r.library).filter(ok).collect();
        let build_ms: Vec<i64> = built
            .iter()
            .filter(|r| r.fresh)
            .map(|r| r.active_ms)
            .collect();
        let refine_ms: Vec<i64> = built
            .iter()
            .filter(|r| !r.fresh)
            .map(|r| r.active_ms)
            .collect();
        let reopen_ms: Vec<i64> = reopened.iter().map(|r| r.active_ms).collect();
        let first_tokens: Vec<i64> = built.iter().filter_map(|r| r.first_token_ms).collect();
        let count = |outcome: &str| rows.iter().filter(|r| r.outcome == outcome).count();

        let (mut input, mut output, mut cache_read, mut cache_write) = (0i64, 0i64, 0i64, 0i64);
        for r in &rows {
            input += r.input;
            output += r.output;
            cache_read += r.cache_read;
            cache_write += r.cache_write;
        }
        let prompt_total = input + cache_read + cache_write;
        let cache_hit_ratio = if prompt_total > 0 {
            cache_read as f64 / prompt_total as f64
        } else {
            0.0
        };
        // What reopening saved: each reopened app would otherwise have been built.
        let typical_build = percentile(&build_ms, 50);
        let time_saved_ms =
            (typical_build * reopened.len() as i64 - reopen_ms.iter().sum::<i64>()).max(0);

        // Per model: only turns that called it.
        let mut groups: BTreeMap<(String, String), Vec<&TurnRow>> = BTreeMap::new();
        for r in rows.iter().filter(|r| !r.library && !r.model.is_empty()) {
            groups
                .entry((r.provider.clone(), r.model.clone()))
                .or_default()
                .push(r);
        }
        let mut by_model: Vec<serde_json::Value> = groups
            .into_iter()
            .map(|((provider, model), g)| {
                let done: Vec<&&TurnRow> = g.iter().filter(|r| r.outcome == "ok").collect();
                let active: Vec<i64> = done.iter().map(|r| r.active_ms).collect();
                let first: Vec<i64> = done.iter().filter_map(|r| r.first_token_ms).collect();
                let out: i64 = g.iter().map(|r| r.output).sum();
                // Output tokens per second of generation (after the first token).
                let gen_ms: i64 = done
                    .iter()
                    .map(|r| (r.active_ms - r.first_token_ms.unwrap_or(0)).max(0))
                    .sum();
                json!({
                    "provider": provider,
                    "model": model,
                    "turns": g.len(),
                    "ok": done.len(),
                    "errors": g.iter().filter(|r| matches!(r.outcome.as_str(), "error" | "refused")).count(),
                    "cancelled": g.iter().filter(|r| r.outcome == "cancelled").count(),
                    "avg_ms": avg(&active),
                    "median_ms": percentile(&active, 50),
                    "p90_ms": percentile(&active, 90),
                    "avg_first_token_ms": avg(&first),
                    "avg_steps": if g.is_empty() { 0.0 } else { g.iter().map(|r| r.steps).sum::<i64>() as f64 / g.len() as f64 },
                    "avg_app_kb": avg(&done.iter().filter(|r| r.html_bytes > 0).map(|r| r.html_bytes / 1024).collect::<Vec<_>>()),
                    "input_tokens": g.iter().map(|r| r.input).sum::<i64>(),
                    "output_tokens": out,
                    "cache_read_tokens": g.iter().map(|r| r.cache_read).sum::<i64>(),
                    "output_tokens_per_sec": if gen_ms > 0 { (out as f64 * 1000.0 / gen_ms as f64).round() } else { 0.0 },
                })
            })
            .collect();
        by_model.sort_by_key(|m| std::cmp::Reverse(m["turns"].as_u64().unwrap_or(0)));

        // Per system prompt: the turns that called the model with it.
        let mut prompts: BTreeMap<String, Vec<&TurnRow>> = BTreeMap::new();
        for r in rows.iter().filter(|r| !r.library) {
            if let Some(id) = &r.system_prompt {
                prompts.entry(id.clone()).or_default().push(r);
            }
        }
        let mut by_system_prompt: Vec<serde_json::Value> = prompts
            .into_iter()
            .map(|(id, g)| {
                let active: Vec<i64> = g
                    .iter()
                    .filter(|r| r.outcome == "ok")
                    .map(|r| r.active_ms)
                    .collect();
                // How many of these turns got each marked section.
                let mut sections: BTreeMap<String, usize> = BTreeMap::new();
                // And how many needed one that was left out (its tools were called).
                let mut misses: BTreeMap<String, usize> = BTreeMap::new();
                for r in &g {
                    for s in list(&r.prompt_sections) {
                        *sections.entry(s).or_default() += 1;
                    }
                    for s in list(&r.prompt_misses) {
                        *misses.entry(s).or_default() += 1;
                    }
                }
                json!({
                    "system_prompt": id,
                    "turns": g.len(),
                    "median_ms": percentile(&active, 50),
                    "avg_input_tokens": avg(&g.iter().map(|r| r.input + r.cache_read + r.cache_write).collect::<Vec<_>>()),
                    "sections": sections,
                    "turns_with_misses": g.iter().filter(|r| !list(&r.prompt_misses).is_empty()).count(),
                    "misses": misses,
                })
            })
            .collect();
        by_system_prompt.sort_by_key(|m| std::cmp::Reverse(m["turns"].as_u64().unwrap_or(0)));

        // First turns of conversations: how often each offered tool went unused.
        let first: Vec<&TurnRow> = rows.iter().filter(|r| r.tools_unused.is_some()).collect();
        let mut unused: BTreeMap<String, usize> = BTreeMap::new();
        for r in &first {
            for t in list(&r.tools_unused) {
                *unused.entry(t).or_default() += 1;
            }
        }

        // The calls asking for more tools (`request_tools`, `find_tools`): how
        // often each ended how, what was added, and what was asked for by name
        // and not given (and why). Newest turn first, each turn's calls in order.
        let mut calls: Vec<(i64, serde_json::Value)> = Vec::new();
        let mut recorded = 0;
        let mut with_requests = 0;
        let mut granted: BTreeMap<String, usize> = BTreeMap::new();
        for r in &rows {
            let entries: Vec<serde_json::Value> = r
                .tool_requests
                .as_deref()
                .and_then(|s| serde_json::from_str(s).ok())
                .unwrap_or_default();
            if r.tool_requests.is_some() {
                recorded += 1;
            }
            if !entries.is_empty() {
                with_requests += 1;
            }
            for t in list(&r.tools_granted) {
                *granted.entry(t).or_default() += 1;
            }
            calls.extend(entries.into_iter().map(|e| (r.started_at, e)));
        }
        let field = |e: &serde_json::Value, key: &str| e[key].as_str().unwrap_or_default().to_string();
        let mut by_tool: BTreeMap<String, usize> = BTreeMap::new();
        let mut by_outcome: BTreeMap<String, usize> = BTreeMap::new();
        let mut not_given: BTreeMap<String, BTreeMap<String, usize>> = BTreeMap::new();
        let mut clarifier_ms = Vec::new();
        for (_, e) in &calls {
            *by_tool.entry(field(e, "tool")).or_default() += 1;
            *by_outcome.entry(field(e, "outcome")).or_default() += 1;
            for d in e["decisions"].as_array().into_iter().flatten() {
                if d["added"] != true {
                    *not_given
                        .entry(field(d, "name"))
                        .or_default()
                        .entry(field(d, "why"))
                        .or_default() += 1;
                }
            }
            if let Some(ms) = e["ms"].as_i64() {
                clarifier_ms.push(ms);
            }
        }
        let recent_requests: Vec<serde_json::Value> = calls
            .iter()
            .take(10)
            .map(|(at, e)| {
                json!({
                    "at": at,
                    "tool": e["tool"],
                    "outcome": e["outcome"],
                    "why": e["why"],
                    "names": e.get("names"),
                    // The model's words, taken from the request: their own only.
                    "purpose": e["purpose"].as_str().map(text),
                    "reason": e["reason"].as_str().map(text),
                    "granted": e["granted"],
                })
            })
            .collect();

        let mut slowest: Vec<&&TurnRow> = built.iter().collect();
        slowest.sort_by_key(|r| std::cmp::Reverse(r.active_ms));
        let slowest: Vec<_> = slowest
            .into_iter()
            .take(5)
            .map(|r| {
                json!({
                    "prompt": text(&r.prompt),
                    "model": r.model,
                    "ms": r.active_ms,
                    "steps": r.steps,
                    "output_tokens": r.output,
                })
            })
            .collect();
        let recent: Vec<_> = rows
            .iter()
            .take(12)
            .map(|r| {
                json!({
                    "at": r.started_at,
                    "prompt": text(&r.prompt),
                    "model": if r.library { "(library)" } else { r.model.as_str() },
                    "outcome": r.outcome,
                    "system_prompt": r.system_prompt,
                    "ms": r.active_ms,
                    "tool_calls": r.tool_calls,
                    "output_tokens": r.output,
                })
            })
            .collect();

        let per = |sql: &str| -> Result<Vec<serde_json::Value>> {
            conn.prepare(sql)?
                .query_map(params![], |r| {
                    Ok(json!({
                        "label": r.get::<_, String>(0)?,
                        "turns": r.get::<_, i64>(1)?,
                        "from_library": r.get::<_, i64>(2)?,
                        "tokens": r.get::<_, i64>(3)?,
                    }))
                })?
                .collect()
        };
        let mine = whose("owner");
        let mut by_day = per(&format!(
            "SELECT date(started_at, 'unixepoch', 'localtime') d, COUNT(*), SUM(source = 'library'),
                    SUM(input_tokens + output_tokens + cache_read + cache_write)
             FROM turns WHERE {mine} GROUP BY d ORDER BY d DESC LIMIT 14"
        ))?;
        by_day.reverse();
        let by_hour = per(&format!(
            "SELECT strftime('%H', started_at, 'unixepoch', 'localtime') h, COUNT(*), SUM(source = 'library'), 0
             FROM turns WHERE {mine} GROUP BY h ORDER BY h"
        ))?;

        let top_apps: Vec<serde_json::Value> = if everyone {
            Vec::new()
        } else {
            conn.prepare("SELECT title, use_count FROM apps WHERE owner = owner() AND deleted_at IS NULL ORDER BY use_count DESC, last_used_at DESC LIMIT 5")?
                .query_map(params![], |r| {
                    Ok(json!({ "title": r.get::<_, String>(0)?, "uses": r.get::<_, i64>(1)? }))
                })?
                .collect::<Result<_>>()?
        };
        let count_of = |sql: &str| conn.query_row(sql, params![], |r| r.get::<_, i64>(0));
        // How many people the numbers come from, and how many were active lately.
        let people = if everyone {
            let since = |days: i64| {
                count_of(&format!(
                    "SELECT COUNT(DISTINCT owner) FROM turns WHERE started_at >= {}",
                    now() - days * 86_400
                ))
            };
            json!({
                "with_requests": count_of("SELECT COUNT(DISTINCT owner) FROM turns")?,
                "active_last_7_days": since(7)?,
                "active_last_30_days": since(30)?,
            })
        } else {
            serde_json::Value::Null
        };

        Ok(json!({
            "scope": if everyone { "system" } else { "own" },
            "people": people,
            "generated_at": now(),
            "first_turn_at": rows.last().map(|r| r.started_at),
            "turns": {
                "total": rows.len(),
                "ok": count("ok"),
                "errors": count("error") + count("refused"),
                "cancelled": count("cancelled"),
                "built_by_model": built.len(),
                "reopened_from_library": reopened.len(),
                "new_builds": build_ms.len(),
                "refinements": refine_ms.len(),
            },
            "timing_ms": {
                "build": { "avg": avg(&build_ms), "median": percentile(&build_ms, 50), "p90": percentile(&build_ms, 90), "fastest": build_ms.iter().min().copied().unwrap_or(0), "slowest": build_ms.iter().max().copied().unwrap_or(0) },
                "refinement": { "avg": avg(&refine_ms), "median": percentile(&refine_ms, 50), "p90": percentile(&refine_ms, 90) },
                "reopen": { "avg": avg(&reopen_ms), "median": percentile(&reopen_ms, 50) },
                "avg_first_token": avg(&first_tokens),
                "estimated_time_saved_by_library": time_saved_ms,
            },
            "work": {
                "avg_steps": if built.is_empty() { 0.0 } else { built.iter().map(|r| r.steps).sum::<i64>() as f64 / built.len() as f64 },
                "tool_calls": rows.iter().map(|r| r.tool_calls).sum::<i64>(),
                "avg_app_kb": avg(&built.iter().filter(|r| r.html_bytes > 0).map(|r| r.html_bytes / 1024).collect::<Vec<_>>()),
            },
            "tokens": {
                "input": input,
                "output": output,
                "cache_read": cache_read,
                "cache_write": cache_write,
                "cache_hit_ratio": (cache_hit_ratio * 1000.0).round() / 1000.0,
                "avg_output_per_model_turn": if built.is_empty() { 0 } else { built.iter().map(|r| r.output).sum::<i64>() / built.len() as i64 },
            },
            "by_model": by_model,
            "by_system_prompt": by_system_prompt,
            "first_turn_tools": { "turns": first.len(), "unused": unused },
            "tool_requests": {
                "turns_recorded": recorded,
                "turns_with_requests": with_requests,
                "calls": calls.len(),
                "by_tool": by_tool,
                "by_outcome": by_outcome,
                "granted": granted,
                "asked_but_not_given": not_given,
                "avg_clarifier_ms": avg(&clarifier_ms),
                "recent": recent_requests,
            },
            "by_day": by_day,
            "by_hour_of_day": by_hour,
            "slowest_builds": slowest,
            "recent_turns": recent,
            "library": {
                "saved_apps": count_of(&format!("SELECT COUNT(*) FROM apps WHERE {mine} AND deleted_at IS NULL"))?,
                "prompts_logged": count_of(&format!("SELECT COUNT(*) FROM prompts WHERE {mine}"))?,
                "most_used": top_apps,
            },
            "notes": "Timings exclude time spent waiting for the user (approvals, choices). Turns recorded before statistics existed are absent. Token counts are 0 for servers that do not report usage.",
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_turns_and_summarises_them() {
        let c = SqliteStore::in_memory();
        let empty = c.stats().unwrap();
        assert_eq!(empty["turns"]["total"], 0);

        let p = c.log_prompt("tic tac toe").unwrap();
        let app = c
            .insert_app("tic tac toe", "Tic Tac Toe", "<b/>", "anthropic", "m", "")
            .unwrap();
        let turn = |library: bool, model: &str, ms: i64, outcome: &'static str| TurnRecord {
            prompt_id: Some(p),
            app_id: Some(app),
            provider: "anthropic".into(),
            model: model.into(),
            from_library: library,
            fresh: true,
            outcome: outcome.to_string(),
            started_at: now(),
            duration_ms: ms + 500,
            wait_ms: 500,
            first_token_ms: Some(1000),
            steps: 2,
            html_bytes: 4096,
            usage: TokenUsage {
                input: 100,
                output: 900,
                cache_read: 300,
                cache_write: 0,
            },
            ..Default::default()
        };
        c.insert_turn(&turn(false, "m", 20_000, "ok")).unwrap();
        c.insert_turn(&turn(false, "m", 30_000, "ok")).unwrap();
        c.insert_turn(&turn(false, "m", 5_000, "cancelled"))
            .unwrap();
        c.insert_turn(&turn(true, "m", 100, "ok")).unwrap();
        c.insert_turn(&TurnRecord {
            system_prompt: Some("compact".into()),
            prompt_sections: vec!["Email (`email`)".into(), "Themes".into()],
            prompt_hash: Some("0123456789abcdef".into()),
            ..turn(false, "m", 10_000, "ok")
        })
        .unwrap();
        c.insert_turn(&TurnRecord {
            system_prompt: Some("compact".into()),
            prompt_sections: vec!["Themes".into()],
            prompt_misses: vec!["Email (`email`)".into()],
            tools_unused: Some(vec!["split_ui".into(), "create_theme".into()]),
            ..turn(false, "m", 12_000, "ok")
        })
        .unwrap();

        let s = c.stats().unwrap();
        let by_prompt = &s["by_system_prompt"];
        assert_eq!(by_prompt.as_array().unwrap().len(), 1);
        assert_eq!(by_prompt[0]["system_prompt"], "compact");
        assert_eq!(by_prompt[0]["turns"], 2);
        assert_eq!(by_prompt[0]["avg_input_tokens"], 400);
        assert_eq!(by_prompt[0]["sections"]["Themes"], 2);
        assert_eq!(by_prompt[0]["sections"]["Email (`email`)"], 1);
        assert_eq!(by_prompt[0]["turns_with_misses"], 1);
        assert_eq!(by_prompt[0]["misses"]["Email (`email`)"], 1);
        assert_eq!(s["first_turn_tools"]["turns"], 1);
        assert_eq!(s["first_turn_tools"]["unused"]["split_ui"], 1);
        assert_eq!(s["recent_turns"][0]["system_prompt"], "compact");
        // Turns from before the column count as not recorded.
        assert_eq!(s["tool_requests"]["turns_recorded"], 0);
        assert_eq!(s["tool_requests"]["calls"], 0);
        let stored: (Option<String>, Option<String>) = c
            .db()
            .query_row(
                "SELECT prompt_sections, prompt_hash FROM turns WHERE prompt_hash IS NOT NULL",
                params![],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(stored.0.as_deref(), Some(r#"["Email (`email`)","Themes"]"#));
        // Turns without a prompt (older ones, or reopened from the library) keep NULL.
        let without: i64 = c
            .db()
            .query_row("SELECT COUNT(*) FROM turns WHERE system_prompt IS NULL AND prompt_sections IS NULL", params![], |r| r.get(0))
            .unwrap();
        assert_eq!(without, 4);
        assert_eq!(s["turns"]["total"], 6);
        assert_eq!(s["turns"]["reopened_from_library"], 1);
        assert_eq!(s["turns"]["cancelled"], 1);
        // Waiting for the user is not counted as work.
        assert_eq!(s["timing_ms"]["build"]["slowest"], 30_000);
        assert_eq!(
            s["timing_ms"]["estimated_time_saved_by_library"],
            // The median build (20 s of 10, 12, 20 and 30) minus the reopen.
            20_000 - 100
        );
        assert_eq!(s["by_model"][0]["turns"], 5);
        assert_eq!(s["by_model"][0]["ok"], 4);
        assert_eq!(s["tokens"]["output"], 5400);
        assert_eq!(s["slowest_builds"][0]["prompt"], "tic tac toe");
        assert_eq!(s["library"]["saved_apps"], 1);

        // The calls asking for tools.
        c.insert_turn(&TurnRecord {
            tools_granted: Some(vec!["write_file".into()]),
            tool_requests: Some(vec![
                serde_json::json!({ "tool": "request_tools", "by": "name", "names": ["write_file", "run_command"],
                    "reason": "save the notes", "outcome": "granted", "why": "left out of this request",
                    "decisions": [
                        { "name": "write_file", "added": true, "why": "left out of this request" },
                        { "name": "run_command", "added": false, "why": "the user said no" },
                    ],
                    "granted": ["write_file"] }),
                serde_json::json!({ "tool": "find_tools", "by": "purpose", "purpose": "send it by email",
                    "outcome": "refused", "why": "the prompt clarifier: the purpose does not follow from the requests",
                    "ms": 300, "granted": [] }),
            ]),
            ..turn(false, "m", 9_000, "ok")
        })
        .unwrap();
        c.insert_turn(&TurnRecord {
            tools_granted: Some(vec![]),
            tool_requests: Some(vec![]),
            ..turn(false, "m", 9_000, "ok")
        })
        .unwrap();
        let t = &c.stats().unwrap()["tool_requests"];
        assert_eq!(t["turns_recorded"], 2);
        assert_eq!(t["turns_with_requests"], 1);
        assert_eq!(t["calls"], 2);
        assert_eq!(t["by_tool"]["request_tools"], 1);
        assert_eq!(t["by_tool"]["find_tools"], 1);
        assert_eq!(t["by_outcome"]["granted"], 1);
        assert_eq!(t["by_outcome"]["refused"], 1);
        assert_eq!(t["granted"]["write_file"], 1);
        assert_eq!(t["asked_but_not_given"]["run_command"]["the user said no"], 1);
        assert_eq!(t["avg_clarifier_ms"], 300);
        // The newer turn (with no calls) comes first; this one's calls in order.
        assert_eq!(t["recent"][0]["tool"], "request_tools");
        assert_eq!(t["recent"][1]["purpose"], "send it by email");

        // Deleting the app keeps the statistics.
        c.clear_apps().unwrap();
        assert_eq!(c.stats().unwrap()["turns"]["total"], 8);
        assert_eq!(s["scope"], "own");
    }

    #[test]
    fn each_owner_sees_their_own_and_the_system_sees_everyone_without_their_words() {
        let base = SqliteStore::in_memory();
        let ann = base.for_owner("ann").unwrap();
        let bob = base.for_owner("bob").unwrap();
        let turn = |s: &SqliteStore, n: usize| {
            let p = s.log_prompt("a secret plan").unwrap();
            s.insert_app("a secret plan", "Secret", "<b/>", "anthropic", "m", "")
                .unwrap();
            for _ in 0..n {
                s.insert_turn(&TurnRecord {
                    prompt_id: Some(p),
                    model: "m".into(),
                    fresh: true,
                    outcome: "ok".into(),
                    started_at: now(),
                    duration_ms: 1000,
                    ..Default::default()
                })
                .unwrap();
            }
        };
        turn(&ann, 2);
        turn(&bob, 3);

        let a = ann.stats().unwrap();
        assert_eq!(a["scope"], "own");
        assert_eq!(a["turns"]["total"], 2);
        assert_eq!(a["library"]["saved_apps"], 1);
        assert_eq!(a["recent_turns"][0]["prompt"], "a secret plan");
        assert_eq!(bob.stats().unwrap()["turns"]["total"], 3);

        let all = base.system_stats().unwrap();
        assert_eq!(all["scope"], "system");
        assert_eq!(all["turns"]["total"], 5);
        assert_eq!(all["library"]["saved_apps"], 2);
        assert_eq!(all["people"]["with_requests"], 2);
        assert_eq!(all["people"]["active_last_7_days"], 2);
        let text = all.to_string();
        assert!(!text.contains("secret"), "{text}");
    }
}
