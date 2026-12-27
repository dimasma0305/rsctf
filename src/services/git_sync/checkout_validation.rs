//! Manifest validation before checkout publication.
#![deny(clippy::unwrap_used, clippy::expect_used)]
use super::*;

/// Validate parser and package inputs before publishing a checkout. Standalone
/// Git imports may omit .gzevent; binding discovery still owns event selection.
pub(in super::super) async fn validate_checkout_manifests(
    root: &Path,
) -> RepositoryValidationReport {
    validate_tree(root, Scope::Checkout).await
}
