//! A single reader per active replica. Transactional generation slots avoid
//! unbounded change logs and a listener connection per long-lived session.
#![deny(clippy::unwrap_used, clippy::expect_used)]

use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use sqlx::PgPool;
use tokio::sync::watch;
use tokio::time::{timeout, Instant};
use uuid::Uuid;

use super::Grant;

const SLOTS: usize = 512;
const PERIOD: Duration = Duration::from_secs(1);
const SAMPLE_TIMEOUT: Duration = Duration::from_secs(2);
pub(super) const MAX_AGE: Duration = Duration::from_secs(4);

const SAMPLE: &str = r#"
    SELECT slot, revision,
           CASE WHEN revision <> ($1::bigint[])[slot + 1] THEN topics
                ELSE '{}'::integer[] END,
           CASE WHEN slot = 0 THEN floor(extract(epoch FROM statement_timestamp()) * 1000)::bigint
                ELSE 0 END
      FROM "SessionAuthorizationGenerations"
     ORDER BY slot"#;

pub(crate) type Changes = watch::Receiver<Arc<Frame>>;

pub(crate) struct AuthorizationFeed {
    pub(crate) id: Uuid,
    current: Mutex<Option<Changes>>,
    #[cfg(test)]
    pub(super) samples: std::sync::atomic::AtomicUsize,
}

impl Default for AuthorizationFeed {
    fn default() -> Self {
        Self {
            id: Uuid::new_v4(),
            current: Mutex::default(),
            #[cfg(test)]
            samples: Default::default(),
        }
    }
}

impl AuthorizationFeed {
    pub(crate) fn subscribe(self: &Arc<Self>, pool: &PgPool) -> Changes {
        let mut current = self.current.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(rx) = current.as_ref().filter(|rx| rx.has_changed().is_ok()) {
            return rx.clone();
        }
        let (sender, rx) = watch::channel(Arc::new(Frame::initial()));
        *current = Some(rx.clone());
        drop(tokio::spawn(self.clone().drive(pool.clone(), sender)));
        rx
    }

    async fn drive(self: Arc<Self>, pool: PgPool, sender: watch::Sender<Arc<Frame>>) {
        let mut cursor = Cursor::default();
        loop {
            // The retained receiver counts as one. Serialize retirement with
            // subscription so a new session can never join a retired reader.
            {
                let mut current = self.current.lock().unwrap_or_else(|e| e.into_inner());
                if sender.receiver_count() == 1 {
                    current.take();
                    return;
                }
            }
            let Ok(Some(frame)) = timeout(SAMPLE_TIMEOUT, cursor.read(&pool)).await else {
                tracing::warn!("session authorization feed unavailable, closing active leases");
                return;
            };
            sender.send_replace(Arc::new(frame));
            #[cfg(test)]
            self.samples
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            tokio::time::sleep(PERIOD).await;
        }
    }
}

pub(crate) struct Frame {
    pub(super) serial: u64,
    pub(super) at: Instant,
    all: bool,
    topics: HashSet<i32>,
}

impl Frame {
    pub(super) fn initial() -> Self {
        Self {
            serial: 0,
            at: Instant::now(),
            all: false,
            topics: HashSet::new(),
        }
    }

    pub(super) fn affects(&self, previous: u64, grant: &Grant) -> bool {
        self.all
            || self.serial != previous.wrapping_add(1)
            || grant.topics.iter().any(|topic| self.topics.contains(topic))
    }
}

#[derive(Default)]
struct Cursor {
    serial: u64,
    revisions: Vec<i64>,
    clock: Option<(Instant, i64)>,
}

impl Cursor {
    async fn read(&mut self, pool: &PgPool) -> Option<Frame> {
        let _permit = super::AUTHORIZATION_QUERY_WORK.acquire().await.ok()?;
        if self.revisions.is_empty() {
            self.revisions.resize(SLOTS, 0);
        }
        let started = Instant::now();
        let rows = sqlx::query_as::<_, (i32, i64, Vec<i32>, i64)>(SAMPLE)
            .bind(&self.revisions)
            .fetch_all(pool)
            .await
            .ok()?;
        self.advance(started, rows)
    }

    fn advance(&mut self, at: Instant, rows: Vec<(i32, i64, Vec<i32>, i64)>) -> Option<Frame> {
        if rows.len() != SLOTS {
            return None;
        }
        let mut frame = Frame {
            serial: self.serial.checked_add(1)?,
            at,
            all: false,
            topics: HashSet::new(),
        };
        // PostgreSQL controls time gates. Recheck grants after a database
        // clock step even if their local monotonic deadlines are further away.
        let db_time = rows.first()?.3;
        if let Some((before, clock)) = self.clock {
            let elapsed = i64::try_from(at.duration_since(before).as_millis()).ok()?;
            if db_time.abs_diff(clock.saturating_add(elapsed)) > 2_000 {
                frame.all = true;
            }
        }
        for (index, (slot, revision, topics, _)) in rows.into_iter().enumerate() {
            if usize::try_from(slot).ok()? != index {
                return None;
            }
            let prior = self.revisions.get_mut(index)?;
            if *prior == revision {
                continue;
            }
            // A later writer replaced a hint, or this transaction covered
            // more than 32 buckets. Never infer permission from missing data.
            if prior.checked_add(1) != Some(revision) || topics.is_empty() || topics.contains(&0) {
                frame.all = true;
            } else if !frame.all {
                frame.topics.extend(topics);
            }
            *prior = revision;
        }
        self.clock = Some((at, db_time));
        self.serial = frame.serial;
        Some(frame)
    }
}

#[cfg(test)]
mod tests;
