//! Container and image administration on the selected runtime owner.
#![deny(clippy::unwrap_used, clippy::expect_used)]

use super::*;

pub(crate) fn runtime_router() -> Router<SharedState> {
    Router::new()
        .route(
            "/api/admin/config",
            get(get_config).layer(DefaultBodyLimit::max(96 * 1024)),
        )
        .route("/api/admin/teams/{id}", delete(delete_team))
        .route("/api/admin/participation/{id}", put(update_participation))
        .route("/api/admin/instances", get(instances))
        .route("/api/admin/instances/{id}", delete(destroy_instance))
        .route("/api/admin/instances/{id}/stats", get(instance_stats))
        .route(
            "/api/admin/builds/images",
            limited(Policy::Query, get(build_images)),
        )
        .route("/api/admin/builds/images", delete(delete_build_image))
        .route("/api/admin/builds/pruneimages", post(prune_images))
        .route(
            "/api/admin/builds/storage",
            limited(Policy::Query, get(build_storage_status)),
        )
        .route(
            "/api/admin/builds/prunestorage",
            post(cleanup_build_storage),
        )
        .route(
            "/api/admin/repobindings",
            get(list_repo_bindings).post(create_repo_binding),
        )
        .route("/api/admin/repobindings/{id}/scan", post(scan_repo_binding))
        .route(
            "/api/admin/repobindings/{id}/challenges/{challenge}/patch-settings/preview",
            limited(Policy::Query, post(preview_patch_settings)),
        )
        .route(
            "/api/admin/repobindings/{id}/challenges/{challenge}/patch-settings/apply",
            limited(Policy::Concurrency, post(apply_patch_settings)),
        )
}
