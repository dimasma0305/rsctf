//! Manifest validation before checkout publication.
#![deny(clippy::unwrap_used, clippy::expect_used)]
use super::*;

/// Validate parser and package inputs before publishing a checkout. Standalone
/// Git imports may omit .gzevent; binding discovery still owns event selection.
pub(in super::super) async fn validate_checkout_manifests(
    root: &Path,
) -> RepositoryValidationReport {
    let mut report = RepositoryValidationReport::default();
    let events = match super::super::discovery::discover_events(root).await {
        Ok(paths) => paths,
        Err(error) => {
            report.error(root, root, error.to_string());
            return report;
        }
    };
    for (left, right) in overlapping_event_roots(&events) {
        report.error(
            root,
            &right,
            format!("nested event roots overlap {}", left.display()),
        );
    }
    for event in events {
        if let Some(model) = parse_yaml::<GzEventModel>(root, &event, ".gzevent", &mut report).await
        {
            if model
                .title
                .as_deref()
                .is_none_or(|title| title.trim().is_empty())
            {
                report.error(root, &event, "event title is required");
            }
            if let Err(error) = event_configuration(&model).validate() {
                report.error(root, &event, error.to_string());
            }
        }
    }
    let challenges = match super::super::discovery::discover_challenges(root).await {
        Ok(paths) => paths,
        Err(error) => {
            report.error(root, root, error.to_string());
            return report;
        }
    };
    for manifest in challenges {
        if let Some(model) =
            parse_yaml::<ChallengeYaml>(root, &manifest, "challenge manifest", &mut report).await
        {
            // An opted-out challenge is retained by import_manifest and must
            // not prevent unrelated challenges from receiving this generation.
            if model.ignore != Some(true) {
                validate_challenge(root, &manifest, &model, &mut report).await;
            }
        }
    }
    report
}
