use super::{queue::Inputs, Failure, MAX_IMAGE};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    io::{Cursor, Read},
};

pub(super) struct Context {
    pub source: Vec<u8>,
    pub recipe: Vec<u8>,
    pub configured_recipe: Option<String>,
    pub base: String,
}

pub(super) struct Image {
    pub bytes: Vec<u8>,
    pub archive_digest: String,
    pub manifest: String,
    pub config: String,
}

pub(super) fn digest(bytes: &[u8]) -> String {
    format!("sha256:{}", hex::encode(Sha256::digest(bytes)))
}

pub(super) fn context(mut source: File, inputs: Inputs) -> Result<Context, Failure> {
    let mut zip = Vec::new();
    source
        .by_ref()
        .take(crate::utils::upload::SOURCE_ARCHIVE_BLOB_BYTES as u64 + 1)
        .read_to_end(&mut zip)
        .map_err(|_| Failure::Source)?;
    let mut tar = Vec::new();
    super::super::write_verified_context(&zip, &inputs.tree_id, &mut tar)
        .map_err(|_| Failure::Source)?;
    let recipe = match &inputs.recipe {
        Some(recipe) => recipe.as_bytes().to_vec(),
        None => {
            let mut original =
                zip::ZipArchive::new(Cursor::new(inputs.archive)).map_err(|_| Failure::Recipe)?;
            let mut recipe = Vec::new();
            original
                .by_name("Dockerfile")
                .map_err(|_| Failure::Recipe)?
                .take(65537)
                .read_to_end(&mut recipe)
                .map_err(|_| Failure::Recipe)?;
            recipe
        }
    };
    validate_recipe(&recipe)?;
    let base = inputs
        .base
        .filter(|base| crate::services::challenge_images::is_local_image_id(base))
        .ok_or(Failure::Base)?;
    Ok(Context {
        source: tar,
        recipe,
        configured_recipe: inputs.recipe,
        base,
    })
}

/// Only the explicitly approved base and previous stages can supply filesystem inputs.
/// BuildKit independently denies network and insecure entitlements.
pub(crate) fn validate_recipe(recipe: &[u8]) -> Result<(), Failure> {
    if recipe.is_empty() || recipe.len() > 65536 {
        return Err(Failure::Recipe);
    }
    let text = std::str::from_utf8(recipe).map_err(|_| Failure::Recipe)?;
    let mut stages = BTreeSet::from(["rsctf-starter".to_string(), "scratch".to_string()]);
    let mut found = false;
    let normalized = text.replace("\\\r\n", " ").replace("\\\n", " ");
    for line in normalized.lines().map(str::trim) {
        if line.starts_with('#') {
            let comment = line.trim_start_matches('#').trim().to_ascii_lowercase();
            if comment.starts_with("syntax") || comment.starts_with("escape") {
                return Err(Failure::Recipe);
            }
            continue;
        }
        let words: Vec<_> = line.split_whitespace().collect();
        if words
            .first()
            .is_none_or(|word| !word.eq_ignore_ascii_case("FROM"))
        {
            continue;
        }
        if !matches!(words.len(), 2 | 4) || !stages.contains(words[1]) {
            return Err(Failure::Recipe);
        }
        if words.len() == 4 {
            if !words[2].eq_ignore_ascii_case("AS")
                || !words[3]
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
            {
                return Err(Failure::Recipe);
            }
            stages.insert(words[3].to_string());
        }
        found = true;
    }
    if found {
        Ok(())
    } else {
        Err(Failure::Recipe)
    }
}

pub(super) fn append(
    out: &mut tar::Builder<Vec<u8>>,
    name: &str,
    data: &[u8],
    mode: u32,
) -> Result<(), Failure> {
    let mut header = tar::Header::new_gnu();
    header.set_size(data.len() as u64);
    header.set_mode(mode);
    header.set_uid(1000);
    header.set_gid(1000);
    header.set_cksum();
    out.append_data(&mut header, name, data)
        .map_err(|_| Failure::Image)
}

fn files(bytes: &[u8]) -> Result<BTreeMap<String, &[u8]>, Failure> {
    if bytes.len() > MAX_IMAGE {
        return Err(Failure::Image);
    }
    let mut archive = tar::Archive::new(Cursor::new(bytes));
    let mut files = BTreeMap::new();
    let mut total = 0usize;
    for entry in archive.entries().map_err(|_| Failure::Image)? {
        let entry = entry.map_err(|_| Failure::Image)?;
        if entry.header().entry_type().is_dir() {
            continue;
        }
        if !entry.header().entry_type().is_file() || files.len() >= 8192 {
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
        let size = usize::try_from(entry.size()).map_err(|_| Failure::Image)?;
        total = total
            .checked_add(size)
            .filter(|n| *n <= MAX_IMAGE)
            .ok_or(Failure::Image)?;
        let start = usize::try_from(entry.raw_file_position()).map_err(|_| Failure::Image)?;
        let end = start.checked_add(size).ok_or(Failure::Image)?;
        let data = bytes.get(start..end).ok_or(Failure::Image)?;
        if files.insert(name, data).is_some() {
            return Err(Failure::Image);
        }
    }
    Ok(files)
}

fn json(bytes: &[u8]) -> Result<serde_json::Value, Failure> {
    if bytes.len() > 1024 * 1024 {
        return Err(Failure::Image);
    }
    serde_json::from_slice(bytes).map_err(|_| Failure::Image)
}

fn descriptor(data: &[u8], media: &str) -> serde_json::Value {
    serde_json::json!({"mediaType":media,"digest":digest(data),"size":data.len()})
}

fn oci_archive() -> Result<tar::Builder<Vec<u8>>, Failure> {
    let mut out = tar::Builder::new(Vec::new());
    // Skopeo's unprivileged extractor skips chown for explicit directories,
    // but attempts it for implicit parents. Emit both parents before blobs.
    for name in ["blobs/", "blobs/sha256/"] {
        let mut header = tar::Header::new_gnu();
        header.set_entry_type(tar::EntryType::Directory);
        header.set_size(0);
        header.set_uid(0);
        header.set_gid(0);
        header.set_mode(0o755);
        header.set_cksum();
        out.append_data(&mut header, name, std::io::empty())
            .map_err(|_| Failure::Image)?;
    }
    Ok(out)
}

/// Convert Docker's saved, approved local image into an offline OCI layout.
/// The config hash must equal the immutable starter image receipt.
pub(super) fn base_layout(bytes: &[u8], expected: &str) -> Result<(Vec<u8>, String), Failure> {
    let mut saved = files(bytes)?;
    // Engines using the containerd store already export OCI.
    if saved.contains_key("index.json") {
        let image = verify(bytes.to_vec())?;
        if image.config != expected {
            return Err(Failure::Base);
        }
        return Ok((image.bytes, image.manifest));
    }
    let manifest = json(saved.get("manifest.json").ok_or(Failure::Base)?)?;
    let entries = manifest
        .as_array()
        .filter(|v| v.len() == 1)
        .ok_or(Failure::Base)?;
    let item = &entries[0];
    let config = saved
        .get(item["Config"].as_str().ok_or(Failure::Base)?)
        .ok_or(Failure::Base)?;
    if digest(config) != expected {
        return Err(Failure::Base);
    }
    let mut out = tar::Builder::new(Vec::new());
    append(
        &mut out,
        &format!("blobs/sha256/{}", &expected[7..]),
        config,
        0o600,
    )?;
    let config_desc = descriptor(config, "application/vnd.oci.image.config.v1+json");
    let mut layers = Vec::new();
    for layer in item["Layers"].as_array().ok_or(Failure::Base)? {
        let data = saved
            .remove(layer.as_str().ok_or(Failure::Base)?)
            .ok_or(Failure::Base)?;
        let id = digest(data);
        append(&mut out, &format!("blobs/sha256/{}", &id[7..]), data, 0o600)?;
        layers.push(descriptor(data, "application/vnd.oci.image.layer.v1.tar"));
    }
    let manifest=serde_json::to_vec(&serde_json::json!({"schemaVersion":2,
        "mediaType":"application/vnd.oci.image.manifest.v1+json","config":config_desc,"layers":layers})).map_err(|_|Failure::Image)?;
    let id = digest(&manifest);
    append(
        &mut out,
        &format!("blobs/sha256/{}", &id[7..]),
        &manifest,
        0o600,
    )?;
    let index=serde_json::to_vec(&serde_json::json!({"schemaVersion":2,"manifests":[descriptor(&manifest,"application/vnd.oci.image.manifest.v1+json")]})).map_err(|_|Failure::Image)?;
    append(&mut out, "index.json", &index, 0o600)?;
    append(
        &mut out,
        "oci-layout",
        br#"{"imageLayoutVersion":"1.0.0"}"#,
        0o600,
    )?;
    out.finish().map_err(|_| Failure::Image)?;
    let bytes = out.into_inner().map_err(|_| Failure::Image)?;
    let image = verify(bytes).map_err(|_| Failure::Base)?;
    Ok((image.bytes, id))
}

fn blob<'a>(
    files: &'a BTreeMap<String, &[u8]>,
    descriptor: &serde_json::Value,
) -> Result<(&'a [u8], String), Failure> {
    if descriptor.get("urls").is_some() {
        return Err(Failure::Image);
    }
    let id = descriptor["digest"]
        .as_str()
        .filter(|id| crate::services::challenge_images::is_local_image_id(id))
        .ok_or(Failure::Image)?;
    let bytes = files
        .get(&format!("blobs/sha256/{}", &id[7..]))
        .ok_or(Failure::Image)?;
    if descriptor["size"].as_u64() != Some(bytes.len() as u64) || digest(bytes) != id {
        return Err(Failure::Image);
    }
    Ok((bytes, id.to_string()))
}

/// Give the host importer one coordinator-owned attempt tag atomically with
/// loading. A crash after Docker accepts the archive must remain discoverable
/// by cleanup; tagging in a later API call would leave an orphan window.
pub(super) fn for_import(image: &Image, tag: &str) -> Result<Vec<u8>, Failure> {
    let verified = files(&image.bytes)?;
    let mut out = oci_archive()?;
    for (name, data) in verified {
        if name == "index.json" {
            let mut index = json(data)?;
            index["manifests"][0]["annotations"] =
                serde_json::json!({"org.opencontainers.image.ref.name":tag});
            let data = serde_json::to_vec(&index).map_err(|_| Failure::Image)?;
            append(&mut out, &name, &data, 0o600)?;
        } else if name == "manifest.json" {
            let mut manifest = json(data)?;
            manifest[0]["RepoTags"] = serde_json::json!([tag]);
            let data = serde_json::to_vec(&manifest).map_err(|_| Failure::Image)?;
            append(&mut out, &name, &data, 0o600)?;
        } else {
            append(&mut out, &name, data, 0o600)?;
        }
    }
    out.finish().map_err(|_| Failure::Image)?;
    let bytes = out.into_inner().map_err(|_| Failure::Image)?;
    if bytes.len() > MAX_IMAGE {
        return Err(Failure::Image);
    }
    Ok(bytes)
}

pub(super) fn verify(bytes: Vec<u8>) -> Result<Image, Failure> {
    let files = files(&bytes)?;
    if json(files.get("oci-layout").ok_or(Failure::Image)?)?["imageLayoutVersion"] != "1.0.0" {
        return Err(Failure::Image);
    }
    let index = json(files.get("index.json").ok_or(Failure::Image)?)?;
    if index["schemaVersion"] != 2 {
        return Err(Failure::Image);
    }
    let manifests = index["manifests"]
        .as_array()
        .filter(|v| v.len() == 1)
        .ok_or(Failure::Image)?;
    let (manifest_bytes, id) = blob(&files, &manifests[0])?;
    let manifest = json(manifest_bytes)?;
    if manifest["schemaVersion"].as_u64() != Some(2)
        || manifest["mediaType"] != "application/vnd.oci.image.manifest.v1+json"
        || manifest["config"]["mediaType"] != "application/vnd.oci.image.config.v1+json"
    {
        return Err(Failure::Image);
    }
    let (config, config_id) = blob(&files, &manifest["config"])?;
    let config = json(config)?;
    if config["os"].as_str() != Some("linux")
        || config["rootfs"]["type"] != "layers"
        || !matches!(config["architecture"].as_str(), Some("amd64" | "arm64"))
    {
        return Err(Failure::Image);
    }
    let layers = manifest["layers"].as_array().ok_or(Failure::Image)?;
    let diff_ids = config["rootfs"]["diff_ids"]
        .as_array()
        .filter(|ids| ids.len() == layers.len())
        .ok_or(Failure::Image)?;
    let mut total = 0u64;
    for (layer, diff_id) in layers.iter().zip(diff_ids) {
        let (data, _) = blob(&files, layer)?;
        let mut hasher = Sha256::new();
        let mut reader: Box<dyn Read + '_> = match layer["mediaType"].as_str() {
            Some("application/vnd.oci.image.layer.v1.tar") => Box::new(Cursor::new(data)),
            Some("application/vnd.oci.image.layer.v1.tar+gzip") => {
                Box::new(flate2::read::GzDecoder::new(data))
            }
            _ => return Err(Failure::Image),
        };
        let mut buffer = [0u8; 32768];
        loop {
            let count = reader.read(&mut buffer).map_err(|_| Failure::Image)?;
            if count == 0 {
                break;
            }
            total = total
                .checked_add(count as u64)
                .filter(|n| *n <= MAX_IMAGE as u64)
                .ok_or(Failure::Image)?;
            hasher.update(&buffer[..count]);
        }
        if diff_id.as_str() != Some(format!("sha256:{}", hex::encode(hasher.finalize())).as_str()) {
            return Err(Failure::Image);
        }
    }
    // Repack only the verified graph. An archive must never smuggle Docker's
    // manifest.json, tags, or OCI reference annotations into the host importer.
    let mut out = oci_archive()?;
    let clean_index = serde_json::to_vec(&serde_json::json!({"schemaVersion":2,
        "manifests":[descriptor(manifest_bytes,"application/vnd.oci.image.manifest.v1+json")]}))
    .map_err(|_| Failure::Image)?;
    append(&mut out, "index.json", &clean_index, 0o600)?;
    append(
        &mut out,
        "oci-layout",
        br#"{"imageLayoutVersion":"1.0.0"}"#,
        0o600,
    )?;
    let mut names = BTreeSet::from([
        format!("blobs/sha256/{}", &id[7..]),
        format!("blobs/sha256/{}", &config_id[7..]),
    ]);
    for layer in layers {
        names.insert(format!(
            "blobs/sha256/{}",
            &layer["digest"].as_str().ok_or(Failure::Image)?[7..]
        ));
    }
    for name in names {
        append(
            &mut out,
            &name,
            files.get(&name).ok_or(Failure::Image)?,
            0o600,
        )?;
    }
    // The native exporter uses uncompressed layers. Supply Docker's compatible
    // receipt ourselves for engines using the classic image store; no tags.
    if layers
        .iter()
        .all(|layer| layer["mediaType"] == "application/vnd.oci.image.layer.v1.tar")
    {
        let paths: Vec<_> = layers
            .iter()
            .map(|layer| {
                format!(
                    "blobs/sha256/{}",
                    layer["digest"]
                        .as_str()
                        .unwrap_or("")
                        .get(7..)
                        .unwrap_or("")
                )
            })
            .collect();
        let docker=serde_json::to_vec(&serde_json::json!([{"Config":format!("blobs/sha256/{}",&config_id[7..]),"Layers":paths,"RepoTags":[]}])).map_err(|_|Failure::Image)?;
        append(&mut out, "manifest.json", &docker, 0o600)?;
    }
    out.finish().map_err(|_| Failure::Image)?;
    let bytes = out.into_inner().map_err(|_| Failure::Image)?;
    if bytes.len() > MAX_IMAGE {
        return Err(Failure::Image);
    }
    let archive_digest = hex::encode(Sha256::digest(&bytes));
    Ok(Image {
        bytes,
        archive_digest,
        manifest: id,
        config: config_id,
    })
}
