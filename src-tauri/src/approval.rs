//! Claude Code-style permission prompts: every system operation is shown to the
//! user, who can allow it once, allow it for the session, or deny it.

use crate::{
    state::{AppState, TaskId},
    tools::SysOp,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    sync::Mutex,
};
use tauri::{AppHandle, Emitter};
use tenkts_store::Store;
use tokio::sync::oneshot;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Decision {
    Once,
    Session,
    Deny,
}

#[derive(Clone, Serialize)]
struct ApprovalRequest {
    id: String,
    task: TaskId,
    origin: &'static str,
    title: &'static str,
    detail: String,
    session_label: String,
}

/// A dialog waiting for its answer: the task, the `allow_key`, and who to tell.
type PendingApproval = (TaskId, String, oneshot::Sender<Decision>);

#[derive(Default)]
pub struct Approvals {
    pending: Mutex<HashMap<String, PendingApproval>>,
    /// "Allow for session" grants, scoped to the task that got them.
    allowed: Mutex<HashSet<(TaskId, String)>>,
    /// Hosts allowed for web requests in any task; persisted in the library.
    hosts: Mutex<Option<HashSet<String>>>,
}

impl Approvals {
    /// Ask the user (unless already allowed for the session). `origin` is
    /// "agent" for model tool calls and "widget" for calls from generated UI.
    pub async fn ask(
        &self,
        app: &AppHandle,
        state: &AppState,
        task: TaskId,
        origin: &'static str,
        op: &SysOp,
    ) -> bool {
        if !op.needs_approval() || crate::connectors::call_needs_no_approval(state, op) {
            return true;
        }
        let cache: &dyn Store = &*state.cache;
        let host = op.remembered_host();
        if let Some(h) = &host {
            let mut hosts = self.hosts.lock().unwrap();
            let hosts = hosts.get_or_insert_with(|| cache.allowed_hosts().into_iter().collect());
            if hosts.contains(h) {
                return true;
            }
        }
        let key = (task, op.allow_key());
        let rx = {
            // Held through the request, so `grant` either stops this call here or clears its dialog.
            let mut pending = self.pending.lock().unwrap();
            if self.allowed.lock().unwrap().contains(&key) {
                return true;
            }
            let id = uuid::Uuid::new_v4().to_string();
            let (tx, rx) = oneshot::channel();
            pending.insert(id.clone(), (task, key.1.clone(), tx));
            let _ = app.emit(
                "approval://request",
                ApprovalRequest {
                    id,
                    task,
                    origin,
                    title: op.title(),
                    detail: op.detail_with(cache),
                    session_label: op.session_label(),
                },
            );
            rx
        };
        match rx.await {
            Ok(Decision::Once) => true,
            Ok(Decision::Session) => {
                if let Some(h) = host {
                    cache.allow_host(&h);
                    self.hosts
                        .lock()
                        .unwrap()
                        .get_or_insert_with(Default::default)
                        .insert(h);
                } else {
                    let ids = self.grant(key);
                    if !ids.is_empty() {
                        let _ = app.emit("approval://clear", serde_json::json!({ "ids": ids }));
                    }
                }
                true
            }
            Ok(Decision::Deny) | Err(_) => false,
        }
    }

    /// Remember "allow for session", and let through the calls of that task
    /// already waiting on the same question (an app often sends several at
    /// once). Returns the ids of their dialogs, which are no longer needed.
    fn grant(&self, (task, key): (TaskId, String)) -> Vec<String> {
        let mut pending = self.pending.lock().unwrap();
        let ids: Vec<String> = pending
            .iter()
            .filter(|(_, (t, k, _))| *t == task && *k == key)
            .map(|(id, _)| id.clone())
            .collect();
        for id in &ids {
            if let Some((_, _, tx)) = pending.remove(id) {
                let _ = tx.send(Decision::Once);
            }
        }
        self.allowed.lock().unwrap().insert((task, key));
        ids
    }

    pub fn revoke_host(&self, cache: &dyn Store, host: &str) {
        cache.remove_host(host);
        if let Some(h) = self.hosts.lock().unwrap().as_mut() {
            h.remove(host);
        }
    }

    /// Re-read the saved hosts on next use (after the library was replaced).
    pub fn reload_hosts(&self) {
        *self.hosts.lock().unwrap() = None;
    }

    pub fn resolve(&self, id: &str, decision: Decision) -> bool {
        match self.pending.lock().unwrap().remove(id) {
            Some((_, _, tx)) => tx.send(decision).is_ok(),
            None => false,
        }
    }

    /// Deny everything outstanding for a task (dropping the senders) and close
    /// its dialogs.
    pub fn cancel_task(&self, app: &AppHandle, task: TaskId) {
        let mut pending = self.pending.lock().unwrap();
        let ids: Vec<String> = pending
            .iter()
            .filter(|(_, (t, _, _))| *t == task)
            .map(|(id, _)| id.clone())
            .collect();
        for id in &ids {
            pending.remove(id);
        }
        let _ = app.emit("approval://clear", serde_json::json!({ "ids": ids }));
    }

    pub fn forget_task(&self, task: TaskId) {
        self.allowed.lock().unwrap().retain(|(t, _)| *t != task);
    }
}

/// "You've built something like this before": the user picks a saved app
/// (`Some(id)`) or asks for a new one (`None`).
#[derive(Default)]
pub struct Choices {
    pending: Mutex<HashMap<String, PendingChoice>>,
}

type PendingChoice = (TaskId, oneshot::Sender<Option<i64>>);

impl Choices {
    pub async fn ask<T: Serialize>(
        &self,
        app: &AppHandle,
        task: TaskId,
        options: &[T],
    ) -> Option<i64> {
        self.ask_like(app, task, options, None).await
    }

    /// `ask`, or with `like` the apps a `/like-app` name could mean: the page
    /// asks which one was meant, and `None` stops the request.
    pub async fn ask_like<T: Serialize>(
        &self,
        app: &AppHandle,
        task: TaskId,
        options: &[T],
        like: Option<&str>,
    ) -> Option<i64> {
        let id = uuid::Uuid::new_v4().to_string();
        let (tx, rx) = oneshot::channel();
        self.pending.lock().unwrap().insert(id.clone(), (task, tx));
        let _ = app.emit(
            "agent://choose",
            serde_json::json!({ "id": id, "task": task, "options": options, "like": like }),
        );
        rx.await.ok().flatten()
    }

    pub fn resolve(&self, id: &str, app_id: Option<i64>) -> bool {
        match self.pending.lock().unwrap().remove(id) {
            Some((_, tx)) => tx.send(app_id).is_ok(),
            None => false,
        }
    }

    pub fn cancel_task(&self, task: TaskId) {
        self.pending.lock().unwrap().retain(|_, (t, _)| *t != task);
    }
}

/// The `/model-tools` review: after a request, the page shows the tools the
/// prompt clarifier picked (`selected`) and the others (`unselected`), and the
/// user says which to offer. `None` when the turn stopped first.
#[derive(Default)]
pub struct ToolReviews {
    pending: Mutex<HashMap<String, PendingReview>>,
}

type PendingReview = (TaskId, oneshot::Sender<Vec<String>>);

impl ToolReviews {
    pub async fn ask(
        &self,
        app: &AppHandle,
        task: TaskId,
        selected: &[&str],
        unselected: &[&str],
        said: &[(String, tinker_core::clarify::Said)],
    ) -> Option<Vec<String>> {
        let id = uuid::Uuid::new_v4().to_string();
        let (tx, rx) = oneshot::channel();
        self.pending.lock().unwrap().insert(id.clone(), (task, tx));
        // What the prompt clarifier said of each tool, by name.
        let said: serde_json::Map<String, serde_json::Value> = said
            .iter()
            .map(|(name, s)| (name.clone(), serde_json::json!(s)))
            .collect();
        let _ = app.emit(
            "agent://tools-review",
            serde_json::json!({
                "id": id,
                "task": task,
                "selected": selected,
                "unselected": unselected,
                "said": said,
            }),
        );
        rx.await.ok()
    }

    pub fn resolve(&self, id: &str, on: Vec<String>) -> bool {
        match self.pending.lock().unwrap().remove(id) {
            Some((_, tx)) => tx.send(on).is_ok(),
            None => false,
        }
    }

    pub fn cancel_task(&self, task: TaskId) {
        self.pending.lock().unwrap().retain(|_, (t, _)| *t != task);
    }
}

/// The `/prompt-select-system` review, in the automatic mode: after a
/// request, the page shows the parts of the prompt the prompt clarifier picked
/// and the others (`compose::PartChoice`), and the user says which to send
/// (their indexes). `None` when the turn stopped first.
#[derive(Default)]
pub struct PartReviews {
    pending: Mutex<HashMap<String, PendingPartReview>>,
}

type PendingPartReview = (TaskId, oneshot::Sender<Vec<usize>>);

impl PartReviews {
    pub async fn ask(
        &self,
        app: &AppHandle,
        task: TaskId,
        parts: &[tinker_core::compose::PartChoice],
    ) -> Option<Vec<usize>> {
        let id = uuid::Uuid::new_v4().to_string();
        let (tx, rx) = oneshot::channel();
        self.pending.lock().unwrap().insert(id.clone(), (task, tx));
        let _ = app.emit(
            "agent://parts-review",
            serde_json::json!({ "id": id, "task": task, "parts": parts }),
        );
        rx.await.ok()
    }

    pub fn resolve(&self, id: &str, on: Vec<usize>) -> bool {
        match self.pending.lock().unwrap().remove(id) {
            Some((_, tx)) => tx.send(on).is_ok(),
            None => false,
        }
    }

    pub fn cancel_task(&self, task: TaskId) {
        self.pending.lock().unwrap().retain(|_, (t, _)| *t != task);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn waiting(a: &Approvals, id: &str, task: TaskId, key: &str) -> oneshot::Receiver<Decision> {
        let (tx, rx) = oneshot::channel();
        a.pending
            .lock()
            .unwrap()
            .insert(id.into(), (task, key.into(), tx));
        rx
    }

    #[test]
    fn a_grant_answers_the_same_question_waiting_in_that_task_only() {
        let a = Approvals::default();
        let mut same = waiting(&a, "same", 1, "connector:sqlserver:Read");
        let mut change = waiting(&a, "change", 1, "connector:sqlserver:Change");
        let mut other = waiting(&a, "other", 2, "connector:sqlserver:Read");

        let ids = a.grant((1, "connector:sqlserver:Read".into()));

        assert_eq!(ids, ["same"]);
        assert_eq!(same.try_recv(), Ok(Decision::Once));
        assert!(change.try_recv().is_err());
        assert!(other.try_recv().is_err());
        assert_eq!(a.pending.lock().unwrap().len(), 2);
        assert!(a
            .allowed
            .lock()
            .unwrap()
            .contains(&(1, "connector:sqlserver:Read".to_string())));
    }
}
