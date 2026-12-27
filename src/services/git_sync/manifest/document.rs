//! One document format for CLI diagnostics, checkout validation and imports.
#![deny(clippy::unwrap_used, clippy::expect_used)]

use std::path::Path;

use serde::de::{DeserializeSeed, Error, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer};
use serde_norway::Value;
use tokio::io::AsyncReadExt;

use super::{ChallengeYaml, GzEventModel};
use crate::utils::error::{AppError, AppResult};

pub(in crate::services::git_sync) const MAX_MANIFEST_BYTES: u64 = 1024 * 1024;

pub(crate) async fn read_manifest(path: &Path) -> AppResult<String> {
    let metadata = tokio::fs::symlink_metadata(path)
        .await
        .map_err(|_| AppError::bad_request("Cannot inspect YAML manifest"))?;
    if !metadata.file_type().is_file() {
        return Err(AppError::bad_request(
            "YAML manifest must be a regular file",
        ));
    }
    let too_large = || AppError::bad_request("YAML manifest exceeds the 1 MiB limit");
    if metadata.len() > MAX_MANIFEST_BYTES {
        return Err(too_large());
    }
    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    tokio::fs::File::open(path)
        .await
        .map_err(|_| AppError::bad_request("Cannot open YAML manifest"))?
        .take(MAX_MANIFEST_BYTES + 1)
        .read_to_end(&mut bytes)
        .await
        .map_err(|_| AppError::bad_request("Cannot read YAML manifest"))?;
    if bytes.len() as u64 > MAX_MANIFEST_BYTES {
        return Err(too_large());
    }
    String::from_utf8(bytes).map_err(|_| AppError::bad_request("YAML manifest must be UTF-8"))
}

// Charge expanded values while reading, before a repeated YAML alias can
// allocate a large tree. Keep YAML scalar types so a boolean or number cannot
// silently become a flag, a file path or a title.
struct Document {
    remaining: usize,
}

impl Document {
    fn charge<E: Error>(&mut self, size: usize) -> Result<(), E> {
        self.remaining = self
            .remaining
            .checked_sub(size)
            .ok_or_else(|| E::custom("expanded YAML exceeds the manifest budget"))?;
        Ok(())
    }
}

impl<'de> DeserializeSeed<'de> for &mut Document {
    type Value = Value;

    fn deserialize<D: Deserializer<'de>>(self, input: D) -> Result<Value, D::Error> {
        self.charge(std::mem::size_of::<Value>())?;
        input.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for &mut Document {
    type Value = Value;

    fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("an untagged YAML manifest value")
    }

    fn visit_str<E: Error>(self, text: &str) -> Result<Value, E> {
        self.charge(text.len())?;
        Ok(Value::String(text.to_owned()))
    }

    fn visit_unit<E: Error>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }

    fn visit_bool<E: Error>(self, value: bool) -> Result<Value, E> {
        Ok(Value::Bool(value))
    }

    fn visit_i64<E: Error>(self, value: i64) -> Result<Value, E> {
        Ok(Value::Number(value.into()))
    }

    fn visit_u64<E: Error>(self, value: u64) -> Result<Value, E> {
        Ok(Value::Number(value.into()))
    }

    fn visit_f64<E: Error>(self, value: f64) -> Result<Value, E> {
        if !value.is_finite() {
            return Err(E::custom("manifest numbers must be finite"));
        }
        Ok(Value::Number(value.into()))
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut input: A) -> Result<Value, A::Error> {
        let mut values = Vec::new();
        while let Some(value) = input.next_element_seed(&mut *self)? {
            values.push(value);
        }
        Ok(Value::Sequence(values))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut input: A) -> Result<Value, A::Error> {
        let mut fields = serde_norway::Mapping::new();
        while let Some(key) = input.next_key_seed(&mut *self)? {
            let Some(name) = key.as_str() else {
                return Err(A::Error::custom("manifest keys must be strings"));
            };
            if fields.contains_key(&key) {
                return Err(A::Error::custom(format!("duplicate field {name}")));
            }
            let value = input.next_value_seed(&mut *self)?;
            if value.is_null() && !matches!(name, "runtimeProfile" | "scoreCurve" | "ScoreCurve") {
                return Err(A::Error::custom(format!(
                    "omit {name} instead of setting it to null"
                )));
            }
            fields.insert(key, value);
        }
        Ok(Value::Mapping(fields))
    }
}

fn mapping<'de, D: Deserializer<'de>>(input: D) -> Result<Value, D::Error> {
    // Leave room for the typed nodes in addition to the file's text.
    let value = Document {
        remaining: 2 * MAX_MANIFEST_BYTES as usize,
    }
    .deserialize(input)?;
    if !matches!(value, Value::Mapping(_)) {
        return Err(D::Error::custom("expected a YAML mapping"));
    }
    Ok(value)
}

impl<'de> Deserialize<'de> for GzEventModel {
    fn deserialize<D: Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
        Self::deserialize(mapping(input)?).map_err(D::Error::custom)
    }
}

/// A diagnostic pass can report misspelled keys alongside invalid scoring.
/// Only the strict Deserialize implementation yields an importable model.
pub(in crate::services::git_sync) struct ChallengeDiagnostics {
    pub(in crate::services::git_sync) model: ChallengeYaml,
    pub(in crate::services::git_sync) unknown: Vec<String>,
}

impl<'de> Deserialize<'de> for ChallengeDiagnostics {
    fn deserialize<D: Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
        let mut unknown = Vec::new();
        let model = ChallengeYaml::deserialize(serde_ignored::Deserializer::new(
            mapping(input)?,
            &mut |field: serde_ignored::Path<'_>| unknown.push(field.to_string()),
        ))
        .map_err(D::Error::custom)?;
        Ok(Self { model, unknown })
    }
}

impl<'de> Deserialize<'de> for ChallengeYaml {
    fn deserialize<D: Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
        let fields = ChallengeDiagnostics::deserialize(input)?;
        if let Some(key) = fields.unknown.first() {
            return Err(D::Error::custom(format!(
                "unknown challenge manifest field: {key}"
            )));
        }
        Ok(fields.model)
    }
}
