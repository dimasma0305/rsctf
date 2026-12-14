use super::{queue::Inputs, Failure};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    fs::File,
    io::{Cursor, Read},
};

pub(super) struct Context {
    pub source: Vec<u8>,
    pub recipe: Vec<u8>,
    pub configured_recipe: Option<String>,
    pub base: super::base::ApprovedBase,
}

pub(super) use super::oci::{base_layout, for_import, verify, Image};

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
    let base = super::base::ApprovedBase::new(
        inputs.base.ok_or(Failure::Base)?,
        inputs.container_image.as_deref(),
        inputs.archive_build,
    )?;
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

pub(super) fn append<W: std::io::Write>(
    out: &mut tar::Builder<W>,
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
        .map_err(|error| super::spool::failure(error, Failure::StorageLimit))
}
