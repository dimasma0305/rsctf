//! One revalidation owner per exact live grant, with one change feed per replica.

mod changes;
mod grant;
#[cfg(test)]
pub(crate) mod test_support;

pub(crate) use changes::AuthorizationFeed;
pub(crate) use grant::{Grant, Topic};

use std::future::Future;
use std::hash::Hash;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use dashmap::mapref::entry::Entry;
use dashmap::DashMap;
use tokio::time::{timeout_at, Instant};

/// Authorization reconciliation is deliberately one bounded workload across
/// ordinary proxy, SSH, and BYOC transports. A stalled pool must not let each
/// route build its own independent queue of lease queries.
const MAX_CONCURRENT_AUTHORIZATION_QUERIES: usize = 64;
static AUTHORIZATION_QUERY_WORK: tokio::sync::Semaphore =
    tokio::sync::Semaphore::const_new(MAX_CONCURRENT_AUTHORIZATION_QUERIES);
// Keep burst revalidation from taking every foreground admission permit.
static RECHECKS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(16);

pub(crate) fn try_query_permit() -> Option<tokio::sync::SemaphorePermit<'static>> {
    AUTHORIZATION_QUERY_WORK.try_acquire().ok()
}

struct Generation {
    valid: tokio::sync::watch::Sender<bool>,
    subscribers: AtomicUsize,
    idle: tokio::sync::Notify,
}

pub(crate) struct LeaseGenerationCache<K> {
    entries: DashMap<K, Arc<Generation>>,
}

/// Process statics must not share authorizations across application states.
pub(crate) type ScopedLeases<K> = std::sync::LazyLock<Arc<LeaseGenerationCache<(uuid::Uuid, K)>>>;

pub(crate) struct LeaseSubscription<K>
where
    K: Clone + Eq + Hash,
{
    cache: Arc<LeaseGenerationCache<K>>,
    key: K,
    generation: Arc<Generation>,
    receiver: tokio::sync::watch::Receiver<bool>,
}

pub(crate) struct LeaseGenerationOwner<K>
where
    K: Clone + Eq + Hash,
{
    cache: Arc<LeaseGenerationCache<K>>,
    key: K,
    generation: Arc<Generation>,
}

impl<K> Drop for LeaseGenerationOwner<K>
where
    K: Clone + Eq + Hash,
{
    fn drop(&mut self) {
        // An aborted owner must not strand a valid-looking generation with no
        // reconciliation task. Fail its current subscribers closed and detach
        // the exact generation so the next subscriber can elect a new owner.
        self.generation.valid.send_replace(false);
        let _ = self.cache.entries.remove_if(&self.key, |_, current| {
            Arc::ptr_eq(current, &self.generation)
        });
    }
}

impl<K> LeaseGenerationCache<K>
where
    K: Clone + Eq + Hash,
{
    pub(crate) fn new() -> Arc<Self> {
        Arc::new(Self {
            entries: DashMap::new(),
        })
    }

    /// Subscribe to one exact mutable authorization snapshot. `owner` is true
    /// only for the caller that must start the shared revalidation task.
    pub(crate) fn subscribe(
        self: &Arc<Self>,
        key: K,
    ) -> (LeaseSubscription<K>, Option<LeaseGenerationOwner<K>>) {
        let (generation, owner) = match self.entries.entry(key.clone()) {
            Entry::Occupied(entry) => {
                let generation = Arc::clone(entry.get());
                generation.subscribers.fetch_add(1, Ordering::AcqRel);
                (generation, false)
            }
            Entry::Vacant(entry) => {
                let (valid, _) = tokio::sync::watch::channel(true);
                let generation = Arc::new(Generation {
                    valid,
                    subscribers: AtomicUsize::new(1),
                    idle: tokio::sync::Notify::new(),
                });
                entry.insert(Arc::clone(&generation));
                (generation, true)
            }
        };
        let receiver = generation.valid.subscribe();
        let owner = owner.then(|| LeaseGenerationOwner {
            cache: Arc::clone(self),
            key: key.clone(),
            generation: Arc::clone(&generation),
        });
        (
            LeaseSubscription {
                cache: Arc::clone(self),
                key,
                generation,
                receiver,
            },
            owner,
        )
    }
}

impl<K> LeaseGenerationOwner<K>
where
    K: Clone + Eq + Hash,
{
    pub(crate) async fn drive<F, Fut>(self, mut changes: changes::Changes, mut check: F)
    where
        F: FnMut() -> Fut,
        Fut: Future<Output = Option<Grant>>,
    {
        let mut serial = 0;
        let mut active: Option<Grant> = None;
        loop {
            if self.generation.subscribers.load(Ordering::Acquire) == 0
                && self
                    .cache
                    .entries
                    .remove_if(&self.key, |_, current| {
                        Arc::ptr_eq(current, &self.generation)
                            && current.subscribers.load(Ordering::Acquire) == 0
                    })
                    .is_some()
            {
                return;
            }
            // Take the cursor BEFORE checking. A commit racing the query
            // remains visible as a pending watch change, even on first use.
            let frame = changes.borrow_and_update().clone();
            let stale = frame.at + changes::MAX_AGE;
            if Instant::now() >= stale || changes.has_changed().is_err() {
                return;
            }
            if frame.serial != 0
                && active.as_ref().is_none_or(|grant| {
                    (frame.serial != serial && frame.affects(serial, grant))
                        || grant.deadline.is_some_and(|time| time <= Instant::now())
                })
            {
                let limit = stale.min(Instant::now() + Duration::from_secs(3));
                let Ok(Some(grant)) = timeout_at(limit, async {
                    let _permit = RECHECKS.acquire().await.ok()?;
                    check().await
                })
                .await
                else {
                    return;
                };
                active = Some(grant);
            }
            serial = frame.serial;
            let wake = active
                .as_ref()
                .and_then(|grant| grant.deadline)
                .map_or(stale, |deadline| deadline.min(stale));
            tokio::select! {
                _ = self.generation.idle.notified() => {}
                updated = changes.changed() => if updated.is_err() { return; },
                _ = tokio::time::sleep_until(wake) => {}
            }
        }
    }
}

impl<K> LeaseSubscription<K>
where
    K: Clone + Eq + Hash,
{
    pub(crate) async fn invalidated(&mut self) {
        if !*self.receiver.borrow() {
            return;
        }
        let _ = self.receiver.wait_for(|valid| !*valid).await;
    }
}

impl<K> Drop for LeaseSubscription<K>
where
    K: Clone + Eq + Hash,
{
    fn drop(&mut self) {
        if self.generation.subscribers.fetch_sub(1, Ordering::AcqRel) == 1 {
            self.generation.idle.notify_one();
            let _ = self.cache.entries.remove_if(&self.key, |_, current| {
                Arc::ptr_eq(current, &self.generation)
                    && self.generation.subscribers.load(Ordering::Acquire) == 0
                    && !*self.generation.valid.borrow()
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    #[tokio::test]
    async fn one_generation_owner_invalidates_all_subscribers_once() {
        let cache = LeaseGenerationCache::new();
        let mut subscriptions = Vec::new();
        let mut owner = None;
        for _ in 0..16 {
            let (subscription, candidate) = cache.subscribe(7);
            subscriptions.push(subscription);
            if candidate.is_some() {
                assert!(owner.is_none());
                owner = candidate;
            }
        }
        let owner = owner.expect("one shared generation owner");

        let calls = Arc::new(AtomicUsize::new(0));
        let drive_calls = Arc::clone(&calls);
        let mut frame = changes::Frame::initial();
        frame.serial = 1;
        let (_sender, rx) = tokio::sync::watch::channel(Arc::new(frame));
        let owner = tokio::spawn(owner.drive(rx, move || {
            let calls = Arc::clone(&drive_calls);
            async move {
                calls.fetch_add(1, Ordering::Relaxed);
                None
            }
        }));
        for subscription in &mut subscriptions {
            tokio::time::timeout(Duration::from_secs(1), subscription.invalidated())
                .await
                .unwrap();
        }
        assert_eq!(calls.load(Ordering::Relaxed), 1);
        drop(subscriptions);
        owner.await.unwrap();
        assert!(cache.entries.is_empty());
    }

    #[tokio::test]
    async fn dropped_owner_fails_closed_and_next_generation_elects_an_owner() {
        let cache = LeaseGenerationCache::new();
        let (mut subscription, owner) = cache.subscribe(11);
        drop(owner.expect("first generation owner"));
        tokio::time::timeout(Duration::from_secs(1), subscription.invalidated())
            .await
            .unwrap();

        let (_replacement, replacement_owner) = cache.subscribe(11);
        assert!(replacement_owner.is_some());
    }
}
