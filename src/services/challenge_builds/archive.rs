//! Validated ZIP-to-tar conversion for Docker build contexts.

use std::io::{Cursor, Read, Write};

pub(crate) const MAX_ENTRIES: usize = 2_048;
pub(crate) const MAX_FILE_BYTES: u64 = 64 * 1024 * 1024;
// This expansion bound is independent of the repository checkout disk budget. Kernel and
// VM challenges often split one build input into several individually bounded
// files, so the expanded context may legitimately exceed the compressed blob
// cap while every entry remains below MAX_FILE_BYTES.
pub(crate) const MAX_TOTAL_BYTES: u64 = 256 * 1024 * 1024;
const MAX_COMPRESSION_RATIO: u64 = 200;
const MAX_PATH_COMPONENTS: usize = 32;

/// Repack a ZIP archive's selected regular files into a POSIX ustar tarball.
/// Pending submissions retain their complete reviewed archive and record a
/// relative context subtree; that prefix is stripped without replacing the
/// provenance blob.
pub(super) fn zip_bytes_to_tar(
    zip_bytes: &[u8],
    context_subdir: Option<&str>,
) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    write_build_context(zip_bytes, context_subdir, &mut out)?;
    Ok(out)
}

pub(crate) fn write_build_context(
    zip_bytes: &[u8],
    context_subdir: Option<&str>,
    out: &mut dyn Write,
) -> Result<(), String> {
    visit_build_files(zip_bytes, context_subdir, |name, mode, size, data| {
        write_tar_entry(out, name, mode, size, data)
    })?;
    out.write_all(&[0; 1024]).map_err(|e| e.to_string())
}

/// Visit regular files in canonical path order. Discard the accumulated result
/// on error: final validation (including the required Dockerfile) may still fail.
pub(crate) fn visit_build_files(
    zip_bytes: &[u8],
    context_subdir: Option<&str>,
    visit: impl FnMut(&str, u32, u64, &mut dyn Read) -> Result<(), String>,
) -> Result<(), String> {
    visit_files(zip_bytes, context_subdir, true, visit)
}

/// Validate a complete organizer package, whose Dockerfile may live in src/.
/// This shares every ZIP safety check with build contexts without requiring a
/// Dockerfile at the package root. It does not authorize a package for building.
pub(crate) fn visit_package_files(
    zip_bytes: &[u8],
    visit: impl FnMut(&str, u32, u64, &mut dyn Read) -> Result<(), String>,
) -> Result<(), String> {
    visit_files(zip_bytes, None, false, visit)
}

fn visit_files(
    zip_bytes: &[u8],
    context_subdir: Option<&str>,
    require_dockerfile: bool,
    mut visit: impl FnMut(&str, u32, u64, &mut dyn Read) -> Result<(), String>,
) -> Result<(), String> {
    if zip_bytes.len() > super::MAX_BUILD_ARCHIVE_BLOB_BYTES {
        return Err("compressed archive is too large".to_string());
    }
    let context_components = context_subdir
        .filter(|value| *value != ".")
        .map(|value| {
            if value.is_empty() || value.trim() != value || value.contains('\\') {
                return Err("build context subdirectory is invalid".to_string());
            }
            let components: Vec<_> = std::path::Path::new(value)
                .components()
                .map(|component| match component {
                    std::path::Component::Normal(component) => component
                        .to_str()
                        .ok_or_else(|| "build context subdirectory is not UTF-8".to_string()),
                    _ => Err("build context subdirectory is invalid".to_string()),
                })
                .collect::<Result<_, _>>()?;
            if components.is_empty() || components.join("/") != value {
                return Err("build context subdirectory is not canonical".to_string());
            }
            Ok(components)
        })
        .transpose()?;
    let mut archive = zip::ZipArchive::new(Cursor::new(zip_bytes))
        .map_err(|error| format!("invalid ZIP: {error}"))?;
    if archive.len() > MAX_ENTRIES {
        return Err("too many entries".to_string());
    }
    archive
        .validate_header_consistency()
        .map_err(|error| format!("inconsistent ZIP headers: {error}"))?;

    let mut total = 0u64;
    let mut directories_by_path = std::collections::BTreeMap::new();
    let mut has_dockerfile = false;
    // ZIP entry order is exporter metadata. Feed Docker the same bytes for
    // the same paths, modes and contents, regardless of how a team packed them.
    let mut order = archive
        .file_names()
        .enumerate()
        .map(|(index, name)| name.map(|name| (name.into_owned(), index)))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| format!("invalid ZIP entry name: {error}"))?;
    order.sort_unstable();
    for (raw_name, index) in order {
        let mut entry = archive
            .by_index(index)
            .map_err(|error| format!("ZIP read error: {error}"))?;
        if raw_name.contains('\\') {
            return Err("entry path contains a backslash".to_string());
        }
        let is_directory = entry.is_dir();
        let path = entry
            .enclosed_name()
            .ok_or_else(|| "entry path escapes the build context".to_string())?;
        let mut components = Vec::new();
        for component in path.components() {
            let std::path::Component::Normal(component) = component else {
                return Err("entry path is not canonical".to_string());
            };
            components.push(
                component
                    .to_str()
                    .ok_or_else(|| "entry path is not valid UTF-8".to_string())?,
            );
        }
        if components.is_empty() || components.len() > MAX_PATH_COMPONENTS {
            return Err("entry path is empty or too deep".to_string());
        }
        let source_name = components.join("/");
        let canonical_name = if is_directory {
            format!("{source_name}/")
        } else {
            source_name.clone()
        };
        if raw_name != canonical_name {
            return Err("entry path is not canonical".to_string());
        }
        if directories_by_path
            .insert(source_name, is_directory)
            .is_some()
        {
            return Err("duplicate entry path".to_string());
        }
        // A regular file sorts before any of its descendants. Without this
        // check the context could not represent a single filesystem tree.
        if raw_name
            .match_indices('/')
            .filter(|(end, _)| *end + 1 < raw_name.len())
            .any(|(end, _)| directories_by_path.get(&raw_name[..end]) == Some(&false))
        {
            return Err("archive uses a file as a parent directory".to_string());
        }
        let unix_mode = entry.unix_mode();
        if unix_mode.is_some_and(|mode| mode & 0o170000 == 0o120000) {
            return Err("archive contains a symbolic link".to_string());
        }
        if is_directory {
            continue;
        }
        if entry.size() > MAX_FILE_BYTES {
            return Err("entry is too large".to_string());
        }
        let compressed = entry.compressed_size().max(1);
        if entry.size() > compressed.saturating_mul(MAX_COMPRESSION_RATIO) {
            return Err("entry compression ratio is too high".to_string());
        }
        let output_components = if let Some(prefix) = context_components.as_ref() {
            if !components.starts_with(prefix) || components.len() <= prefix.len() {
                continue;
            }
            &components[prefix.len()..]
        } else {
            &components[..]
        };
        let name = output_components.join("/");
        has_dockerfile |= name == "Dockerfile";
        let size = entry.size();
        if size > MAX_TOTAL_BYTES - total {
            return Err("archive expands beyond the size limit".to_string());
        }
        total += size;
        let mode = if unix_mode.unwrap_or_default() & 0o111 != 0 {
            0o755
        } else {
            0o644
        };
        split_ustar_path(&name)?;
        let mut body = entry.by_ref().take(size);
        visit(&name, mode, size, &mut body)?;
        // Read through EOF so size and CRC are verified even for empty members.
        if body.limit() != 0
            || entry
                .read(&mut [0u8; 1])
                .map_err(|e| format!("ZIP read error: {e}"))?
                != 0
        {
            return Err("entry size does not match ZIP metadata".into());
        }
    }
    if require_dockerfile && !has_dockerfile {
        return Err("selected build context is missing Dockerfile".to_string());
    }
    Ok(())
}

fn write_tar_entry(
    out: &mut dyn Write,
    name: &str,
    mode: u32,
    size: u64,
    data: &mut dyn Read,
) -> Result<(), String> {
    let mut header = [0u8; 512];
    let put = |header: &mut [u8; 512], offset: usize, value: &str| {
        let bytes = value.as_bytes();
        header[offset..offset + bytes.len()].copy_from_slice(bytes);
    };

    let (name_field, prefix_field) = split_ustar_path(name)?;
    header[..name_field.len()].copy_from_slice(name_field);
    if let Some(prefix) = prefix_field {
        header[345..345 + prefix.len()].copy_from_slice(prefix);
    }
    put(&mut header, 100, &format!("{mode:07o}\0"));
    put(&mut header, 108, "0000000\0");
    put(&mut header, 116, "0000000\0");
    put(&mut header, 124, &format!("{size:011o}\0"));
    put(&mut header, 136, "00000000000\0");
    header[156] = b'0';
    put(&mut header, 257, "ustar\0");
    put(&mut header, 263, "00");
    header[148..156].fill(b' ');
    let checksum: u32 = header.iter().map(|&byte| byte as u32).sum();
    put(&mut header, 148, &format!("{checksum:06o}\0 "));

    out.write_all(&header).map_err(|e| e.to_string())?;
    std::io::copy(data, out).map_err(|e| format!("cannot copy ZIP entry: {e}"))?;
    let remainder = size as usize % 512;
    if remainder != 0 {
        out.write_all(&[0; 512][..512 - remainder])
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn split_ustar_path(name: &str) -> Result<(&[u8], Option<&[u8]>), String> {
    let bytes = name.as_bytes();
    if bytes.is_empty() {
        return Err("empty tar entry path".to_string());
    }
    if bytes.len() <= 100 {
        return Ok((bytes, None));
    }
    let split = bytes
        .iter()
        .enumerate()
        .filter(|(index, byte)| {
            **byte == b'/'
                && *index > 0
                && *index <= 155
                && bytes.len().saturating_sub(*index + 1) <= 100
                && *index + 1 < bytes.len()
        })
        .map(|(index, _)| index)
        .next_back()
        .ok_or_else(|| "entry path cannot be represented in ustar".to_string())?;
    Ok((&bytes[split + 1..], Some(&bytes[..split])))
}
