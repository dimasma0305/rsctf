//! Keep the network namespace serialized even when the async caller leaves.
//! Tokio cannot cancel a blocking operation that has already started.
#![deny(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;
use tokio::sync::{Mutex, MutexGuard};

static SYNC_LOCK: Mutex<()> = Mutex::const_new(());

pub(super) struct KernelUpdate(Arc<MutexGuard<'static, ()>>);

impl KernelUpdate {
    pub(super) async fn acquire() -> Self {
        Self(Arc::new(SYNC_LOCK.lock().await))
    }

    pub(super) fn run<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> T + Send + 'static,
    ) -> tokio::task::JoinHandle<T> {
        let guard = self.0.clone();
        tokio::task::spawn_blocking(move || {
            let _guard = guard;
            work()
        })
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]
    use super::*;

    #[tokio::test]
    async fn cancelled_waiter_cannot_let_a_second_update_overtake_a_kernel_write() {
        let (started, ready) = tokio::sync::oneshot::channel();
        let (finish, wait) = std::sync::mpsc::channel();
        let update = KernelUpdate::acquire().await;
        let task = update.run(move || {
            started.send(()).unwrap();
            wait.recv_timeout(std::time::Duration::from_secs(5))
                .unwrap();
        });
        ready.await.unwrap();
        task.abort();
        drop(update);
        assert!(SYNC_LOCK.try_lock().is_err());
        finish.send(()).unwrap();
        task.await.unwrap();
        assert!(SYNC_LOCK.try_lock().is_ok());
    }
}
