use super::*;
use crate::app_state::SharedState;
use std::time::Duration;
use tokio::sync::watch;

pub fn start(
    state: &SharedState,
    mut shutdown: watch::Receiver<bool>,
) -> tokio::task::JoinHandle<()> {
    let receiver = state
        .error_inbox
        .receiver
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take();
    let state = state.clone();
    tokio::spawn(async move {
        let Some(mut receiver) = receiver else { return };
        // Never touch the filesystem or parse source maps on the request path.
        let ui_index = tokio::task::spawn_blocking(ui_traces::Index::load)
            .await
            .ok()
            .flatten();
        let mut interval = tokio::time::interval(Duration::from_secs(60));
        loop {
            let mut batch = Vec::with_capacity(32);
            tokio::select! {
                biased;
                _=shutdown.changed()=> { receiver.close(); break; }
                count=receiver.recv_many(&mut batch,32)=> { if count==0 {break;} }
                _=interval.tick()=>{}
            }
            let count = batch.len() as u64;
            if let Some(index) = &ui_index {
                for event in &mut batch {
                    index.resolve(event);
                }
            }
            // No tracing of the failure: telemetry must never report itself recursively.
            if !matches!(
                tokio::time::timeout(
                    Duration::from_secs(2),
                    store::write_batch(state.pg(), &batch)
                )
                .await,
                Ok(Ok(()))
            ) {
                DROPPED.fetch_add(count, Relaxed);
            }
            if *shutdown.borrow() {
                break;
            }
        }
        DROPPED.fetch_add(receiver.len() as u64, Relaxed);
    })
}
