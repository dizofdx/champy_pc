use crate::model::{
    AppSettings, DailyTrafficBucket, Profile, ProfileType, RecoveryState, ServersSort,
    Subscription, TunnelTelemetry, STANDALONE_SUBSCRIPTION_ID,
};
use chrono::Datelike;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{de::DeserializeOwned, Serialize};
use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

pub fn write_atomic_json<T: Serialize>(path: &Path, value: &T) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("create_dir_all failed: {e}"))?;
    }
    let tmp = path.with_extension(format!("tmp-{}", uuid::Uuid::new_v4().simple()));
    let json = serde_json::to_string_pretty(value).map_err(|e| format!("json encode: {e}"))?;
    {
        let mut f = fs::File::create(&tmp).map_err(|e| format!("create tmp: {e}"))?;
        f.write_all(json.as_bytes()).map_err(|e| format!("write tmp: {e}"))?;
        let _ = f.sync_all();
    }
    fs::rename(&tmp, path).or_else(|_| {
        let _ = fs::remove_file(path);
        fs::rename(&tmp, path)
    }).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("rename tmp: {e}")
    })
}

pub fn read_json_or_default<T: DeserializeOwned + Default>(path: &Path) -> T {
    fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

#[derive(Clone)]
pub struct AppPaths {
    pub data_dir: PathBuf,
    pub db_path: PathBuf,
    pub settings_path: PathBuf,
    pub telemetry_path: PathBuf,
    pub recovery_path: PathBuf,
    pub daily_traffic_path: PathBuf,
    pub asset_dir: PathBuf,
}

impl AppPaths {
    pub fn from_data_dir(data_dir: PathBuf, asset_dir: PathBuf) -> Self {
        let db_path = data_dir.join("champy.db");
        let settings_path = data_dir.join("settings.json");
        let telemetry_path = data_dir.join("telemetry.json");
        let recovery_path = data_dir.join("recovery-state.json");
        let daily_traffic_path = data_dir.join("daily-traffic.json");
        Self {
            data_dir,
            db_path,
            settings_path,
            telemetry_path,
            recovery_path,
            daily_traffic_path,
            asset_dir,
        }
    }

    pub fn load_daily_traffic(&self) -> Vec<DailyTrafficBucket> {
        let Ok(raw) = fs::read_to_string(&self.daily_traffic_path) else {
            return Vec::new();
        };
        let all: Vec<DailyTrafficBucket> = serde_json::from_str(&raw).unwrap_or_default();
        let today = chrono::Local::now().date_naive().num_days_from_ce() as i64 - 719_163;
        let first_day = today - 6;
        let mut week: Vec<DailyTrafficBucket> = all
            .into_iter()
            .filter(|b| b.epoch_day >= first_day && b.epoch_day <= today)
            .collect();
        week.sort_by_key(|b| b.epoch_day);
        week
    }

    pub fn save_daily_traffic(&self, week: &[DailyTrafficBucket]) -> Result<(), String> {
        write_atomic_json(&self.daily_traffic_path, &week)
    }

    pub fn load_settings(&self) -> AppSettings {
        let Ok(raw_file) = fs::read_to_string(&self.settings_path) else {
            return AppSettings::default();
        };
        let raw = raw_file.trim_start_matches('\u{FEFF}');
        let mut settings: AppSettings = serde_json::from_str(raw).unwrap_or_default();
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(raw) {
            if let Some(conn) = val.get("connection") {
                if conn.get("spoof").is_none() && conn.get("spoof_mode").is_some() {
                    settings.connection.spoof.mode = settings.connection.spoof_mode;
                } else {
                    settings.connection.spoof_mode = settings.connection.spoof.mode;
                }
            }
        }
        settings
    }

    pub fn save_settings(&self, s: &AppSettings) -> Result<(), String> {
        write_atomic_json(&self.settings_path, s)
    }

    pub fn load_telemetry(&self) -> TunnelTelemetry {
        read_json_or_default(&self.telemetry_path)
    }

    pub fn save_telemetry(&self, t: &TunnelTelemetry) -> Result<(), String> {
        write_atomic_json(&self.telemetry_path, t)
    }

    pub fn load_recovery(&self) -> RecoveryState {
        read_json_or_default(&self.recovery_path)
    }

    pub fn save_recovery(&self, r: &RecoveryState) -> Result<(), String> {
        write_atomic_json(&self.recovery_path, r)
    }
}

pub struct Repository {
    conn: Connection,
}

impl Repository {
    pub fn open(path: &Path) -> Result<Self, String> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("create_dir_all: {e}"))?;
        }
        let conn = Connection::open(path).map_err(|e| format!("sqlite open: {e}"))?;
        conn.pragma_update(None, "journal_mode", "WAL").ok();
        conn.pragma_update(None, "foreign_keys", "ON").ok();
        let repo = Self { conn };
        repo.migrate()?;
        Ok(repo)
    }

    fn migrate(&self) -> Result<(), String> {
        self.conn
            .execute_batch(
                r#"
                CREATE TABLE IF NOT EXISTS subscriptions (
                    id TEXT PRIMARY KEY,
                    json TEXT NOT NULL
                );
                CREATE TABLE IF NOT EXISTS profiles (
                    id TEXT PRIMARY KEY,
                    subscription_id TEXT,
                    link_key TEXT NOT NULL,
                    hidden INTEGER NOT NULL DEFAULT 0,
                    concealed INTEGER NOT NULL DEFAULT 0,
                    pinned INTEGER NOT NULL DEFAULT 0,
                    test_delay_ms INTEGER,
                    test_delay_at INTEGER NOT NULL DEFAULT 0,
                    last_used_at INTEGER NOT NULL DEFAULT 0,
                    sort_order INTEGER NOT NULL DEFAULT 0,
                    json TEXT NOT NULL
                );
                CREATE INDEX IF NOT EXISTS idx_profiles_sub ON profiles(subscription_id);
                CREATE INDEX IF NOT EXISTS idx_profiles_link_key ON profiles(link_key);
                "#,
            )
            .map_err(|e| format!("sqlite migrate: {e}"))
    }

    pub fn list_subscriptions(&self) -> Result<Vec<Subscription>, String> {
        let mut stmt = self
            .conn
            .prepare("SELECT json FROM subscriptions ORDER BY rowid ASC")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for r in rows {
            if let Ok(raw) = r {
                if let Ok(s) = serde_json::from_str::<Subscription>(&raw) {
                    out.push(s);
                }
            }
        }
        Ok(out)
    }

    pub fn upsert_subscription(&self, sub: &Subscription) -> Result<(), String> {
        let json = serde_json::to_string(sub).map_err(|e| e.to_string())?;
        self.conn
            .execute(
                "INSERT INTO subscriptions(id, json) VALUES(?1, ?2) ON CONFLICT(id) DO UPDATE SET json=excluded.json",
                params![sub.id, json],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn delete_subscription(&self, sub_id: &str) -> Result<(), String> {
        self.conn
            .execute("DELETE FROM profiles WHERE subscription_id = ?1", params![sub_id])
            .map_err(|e| e.to_string())?;
        self.conn
            .execute("DELETE FROM subscriptions WHERE id = ?1", params![sub_id])
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn replace_subscription_profiles(&self, sub_id: &str, mut profiles: Vec<Profile>) -> Result<Vec<Profile>, String> {
        // Preserve existing delay/pin/last_used metadata by link_key
        let existing: HashMap<String, Profile> = self
            .list_profiles_for(Some(sub_id))?
            .into_iter()
            .map(|p| (p.link_key.clone(), p))
            .collect();

        let tx = self.conn.unchecked_transaction().map_err(|e| e.to_string())?;
        tx.execute("DELETE FROM profiles WHERE subscription_id = ?1", params![sub_id])
            .map_err(|e| e.to_string())?;
        for (idx, p) in profiles.iter_mut().enumerate() {
            p.subscription_id = Some(sub_id.to_string());
            p.sort_order = idx as i64;
            if let Some(old) = existing.get(&p.link_key) {
                p.id = old.id.clone();
                p.pinned = old.pinned;
                p.concealed = old.concealed;
                p.test_delay_ms = old.test_delay_ms;
                p.test_delay_at = old.test_delay_at;
                p.last_used_at = old.last_used_at;
            }
            Self::insert_profile_tx(&tx, p)?;
        }
        tx.commit().map_err(|e| e.to_string())?;
        Ok(profiles)
    }

    pub fn insert_standalone_profiles(&self, mut profiles: Vec<Profile>) -> Result<(), String> {
        let tx = self.conn.unchecked_transaction().map_err(|e| e.to_string())?;
        for (idx, p) in profiles.iter_mut().enumerate() {
            p.subscription_id = None;
            p.sort_order = idx as i64;
            Self::insert_profile_tx(&tx, p)?;
        }
        tx.commit().map_err(|e| e.to_string())?;
        Ok(())
    }

    fn insert_profile_tx(tx: &rusqlite::Transaction<'_>, p: &Profile) -> Result<(), String> {
        let json = serde_json::to_string(p).map_err(|e| e.to_string())?;
        tx.execute(
            r#"INSERT INTO profiles
               (id, subscription_id, link_key, hidden, concealed, pinned, test_delay_ms, test_delay_at, last_used_at, sort_order, json)
               VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
               ON CONFLICT(id) DO UPDATE SET
                 subscription_id=excluded.subscription_id,
                 link_key=excluded.link_key,
                 hidden=excluded.hidden,
                 concealed=excluded.concealed,
                 pinned=excluded.pinned,
                 test_delay_ms=excluded.test_delay_ms,
                 test_delay_at=excluded.test_delay_at,
                 last_used_at=excluded.last_used_at,
                 sort_order=excluded.sort_order,
                 json=excluded.json"#,
            params![
                p.id,
                p.subscription_id,
                p.link_key,
                p.hidden as i32,
                p.concealed as i32,
                p.pinned as i32,
                p.test_delay_ms,
                p.test_delay_at,
                p.last_used_at,
                p.sort_order,
                json,
            ],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn list_all_profiles(&self) -> Result<Vec<Profile>, String> {
        let mut stmt = self
            .conn
            .prepare("SELECT json, test_delay_ms, test_delay_at, last_used_at, pinned, concealed FROM profiles ORDER BY sort_order ASC, rowid ASC")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, Option<i64>>(1)?,
                    row.get::<_, i64>(2)?,
                    row.get::<_, i64>(3)?,
                    row.get::<_, i32>(4)? != 0,
                    row.get::<_, i32>(5)? != 0,
                ))
            })
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for r in rows {
            if let Ok((raw, delay, delay_at, last_used, pinned, concealed)) = r {
                if let Ok(mut p) = serde_json::from_str::<Profile>(&raw) {
                    p.test_delay_ms = delay;
                    p.test_delay_at = delay_at;
                    p.last_used_at = last_used;
                    p.pinned = pinned;
                    p.concealed = concealed;
                    out.push(p);
                }
            }
        }
        Ok(out)
    }

    pub fn list_profiles_for(&self, sub_id: Option<&str>) -> Result<Vec<Profile>, String> {
        let effective = sub_id.filter(|s| *s != STANDALONE_SUBSCRIPTION_ID);
        let mut stmt = if effective.is_some() {
            self.conn
                .prepare("SELECT json, test_delay_ms, test_delay_at, last_used_at, pinned, concealed FROM profiles WHERE subscription_id = ?1 ORDER BY sort_order ASC, rowid ASC")
                .map_err(|e| e.to_string())?
        } else {
            self.conn
                .prepare("SELECT json, test_delay_ms, test_delay_at, last_used_at, pinned, concealed FROM profiles WHERE subscription_id IS NULL ORDER BY sort_order ASC, rowid ASC")
                .map_err(|e| e.to_string())?
        };
        let mapper = |row: &rusqlite::Row<'_>| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, Option<i64>>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, i64>(3)?,
                row.get::<_, i32>(4)? != 0,
                row.get::<_, i32>(5)? != 0,
            ))
        };
        let rows = if let Some(sid) = effective {
            stmt.query_map(params![sid], mapper).map_err(|e| e.to_string())?
        } else {
            stmt.query_map([], mapper).map_err(|e| e.to_string())?
        };
        let mut out = Vec::new();
        for r in rows {
            if let Ok((raw, delay, delay_at, last_used, pinned, concealed)) = r {
                if let Ok(mut p) = serde_json::from_str::<Profile>(&raw) {
                    p.test_delay_ms = delay;
                    p.test_delay_at = delay_at;
                    p.last_used_at = last_used;
                    p.pinned = pinned;
                    p.concealed = concealed;
                    out.push(p);
                }
            }
        }
        Ok(out)
    }

    pub fn profile_by_id(&self, id: &str) -> Result<Option<Profile>, String> {
        let row = self
            .conn
            .query_row(
                "SELECT json, test_delay_ms, test_delay_at, last_used_at, pinned, concealed FROM profiles WHERE id = ?1",
                params![id],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, Option<i64>>(1)?,
                        row.get::<_, i64>(2)?,
                        row.get::<_, i64>(3)?,
                        row.get::<_, i32>(4)? != 0,
                        row.get::<_, i32>(5)? != 0,
                    ))
                },
            )
            .optional()
            .map_err(|e| e.to_string())?;
        Ok(row.and_then(|(raw, delay, delay_at, last_used, pinned, concealed)| {
            let mut p = serde_json::from_str::<Profile>(&raw).ok()?;
            p.test_delay_ms = delay;
            p.test_delay_at = delay_at;
            p.last_used_at = last_used;
            p.pinned = pinned;
            p.concealed = concealed;
            Some(p)
        }))
    }

    pub fn set_profile_delay(&self, id: &str, delay_ms: Option<i64>, now_ms: i64) -> Result<(), String> {
        self.conn
            .execute(
                "UPDATE profiles SET test_delay_ms = ?1, test_delay_at = ?2 WHERE id = ?3",
                params![delay_ms, now_ms, id],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn set_profile_last_used(&self, id: &str, now_ms: i64) -> Result<(), String> {
        self.conn
            .execute(
                "UPDATE profiles SET last_used_at = ?1 WHERE id = ?2",
                params![now_ms, id],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn set_profile_pinned(&self, id: &str, pinned: bool) -> Result<(), String> {
        self.conn
            .execute(
                "UPDATE profiles SET pinned = ?1 WHERE id = ?2",
                params![pinned as i32, id],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn delete_profile(&self, id: &str) -> Result<(), String> {
        self.conn
            .execute("DELETE FROM profiles WHERE id = ?1", params![id])
            .map_err(|e| e.to_string())?;
        Ok(())
    }
}

/// Applies champy's `#DIR` flat-list / dedup / sort rules cleanly on an in-memory profile slice.
pub fn filter_and_sort_profiles(
    rows: &[Profile],
    unmerged: bool,
    hide_duplicates: bool,
    selected_id: Option<&str>,
    sort: ServersSort,
) -> Vec<Profile> {
    let mut visible: Vec<Profile> = rows
        .iter()
        .filter(|p| !p.hidden && !p.concealed)
        .cloned()
        .collect();

    if !unmerged && hide_duplicates {
        visible.sort_by_key(|p| {
            if selected_id == Some(p.id.as_str()) {
                0
            } else if p.pinned {
                1
            } else {
                2
            }
        });
        let mut seen = std::collections::HashSet::new();
        visible.retain(|p| {
            let key = if p.profile_type == ProfileType::Balancer {
                (p.link_key.clone(), p.balancer_member_keys.join(","), p.routing_rules.clone())
            } else {
                (p.link_key.clone(), p.routing_rules.clone(), p.geodata_sources.clone())
            };
            seen.insert(key)
        });
    }

    visible.sort_by(|a, b| {
        b.pinned.cmp(&a.pinned).then_with(|| match sort {
            ServersSort::Order => a.sort_order.cmp(&b.sort_order),
            ServersSort::Name => a.remarks.to_lowercase().cmp(&b.remarks.to_lowercase()),
            ServersSort::Ping => {
                let da = a.test_delay_ms.filter(|d| *d >= 0).unwrap_or(i64::MAX);
                let db = b.test_delay_ms.filter(|d| *d >= 0).unwrap_or(i64::MAX);
                da.cmp(&db).then_with(|| a.sort_order.cmp(&b.sort_order))
            }
            ServersSort::LastUsed => b.last_used_at.cmp(&a.last_used_at),
        })
    });
    visible
}

pub fn resolve_balancer_members(balancer: &Profile, pool: &[Profile]) -> Vec<Profile> {
    balancer
        .balancer_member_keys
        .iter()
        .filter_map(|k| pool.iter().find(|p| p.link_key == *k && p.profile_type != ProfileType::Balancer))
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dir_unmerged_keeps_duplicates_across_sources() {
        let mut p1 = Profile::default();
        p1.id = "1".into();
        p1.link_key = "same".into();
        p1.remarks = "DE-1".into();
        let mut p2 = p1.clone();
        p2.id = "2".into();
        p2.remarks = "DE-1 (copy)".into();

        let merged = filter_and_sort_profiles(&[p1.clone(), p2.clone()], false, true, None, ServersSort::Order);
        assert_eq!(merged.len(), 1);
        let unmerged = filter_and_sort_profiles(&[p1, p2], true, true, None, ServersSort::Order);
        assert_eq!(unmerged.len(), 2);
    }

    #[test]
    fn legacy_mini_widget_fields_deserialize_cleanly() {
        let raw = r#"{
            "connection": {
                "tunnel_mode": "tun",
                "mini_widget_enabled": true,
                "mini_widget_pos": [120.0, 240.0],
                "http_port": 10819
            }
        }"#;
        let parsed: AppSettings = serde_json::from_str(raw).expect("unknown legacy fields must not fail");
        assert_eq!(parsed.connection.http_port, 10819);
        assert_eq!(parsed.connection.tunnel_mode, crate::model::TunnelMode::Tun);
    }
}
