//! Persist the deployment selected at create time across proxy owner restarts.
//! Docker supplies the immutable container ID and labels. Image labels may not
//! supply this record, and the record never grants additional host privileges.
#![deny(clippy::unwrap_used, clippy::expect_used)]

use super::{denied, inspect::canonical, LINK_LABEL, PORT_LABEL};
use crate::services::challenge_images::{
    inspect_matches_immutable_reference, inspected_local_image_id,
};
use crate::services::container::{docker, stateless, OPERATION_LABEL};
use crate::utils::error::AppResult;
use bollard::models::{ContainerInspectResponse, HostConfig, ImageInspect};
use std::collections::HashMap;

pub(super) const LABEL: &str = "rsctf.proxy-link.deployment";

fn fingerprint(
    labels: &HashMap<String, String>,
    reference: &str,
    local_id: &str,
    user: Option<&str>,
    readonly: bool,
) -> Option<String> {
    let launch = labels.get(docker::LAUNCH_SPEC_LABEL)?;
    if !canonical(launch) {
        return None;
    }
    let identity = (
        "docker-deployment-v1",
        launch,
        labels.get(OPERATION_LABEL)?,
        labels.get(LINK_LABEL)?,
        labels.get(PORT_LABEL)?,
        reference,
        local_id,
        user.unwrap_or_default(),
        readonly,
    );
    Some(crate::utils::codec::sha256_hex(
        &serde_json::to_vec(&identity).ok()?,
    ))
}

pub(super) fn record(
    host: &HostConfig,
    labels: &mut HashMap<String, String>,
    image: &ImageInspect,
    reference: &str,
) -> AppResult<()> {
    if !inspect_matches_immutable_reference(image, reference) {
        return Err(denied());
    }
    let value = fingerprint(
        labels,
        reference,
        inspected_local_image_id(image).ok_or_else(denied)?,
        image.config.as_ref().ok_or_else(denied)?.user.as_deref(),
        host.readonly_rootfs.unwrap_or(false),
    )
    .ok_or_else(denied)?;
    labels.insert(LABEL.into(), value);
    Ok(())
}

fn empty<T>(values: &Option<Vec<T>>) -> bool {
    values.as_ref().is_none_or(Vec::is_empty)
}

pub(super) fn matches(info: &ContainerInspectResponse) -> bool {
    let (Some(host), Some(config)) = (&info.host_config, &info.config) else {
        return false;
    };
    let Some(labels) = config.labels.as_ref() else {
        return false;
    };
    if stateless::check_container(info).is_err()
        || !empty(&host.cap_add)
        || !empty(&host.group_add)
        || !empty(&host.devices)
        || !empty(&host.device_requests)
        || !empty(&host.device_cgroup_rules)
        || !empty(&host.links)
        || !empty(&host.extra_hosts)
        || !host.pid_mode.as_deref().unwrap_or_default().is_empty()
        || !host.uts_mode.as_deref().unwrap_or_default().is_empty()
        || !matches!(host.ipc_mode.as_deref(), None | Some("" | "private"))
        || !host.userns_mode.as_deref().unwrap_or_default().is_empty()
    {
        return false;
    }
    let Some(expected) = labels.get(LABEL) else {
        // Already-running pre-upgrade links have no deployment record. Only
        // their complete historical policy is valid, never an unmarked writable root.
        return labels
            .get(docker::LAUNCH_SPEC_LABEL)
            .is_some_and(|v| canonical(v))
            && docker::has_hardened_root(info)
            && host.cap_drop.as_ref().is_some_and(|caps| caps.len() == 1)
            && host
                .security_opt
                .as_ref()
                .is_some_and(|opts| opts.len() == 1);
    };
    let (Some(reference), Some(local_id), Some(readonly)) = (
        config.image.as_deref(),
        info.image.as_deref(),
        host.readonly_rootfs,
    ) else {
        return false;
    };
    // The common challenge deployment inherits Docker's capability set and
    // the image USER. It never requests security overrides or scratch mounts.
    if !empty(&host.cap_drop) || !empty(&host.security_opt) {
        return false;
    }
    let actual = fingerprint(
        labels,
        reference,
        local_id,
        config.user.as_deref(),
        readonly,
    );
    actual.as_ref() == Some(expected)
}
