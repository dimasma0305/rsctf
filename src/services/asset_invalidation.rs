//! Bounded asset-discovery cache invalidation after owner mutations.

use crate::app_state::SharedState;
use crate::services::cache::Cache;
use crate::utils::error::{AppError, AppResult};
use sha2::{Digest, Sha256};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use uuid::Uuid;

const ASSET_GATE_GENERATION_TTL: Duration = Duration::from_secs(300);
pub(crate) const ASSET_GATE_SLOTS: u16 = 4096;

pub(crate) fn valid_content_hash(hash: &str) -> bool {
    hash.len() == 64 && hash.bytes().all(|byte| byte.is_ascii_hexdigit())
}

pub(crate) fn asset_gate_window() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

pub(crate) fn decode_generation(value: Option<&[u8]>) -> String {
    value
        .and_then(|value| std::str::from_utf8(value).ok())
        .filter(|value| value.len() == 32 && value.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .unwrap_or("0")
        .to_string()
}

/// One discovery value and one invalidation token per slot, regardless of the
/// number of hashes, mutations, replicas or time windows. A slot is never an
/// identity. Readers match the full cache identity inside the value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct AssetGateSlot(u16);

impl AssetGateSlot {
    pub(crate) fn for_hash(hash: &str) -> Option<Self> {
        if !valid_content_hash(hash) {
            return None;
        }
        // Mix the entire input so unrelated hashes with common prefixes spread
        // evenly. Every replica must select the same slot for invalidation.
        let digest = Sha256::digest(hash.as_bytes());
        Some(Self(
            u16::from_be_bytes([digest[0], digest[1]]) % ASSET_GATE_SLOTS,
        ))
    }

    pub(crate) fn data_key(self) -> String {
        format!("assetgate:v2:{}", self.0)
    }

    pub(crate) fn generation_key(self) -> String {
        format!("assetgate-generation:v2:{}", self.0)
    }

    pub(crate) async fn generation(self, cache: &dyn Cache) -> String {
        // A replica can retain a previous token in L1 even after another
        // replica has retired the slot. The generation fences in-flight SQL
        // fills as well as ordinary reads, so only the shared tier can answer.
        let value = cache.get_authoritative(&self.generation_key()).await;
        decode_generation(value.as_deref())
    }

    pub(crate) async fn invalidate(self, cache: &dyn Cache) {
        let token = Uuid::new_v4().simple().to_string();
        cache
            .set_authoritative(
                &self.generation_key(),
                token.as_bytes(),
                Some(ASSET_GATE_GENERATION_TTL),
            )
            .await;
        cache.remove(&self.data_key()).await;
    }
}

/// Publish the generation first. A late writer checks it before and after
/// publication. Other replicas can keep the payload in L1, but the identity
/// must match the authoritative generation and the current time window.
pub(crate) async fn invalidate_asset_gate(st: &SharedState, hash: &str) {
    if let Some(slot) = AssetGateSlot::for_hash(hash) {
        slot.invalidate(st.cache.as_ref()).await;
    }
}

/// Delete an attachment row and, for a local attachment, release its blob.
/// Mirrors RSCTF `BlobRepository.DeleteAttachment`. Idempotent when the row is
/// already gone.
pub(crate) async fn delete_attachment(st: &SharedState, attachment_id: i32) -> AppResult<()> {
    let affected_hash = sqlx::query_scalar::<_, String>(
        r#"SELECT file.hash
             FROM "Attachments" attachment
             JOIN "Files" file ON file.id = attachment.local_file_id
            WHERE attachment.id = $1"#,
    )
    .bind(attachment_id)
    .fetch_optional(st.pg())
    .await
    .map_err(|error| AppError::internal(error.to_string()))?;
    let deleted_hash =
        crate::services::blob_refs::delete_attachment(st.pg(), attachment_id).await?;
    if let Some(hash) = affected_hash.as_deref() {
        invalidate_asset_gate(st, hash).await;
    }
    if let Some(hash) = deleted_hash {
        if let Err(error) =
            crate::services::blob_refs::purge_if_unreferenced(st.pg(), st.storage.as_ref(), &hash)
                .await
        {
            tracing::warn!(%error, %hash, "deleted attachment blob purge failed");
        }
    }
    Ok(())
}
