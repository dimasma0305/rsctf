//! Hash-verified OCI graph transformation using bounded file ranges.
use super::{
    archive::digest,
    spool::{self, Spool},
    Failure,
};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::Read,
};

pub(super) struct Image {
    pub archive: Spool,
    pub archive_digest: String,
    pub manifest: String,
    pub config: String,
    pub expanded: u64,
}

#[derive(Clone, Copy)]
pub(super) struct Budget {
    pub archive: u64,
    pub expanded: u64,
    pub oversized: Failure,
}

#[derive(Clone, Copy)]
struct Member {
    offset: u64,
    len: u64,
}
type Members = BTreeMap<String, Member>;

fn files(input: &Spool, budget: Budget) -> Result<Members, Failure> {
    if input.len > budget.archive {
        return Err(budget.oversized);
    }
    let mut archive = tar::Archive::new(input.reader().map_err(|_| Failure::Storage)?);
    let mut files = BTreeMap::new();
    let mut total = 0u64;
    for (count, entry) in archive.entries().map_err(|_| Failure::Image)?.enumerate() {
        if count >= 8192 {
            return Err(Failure::Image);
        }
        let entry = entry.map_err(|_| Failure::Image)?;
        if entry.header().entry_type().is_dir() {
            continue;
        }
        if !entry.header().entry_type().is_file() {
            return Err(Failure::Image);
        }
        let path = entry.path().map_err(|_| Failure::Image)?.into_owned();
        if path
            .components()
            .any(|p| !matches!(p, std::path::Component::Normal(_)))
        {
            return Err(Failure::Image);
        }
        let name = path.to_str().ok_or(Failure::Image)?.to_owned();
        let len = entry.size();
        total = total
            .checked_add(len)
            .filter(|n| *n <= budget.archive)
            .ok_or(budget.oversized)?;
        let offset = entry.raw_file_position();
        if offset.checked_add(len).is_none_or(|n| n > input.len)
            || files.insert(name, Member { offset, len }).is_some()
        {
            return Err(Failure::Image);
        }
    }
    Ok(files)
}

fn member(files: &Members, name: &str) -> Result<Member, Failure> {
    files.get(name).copied().ok_or(Failure::Image)
}

fn json(input: &Spool, member: Member) -> Result<serde_json::Value, Failure> {
    if member.len > 1024 * 1024 {
        return Err(Failure::Image);
    }
    serde_json::from_reader(input.slice(member.offset, member.len)).map_err(|_| Failure::Image)
}

fn hash(mut reader: impl Read) -> Result<String, Failure> {
    let mut hasher = Sha256::new();
    let mut buffer = [0; 65536];
    loop {
        let n = reader.read(&mut buffer).map_err(|_| Failure::Image)?;
        if n == 0 {
            break;
        }
        hasher.update(&buffer[..n]);
    }
    Ok(format!("sha256:{}", hex::encode(hasher.finalize())))
}

fn descriptor(id: &str, len: u64, media: &str) -> serde_json::Value {
    serde_json::json!({"mediaType":media,"digest":id,"size":len})
}

fn create(input: &Spool, budget: Budget) -> Result<tar::Builder<Spool>, Failure> {
    let mut out = tar::Builder::new(input.sibling(budget.archive)?);
    // Explicit parents let Skopeo extract as an unprivileged user without chown.
    for name in ["blobs/", "blobs/sha256/"] {
        let mut header = tar::Header::new_gnu();
        header.set_entry_type(tar::EntryType::Directory);
        header.set_size(0);
        header.set_uid(0);
        header.set_gid(0);
        header.set_mode(0o755);
        header.set_cksum();
        out.append_data(&mut header, name, std::io::empty())
            .map_err(|e| spool::failure(e, budget.oversized))?;
    }
    Ok(out)
}

fn copy(
    out: &mut tar::Builder<Spool>,
    name: &str,
    input: &Spool,
    part: Member,
    budget: Budget,
) -> Result<(), Failure> {
    let mut header = tar::Header::new_gnu();
    header.set_size(part.len);
    header.set_mode(0o600);
    header.set_uid(1000);
    header.set_gid(1000);
    header.set_cksum();
    out.append_data(&mut header, name, input.slice(part.offset, part.len))
        .map_err(|e| spool::failure(e, budget.oversized))
}

fn document(
    out: &mut tar::Builder<Spool>,
    name: &str,
    value: &serde_json::Value,
    budget: Budget,
) -> Result<(), Failure> {
    let bytes = serde_json::to_vec(value).map_err(|_| Failure::Image)?;
    let mut header = tar::Header::new_gnu();
    header.set_size(bytes.len() as u64);
    header.set_mode(0o600);
    header.set_cksum();
    out.append_data(&mut header, name, bytes.as_slice())
        .map_err(|e| spool::failure(e, budget.oversized))
}

fn finish(mut out: tar::Builder<Spool>, budget: Budget) -> Result<Spool, Failure> {
    out.finish()
        .map_err(|e| spool::failure(e, budget.oversized))?;
    out.into_inner()
        .map_err(|e| spool::failure(e, budget.oversized))
}

pub(super) fn base_layout(saved: Spool, expected: &str, budget: Budget) -> Result<Image, Failure> {
    let mut members = files(&saved, budget)?;
    if members.contains_key("index.json") {
        return verify_graph(saved, budget, Some(expected));
    }
    let manifest = json(&saved, member(&members, "manifest.json")?)?;
    let entries = manifest
        .as_array()
        .filter(|v| v.len() == 1)
        .ok_or(Failure::Base)?;
    let item = &entries[0];
    let config = member(&members, item["Config"].as_str().ok_or(Failure::Base)?)?;
    if hash(saved.slice(config.offset, config.len))? != expected {
        return Err(Failure::Base);
    }
    let mut out = create(&saved, budget)?;
    copy(
        &mut out,
        &format!("blobs/sha256/{}", &expected[7..]),
        &saved,
        config,
        budget,
    )?;
    let config_desc = descriptor(
        expected,
        config.len,
        "application/vnd.oci.image.config.v1+json",
    );
    let mut layers = Vec::new();
    for layer in item["Layers"].as_array().ok_or(Failure::Base)? {
        let part = members
            .remove(layer.as_str().ok_or(Failure::Base)?)
            .ok_or(Failure::Base)?;
        let id = hash(saved.slice(part.offset, part.len))?;
        copy(
            &mut out,
            &format!("blobs/sha256/{}", &id[7..]),
            &saved,
            part,
            budget,
        )?;
        layers.push(descriptor(
            &id,
            part.len,
            "application/vnd.oci.image.layer.v1.tar",
        ));
    }
    let manifest = serde_json::json!({"schemaVersion":2,"mediaType":"application/vnd.oci.image.manifest.v1+json","config":config_desc,"layers":layers});
    let bytes = serde_json::to_vec(&manifest).map_err(|_| Failure::Image)?;
    let id = digest(&bytes);
    document(
        &mut out,
        &format!("blobs/sha256/{}", &id[7..]),
        &manifest,
        budget,
    )?;
    document(
        &mut out,
        "index.json",
        &serde_json::json!({"schemaVersion":2,"manifests":[descriptor(&id,bytes.len() as u64,"application/vnd.oci.image.manifest.v1+json")]}),
        budget,
    )?;
    document(
        &mut out,
        "oci-layout",
        &serde_json::json!({"imageLayoutVersion":"1.0.0"}),
        budget,
    )?;
    let converted = finish(out, budget)?;
    drop(saved);
    verify(converted, budget)
}

fn blob(
    input: &Spool,
    files: &Members,
    descriptor: &serde_json::Value,
) -> Result<(Member, String), Failure> {
    if descriptor.get("urls").is_some() {
        return Err(Failure::Image);
    }
    let id = descriptor["digest"]
        .as_str()
        .filter(|id| crate::services::challenge_images::is_local_image_id(id))
        .ok_or(Failure::Image)?;
    let part = member(files, &format!("blobs/sha256/{}", &id[7..]))?;
    if descriptor["size"].as_u64() != Some(part.len)
        || hash(input.slice(part.offset, part.len))? != id
    {
        return Err(Failure::Image);
    }
    Ok((part, id.into()))
}

pub(super) fn verify(input: Spool, budget: Budget) -> Result<Image, Failure> {
    verify_graph(input, budget, None)
}

// Docker's containerd store can export a schema 2 manifest in an OCI layout.
// Convert only approved starters. Builder output must already be OCI.
fn normalize_starter(manifest: &mut serde_json::Value) -> Result<(), Failure> {
    if manifest["config"]["mediaType"] != "application/vnd.docker.container.image.v1+json" {
        return Err(Failure::Image);
    }
    manifest["mediaType"] = "application/vnd.oci.image.manifest.v1+json".into();
    manifest["config"]["mediaType"] = "application/vnd.oci.image.config.v1+json".into();
    for layer in manifest["layers"].as_array_mut().ok_or(Failure::Image)? {
        layer["mediaType"] = match layer["mediaType"].as_str() {
            Some("application/vnd.docker.image.rootfs.diff.tar.gzip") => {
                "application/vnd.oci.image.layer.v1.tar+gzip"
            }
            Some("application/vnd.docker.image.rootfs.diff.tar") => {
                "application/vnd.oci.image.layer.v1.tar"
            }
            _ => return Err(Failure::Image),
        }
        .into();
    }
    Ok(())
}

fn verify_graph(input: Spool, budget: Budget, starter: Option<&str>) -> Result<Image, Failure> {
    let files = files(&input, budget)?;
    if json(&input, member(&files, "oci-layout")?)?["imageLayoutVersion"] != "1.0.0" {
        return Err(Failure::Image);
    }
    let index = json(&input, member(&files, "index.json")?)?;
    if index["schemaVersion"] != 2 {
        return Err(Failure::Image);
    }
    let descriptors = index["manifests"]
        .as_array()
        .filter(|v| v.len() == 1)
        .ok_or(Failure::Image)?;
    let (manifest_part, id) = blob(&input, &files, &descriptors[0])?;
    let mut manifest = json(&input, manifest_part)?;
    let convert = starter.is_some()
        && manifest["mediaType"] == "application/vnd.docker.distribution.manifest.v2+json";
    if convert {
        normalize_starter(&mut manifest)?;
    }
    if manifest["schemaVersion"] != 2
        || manifest["mediaType"] != "application/vnd.oci.image.manifest.v1+json"
        || manifest["config"]["mediaType"] != "application/vnd.oci.image.config.v1+json"
    {
        return Err(Failure::Image);
    }
    let (config_part, config_id) = blob(&input, &files, &manifest["config"])?;
    // Pin to the original bytes, before any change of media types.
    if starter.is_some_and(|expected| expected != id && expected != config_id) {
        return Err(Failure::Base);
    }
    let config = json(&input, config_part)?;
    let runtime = config
        .get("config")
        .and_then(serde_json::Value::as_object)
        .ok_or(Failure::Image)?;
    // Do not ignore a differently cased field interpreted by a Go runtime.
    for (key, value) in runtime {
        if value.is_null() {
            continue;
        }
        if key.eq_ignore_ascii_case("Volumes") && !value.as_object().is_some_and(|v| v.is_empty()) {
            return Err(Failure::PersistentVolumes);
        }
        if key.eq_ignore_ascii_case("Env") {
            for entry in value.as_array().ok_or(Failure::Image)? {
                if crate::services::container::stateless::declares_flag(
                    entry.as_str().ok_or(Failure::Image)?,
                ) {
                    return Err(Failure::Image);
                }
            }
        }
    }
    if config["os"].as_str() != Some("linux")
        || config["rootfs"]["type"] != "layers"
        || !matches!(config["architecture"].as_str(), Some("amd64" | "arm64"))
    {
        return Err(Failure::Image);
    }
    let layers = manifest["layers"].as_array().ok_or(Failure::Image)?;
    let diff_ids = config["rootfs"]["diff_ids"]
        .as_array()
        .filter(|v| v.len() == layers.len())
        .ok_or(Failure::Image)?;
    let mut expanded = 0u64;
    for (layer, diff_id) in layers.iter().zip(diff_ids) {
        let (part, _) = blob(&input, &files, layer)?;
        let slice = input.slice(part.offset, part.len);
        let mut reader: Box<dyn Read + '_> = match layer["mediaType"].as_str() {
            Some("application/vnd.oci.image.layer.v1.tar") => Box::new(slice),
            Some("application/vnd.oci.image.layer.v1.tar+gzip") => {
                Box::new(flate2::read::GzDecoder::new(slice))
            }
            _ => return Err(Failure::Image),
        };
        let mut hasher = Sha256::new();
        let mut buffer = [0; 65536];
        loop {
            let count = reader.read(&mut buffer).map_err(|_| Failure::Image)?;
            if count == 0 {
                break;
            }
            expanded = expanded
                .checked_add(count as u64)
                .filter(|n| *n <= budget.expanded)
                .ok_or(budget.oversized)?;
            hasher.update(&buffer[..count]);
        }
        if diff_id.as_str() != Some(format!("sha256:{}", hex::encode(hasher.finalize())).as_str()) {
            return Err(Failure::Image);
        }
    }
    let mut out = create(&input, budget)?;
    let (id, manifest_len) = if convert {
        let bytes = serde_json::to_vec(&manifest).map_err(|_| Failure::Image)?;
        let digest = digest(&bytes);
        document(
            &mut out,
            &format!("blobs/sha256/{}", &digest[7..]),
            &manifest,
            budget,
        )?;
        (digest, bytes.len() as u64)
    } else {
        copy(
            &mut out,
            &format!("blobs/sha256/{}", &id[7..]),
            &input,
            manifest_part,
            budget,
        )?;
        (id, manifest_part.len)
    };
    document(
        &mut out,
        "index.json",
        &serde_json::json!({"schemaVersion":2,"manifests":[descriptor(&id,manifest_len,"application/vnd.oci.image.manifest.v1+json")]}),
        budget,
    )?;
    document(
        &mut out,
        "oci-layout",
        &serde_json::json!({"imageLayoutVersion":"1.0.0"}),
        budget,
    )?;
    let mut names = BTreeSet::from([format!("blobs/sha256/{}", &config_id[7..])]);
    let mut paths = Vec::new();
    for layer in layers {
        let id = layer["digest"].as_str().ok_or(Failure::Image)?;
        let path = format!("blobs/sha256/{}", &id[7..]);
        names.insert(path.clone());
        paths.push(path);
    }
    for name in names {
        copy(&mut out, &name, &input, member(&files, &name)?, budget)?;
    }
    if layers
        .iter()
        .all(|layer| layer["mediaType"] == "application/vnd.oci.image.layer.v1.tar")
    {
        document(
            &mut out,
            "manifest.json",
            &serde_json::json!([{"Config":format!("blobs/sha256/{}", &config_id[7..]),"Layers":paths,"RepoTags":[]}]),
            budget,
        )?;
    }
    let archive = finish(out, budget)?;
    let archive_digest = hash(archive.slice(0, archive.len))?
        .trim_start_matches("sha256:")
        .to_owned();
    Ok(Image {
        archive,
        archive_digest,
        manifest: id,
        config: config_id,
        expanded,
    })
}

pub(super) fn for_import(image: &Image, tag: &str, budget: Budget) -> Result<Spool, Failure> {
    let files = files(&image.archive, budget)?;
    let mut out = create(&image.archive, budget)?;
    for (name, part) in files {
        if name == "index.json" || name == "manifest.json" {
            let mut value = json(&image.archive, part)?;
            if name == "index.json" {
                // containerd uses the fully qualified name, while an OCI
                // ref.name carries just the tag within the repository.
                let (_, version) = tag.rsplit_once(':').ok_or(Failure::Image)?;
                value["manifests"][0]["annotations"] = serde_json::json!({
                    "io.containerd.image.name": format!("docker.io/{tag}"),
                    "org.opencontainers.image.ref.name": version,
                });
            } else {
                value[0]["RepoTags"] = serde_json::json!([tag]);
            }
            document(&mut out, &name, &value, budget)?;
        } else {
            copy(&mut out, &name, &image.archive, part, budget)?;
        }
    }
    finish(out, budget)
}
