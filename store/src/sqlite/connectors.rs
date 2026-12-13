//! Connector settings and secrets, plugin approvals, and resealing secrets for a new password.

use super::SqliteStore;
use crate::db::{self, Optional, Result};
use crate::model::*;
use crate::params;

impl SqliteStore {
    /// `(key, value, secret)` for a connector; secret values are still sealed.
    pub fn connector_values(&self, id: &str) -> Vec<(String, String, bool)> {
        let conn = self.db();
        conn.prepare(
            "SELECT key, value, secret FROM connector_values WHERE owner = owner() AND connector = ?1 ORDER BY key",
        )
        .and_then(|mut s| {
            s.query_map([id], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get::<_, i64>(2)? != 0))
            })?
            .collect()
        })
        .unwrap_or_default()
    }

    /// Replace the given values (others are kept) and mark the connector
    /// as present. Values arrive already sealed where they are secret.
    pub fn set_connector_values(&self, id: &str, values: &[(String, String, bool)]) -> Result<()> {
        let conn = self.db();
        let tx = conn.begin()?;
        tx.execute(
            "INSERT INTO connectors(owner, id, enabled, updated_at) VALUES (owner(), ?1, 1, ?2)
             ON CONFLICT(owner, id) DO UPDATE SET updated_at = excluded.updated_at",
            params![id, now()],
        )?;
        for (k, v, secret) in values {
            tx.execute(
                "INSERT INTO connector_values(owner, connector, key, value, secret) VALUES (owner(), ?1, ?2, ?3, ?4)
                 ON CONFLICT(owner, connector, key) DO UPDATE SET value = excluded.value, secret = excluded.secret",
                params![id, k, v, *secret as i64],
            )?;
        }
        tx.commit()
    }

    /// `None` when the connector has never been saved.
    pub fn connector_enabled(&self, id: &str) -> Option<bool> {
        self.db()
            .query_row(
                "SELECT enabled FROM connectors WHERE owner = owner() AND id = ?1",
                [id],
                |r| r.get::<_, i64>(0),
            )
            .optional()
            .ok()
            .flatten()
            .map(|e| e != 0)
    }

    pub fn set_connector_enabled(&self, id: &str, enabled: bool) {
        let _ = self.db().execute(
            "UPDATE connectors SET enabled = ?2, updated_at = ?3 WHERE owner = owner() AND id = ?1",
            params![id, enabled as i64, now()],
        );
    }

    /// Remove every connector with its values (used when the password is forgotten).
    pub fn delete_all_connectors(&self) {
        let conn = self.db();
        let _ = conn.execute(
            "DELETE FROM connector_values WHERE owner = owner()",
            params![],
        );
        let _ = conn.execute("DELETE FROM connectors WHERE owner = owner()", params![]);
    }

    pub fn delete_connector(&self, id: &str) {
        let conn = self.db();
        let _ = conn.execute(
            "DELETE FROM connectors WHERE owner = owner() AND id = ?1",
            [id],
        );
        let _ = conn.execute(
            "DELETE FROM connector_plugins WHERE owner = owner() AND id = ?1",
            [id],
        );
    }

    /// Manifest hash the user approved for a plugin, if any.
    pub fn plugin_approval(&self, id: &str) -> Option<String> {
        self.db()
            .query_row(
                "SELECT hash FROM connector_plugins WHERE owner = owner() AND id = ?1",
                [id],
                |r| r.get(0),
            )
            .optional()
            .ok()
            .flatten()
    }

    /// Every connector that has been saved or approved, with its values.
    pub fn connector_states(&self) -> Result<Vec<ConnectorState>> {
        use std::collections::BTreeMap;
        let conn = self.db();
        let mut by_id: BTreeMap<String, ConnectorState> = BTreeMap::new();
        fn entry(by_id: &mut BTreeMap<String, ConnectorState>, id: String) -> &mut ConnectorState {
            by_id.entry(id.clone()).or_insert_with(|| ConnectorState {
                id,
                ..Default::default()
            })
        }
        let enabled: Vec<(String, i64)> = conn
            .prepare("SELECT id, enabled FROM connectors WHERE owner = owner()")?
            .query_map(params![], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<_>>()?;
        for (id, e) in enabled {
            entry(&mut by_id, id).enabled = Some(e != 0);
        }
        let values: Vec<(String, String, String, i64)> = conn
            .prepare(
                "SELECT connector, key, value, secret FROM connector_values WHERE owner = owner() ORDER BY connector, key",
            )?
            .query_map(params![], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
            .collect::<Result<_>>()?;
        for (id, k, v, secret) in values {
            entry(&mut by_id, id).values.push((k, v, secret != 0));
        }
        let approvals: Vec<(String, String)> = conn
            .prepare("SELECT id, hash FROM connector_plugins WHERE owner = owner()")?
            .query_map(params![], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<_>>()?;
        for (id, hash) in approvals {
            entry(&mut by_id, id).approval = Some(hash);
        }
        Ok(by_id.into_values().collect())
    }

    pub fn set_plugin_approval(&self, id: &str, hash: &str) {
        let _ = self.db().execute(
            "INSERT INTO connector_plugins(owner, id, hash, approved_at) VALUES (owner(), ?1, ?2, ?3)
             ON CONFLICT(owner, id) DO UPDATE SET hash = excluded.hash, approved_at = excluded.approved_at",
            params![id, hash, now()],
        );
    }

    /// Re-encrypt every sealed connector value with `f(aad, sealed)` and set
    /// the given meta entries, all in one transaction (all or nothing).
    pub fn reseal_secrets(
        &self,
        f: &dyn Fn(&str, &str) -> std::result::Result<String, String>,
        meta: &[(&str, &str)],
    ) -> std::result::Result<(), String> {
        let conn = self.db();
        let tx = conn.begin().map_err(|e| e.to_string())?;
        let rows: Vec<(String, String, String)> = tx
            .prepare(
                "SELECT connector, key, value FROM connector_values WHERE owner = owner() AND secret = 1",
            )
            .and_then(|mut s| {
                s.query_map(params![], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
                    .collect()
            })
            .map_err(|e| e.to_string())?;
        for (c, k, v) in rows {
            let sealed = f(&format!("{c}/{k}"), &v)?;
            tx.execute(
                "UPDATE connector_values SET value = ?3 WHERE owner = owner() AND connector = ?1 AND key = ?2",
                params![c, k, sealed],
            )
            .map_err(|e| e.to_string())?;
        }
        for (k, v) in meta {
            tx.execute(
                "INSERT INTO meta(owner, key, value) VALUES (owner(), ?1, ?2)
                 ON CONFLICT(owner, key) DO UPDATE SET value = excluded.value",
                params![k, v],
            )
            .map_err(|e| e.to_string())?;
        }
        tx.commit().map_err(|e| e.to_string())
    }

    /// Every sealed connector value as (connector, key, sealed), for re-sealing elsewhere.
    pub fn secret_rows(&self) -> Result<Vec<(String, String, String)>> {
        let conn = self.db();
        conn.prepare(
            "SELECT connector, key, value FROM connector_values WHERE owner = owner() AND secret = 1",
        )?
            .query_map(params![], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect()
    }

    /// Replace sealed values (connector, key, old, new) and set meta entries in
    /// one transaction. Fails, changing nothing, if a value is no longer `old`.
    pub fn apply_reseal(
        &self,
        rows: &[(String, String, String, String)],
        meta: &[(String, String)],
    ) -> Result<()> {
        let conn = self.db();
        let tx = conn.begin()?;
        for (c, k, old, new) in rows {
            let n = tx.execute(
                "UPDATE connector_values SET value = ?4 WHERE owner = owner() AND connector = ?1 AND key = ?2 AND value = ?3",
                params![c, k, old, new],
            )?;
            if n != 1 {
                return Err(db::msg(
                    "a secret changed while it was being re-encrypted; try again",
                ));
            }
        }
        for (k, v) in meta {
            tx.execute(
                "INSERT INTO meta(owner, key, value) VALUES (owner(), ?1, ?2)
                 ON CONFLICT(owner, key) DO UPDATE SET value = excluded.value",
                params![k, v],
            )?;
        }
        tx.commit()
    }
}
