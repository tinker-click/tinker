//! Finding saved apps for a request, and earlier prompts.

use super::SqliteStore;
use crate::db::{Optional, Result};
use crate::fuzzy;
use crate::model::*;
use crate::params;

impl SqliteStore {
    /// Saved apps scoring at least `min_score` against the request, best first
    /// (ties broken by most recent use).
    pub fn rank(&self, prompt: &str, min_score: f32, limit: usize) -> Result<Vec<Ranked>> {
        let conn = self.db();
        let mut stmt = conn.prepare(
            "SELECT id, title, prompt, use_count, created_at, last_used_at, language, public, category, design_system, completed FROM apps
             WHERE owner = owner() AND deleted_at IS NULL ORDER BY last_used_at DESC LIMIT 5000",
        )?;
        let rows = stmt.query_map(params![], |r| {
            Ok(AppSummary {
                id: r.get(0)?,
                title: r.get(1)?,
                prompt: r.get(2)?,
                use_count: r.get(3)?,
                created_at: r.get(4)?,
                last_used_at: r.get(5)?,
                language: r.get(6)?,
                public: r.get::<_, i64>(7)? != 0,
                downloaded: false,
                category: r.get(8)?,
                design_system: r.get(9)?,
                completed: r.get::<_, i64>(10)? != 0,
            })
        })?;
        let mut ranked: Vec<Ranked> = rows
            .filter_map(Result::ok)
            .map(|app| {
                let score = fuzzy::app_score(prompt, &app.title, &app.prompt);
                Ranked { app, score }
            })
            .filter(|r| r.score >= min_score)
            .collect();
        // Stable sort keeps the recency order among equal scores.
        ranked.sort_by(|a, b| b.score.total_cmp(&a.score));
        ranked.truncate(limit);
        Ok(ranked)
    }

    /// Distinct prompts, most recent first. Slash commands (typed with "/" or "\") that a client logged are left out.
    pub fn recent_prompts(&self, limit: usize) -> Result<Vec<String>> {
        let conn = self.db();
        let mut stmt = conn.prepare(
            "SELECT text FROM prompts WHERE owner = owner() AND trim(text) <> ''
             AND substr(ltrim(text), 1, 1) NOT IN ('/', '\\')
             GROUP BY text ORDER BY MAX(id) DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map([limit as i64], |r| r.get(0))?;
        rows.collect()
    }

    /// Earlier requests with their follow-ups, the latest conversation first.
    /// Conversations that started with the same request are one thread; slash
    /// commands a client logged are left out.
    pub fn prompt_threads(&self, limit: usize) -> Result<Vec<PromptThread>> {
        let conn = self.db();
        let mut stmt = conn.prepare(
            "SELECT p.text, r.text, t.duration_ms,
                    t.input_tokens + t.output_tokens + t.cache_read + t.cache_write, NULLIF(t.model, '')
             FROM prompts p LEFT JOIN prompts r ON r.id = p.root_id
             LEFT JOIN turns t ON t.prompt_id = p.id
             WHERE p.owner = owner() AND trim(p.text) <> '' ORDER BY p.id DESC, t.id DESC LIMIT 5000",
        )?;
        type Row = (
            String,
            Option<String>,
            Option<i64>,
            Option<i64>,
            Option<String>,
        );
        let rows: Vec<Row> = stmt
            .query_map(params![], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })?
            .collect::<Result<_>>()?;
        let is_command = |t: &str| t.trim_start().starts_with(['/', '\\']);
        let mut threads: Vec<PromptThread> = Vec::new();
        let mut index: std::collections::HashMap<String, usize> = Default::default();
        for (text, root, ms, tokens, model) in rows {
            if is_command(&text) {
                continue;
            }
            let root = root.filter(|r| !is_command(r) && *r != text);
            let key = root.clone().unwrap_or_else(|| text.clone());
            let i = *index.entry(key.clone()).or_insert_with(|| {
                threads.push(PromptThread {
                    text: key,
                    follow_ups: Vec::new(),
                    costs: Default::default(),
                });
                threads.len() - 1
            });
            // The newest turn comes first: it is the one shown.
            if let (Some(ms), Some(tokens)) = (ms, tokens) {
                threads[i]
                    .costs
                    .entry(text.clone())
                    .or_insert(PromptCost { ms, tokens, model });
            }
            if root.is_some() && !threads[i].follow_ups.contains(&text) {
                threads[i].follow_ups.push(text);
            }
        }
        threads.truncate(limit);
        for t in &mut threads {
            t.follow_ups.reverse(); // in the order they were asked
        }
        Ok(threads)
    }

    /// Make a prompt a follow-up of `root` (the first request of its
    /// conversation), or a first request itself with `None`.
    pub fn set_prompt_root(&self, prompt_id: i64, root: Option<i64>) -> Result<()> {
        self.db().execute(
            "UPDATE prompts SET root_id = ?2 WHERE id = ?1 AND owner = owner()
             AND (?2 IS NULL OR (?2 <> ?1 AND EXISTS (SELECT 1 FROM prompts WHERE id = ?2 AND owner = owner())))",
            params![prompt_id, root],
        )?;
        Ok(())
    }

    /// Forget a prompt: every time it was asked, and with `thread` the follow-ups
    /// asked after it too. Apps it made keep their own copy. Gives the rows removed.
    pub fn delete_prompt(&self, text: &str, thread: bool) -> Result<usize> {
        let conn = self.db();
        let mut n = 0;
        if thread {
            n += conn.execute(
                "DELETE FROM prompts WHERE owner = owner()
                 AND root_id IN (SELECT id FROM prompts WHERE owner = owner() AND text = ?1)",
                [text],
            )?;
        }
        n += conn.execute(
            "DELETE FROM prompts WHERE owner = owner() AND text = ?1",
            [text],
        )?;
        Ok(n)
    }

    /// An app with exactly this HTML, if one is already saved.
    pub fn find_by_html(&self, html: &str) -> Result<Option<i64>> {
        self.db()
            .query_row(
                "SELECT id FROM apps WHERE html = ?1 AND owner = owner() AND deleted_at IS NULL LIMIT 1",
                [html],
                |r| r.get(0),
            )
            .optional()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stores_ranks_and_refines_apps() {
        assert_eq!(normalize("  Make a   Timer. "), "make a timer");
        let c = SqliteStore::in_memory();
        let p = c.log_prompt("I want to play tic tac toe").unwrap();
        let id = c
            .insert_app(
                "I want to play tic tac toe",
                "Tic Tac Toe",
                "<b>1</b>",
                "anthropic",
                "m",
                "",
            )
            .unwrap();
        c.link_prompt(p, id, false).unwrap();
        c.insert_app(
            "currency converter",
            "Converter",
            "<i>2</i>",
            "anthropic",
            "m",
            "",
        )
        .unwrap();

        let hits = c.rank("tic tac toe please", 0.5, 5).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].app.id, id);
        assert_eq!(
            c.rank("convert dollars", 0.5, 5).unwrap()[0].app.title,
            "Converter"
        );
        assert!(c.rank("weather", 0.2, 5).unwrap().is_empty());

        c.update_app(id, "bigger board", "<b>v2</b>", "anthropic", "m")
            .unwrap();
        assert_eq!(c.get(id).unwrap().unwrap().html, "<b>v2</b>");
        let ranked = c.rank("tic tac toe", 0.5, 5).unwrap();
        assert_eq!(
            ranked[0].app.prompt,
            "I want to play tic tac toe → bigger board"
        );

        c.log_prompt("I want to play tic tac toe").unwrap();
        c.log_prompt("weather").unwrap();
        // slash commands, typed with either slash, are not recalled
        c.log_prompt("\\my-apps").unwrap();
        c.log_prompt(" /help").unwrap();
        assert_eq!(
            c.recent_prompts(10).unwrap(),
            vec![
                "weather".to_string(),
                "I want to play tic tac toe".to_string()
            ]
        );
        assert_eq!(c.list_apps().unwrap().len(), 2);
        assert!(c.delete_app(id).unwrap());
        assert!(!c.delete_app(id).unwrap());
        assert!(c.rank("tic tac toe", 0.5, 5).unwrap().is_empty());
        assert_eq!(c.list_apps().unwrap().len(), 1);

        c.clear_apps().unwrap();
        assert_eq!(c.count_apps().unwrap(), 0);
        assert!(c.get(id).unwrap().is_none());
    }
}
