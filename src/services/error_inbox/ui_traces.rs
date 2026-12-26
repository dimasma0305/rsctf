//! Resolve a bounded number of compiled positions using only this release's
//! private index. No filesystem path or diagnostic text comes from a browser.
use super::{git_sha, release, Event, Frame};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, fs, io::Read};

#[cfg(test)]
mod tests;

const MAX_BYTES: u64 = 32 * 1024 * 1024;

#[derive(Clone, Debug, Serialize)]
pub(super) struct Source {
    file: String,
    line: u32,
    column: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    component: Option<String>,
}

// See web/plugins/vite-private-ui-traces.ts. Generated line, inclusive start,
// exclusive end, file index, original line, original column, component (1-based).
#[derive(Deserialize)]
struct Segment(u32, u32, u32, usize, u32, u32, usize);

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Index {
    git_sha: String,
    release: String,
    files: Vec<String>,
    components: Vec<String>,
    assets: HashMap<String, Vec<Segment>>,
}

impl Index {
    pub(super) fn load() -> Option<Self> {
        if git_sha().len() != 40 {
            return None;
        }
        let path = crate::server::static_dir()
            .parent()?
            .join(".rsctf-ui-traces.json");
        let meta = fs::symlink_metadata(&path).ok()?;
        if !meta.is_file() || meta.len() > MAX_BYTES {
            return None;
        }
        let mut bytes = Vec::new();
        fs::File::open(path)
            .ok()?
            .take(MAX_BYTES + 1)
            .read_to_end(&mut bytes)
            .ok()?;
        Self::parse(&bytes, git_sha(), release())
    }

    fn parse(bytes: &[u8], sha: &str, version: &str) -> Option<Self> {
        if bytes.len() as u64 > MAX_BYTES || sha.len() != 40 {
            return None;
        }
        let index: Self = serde_json::from_slice(bytes).ok()?;
        // ASCII names and tight length bounds also keep eight resolved frames
        // within the existing 4096-byte PostgreSQL JSONB context limit.
        let file = Regex::new(concat!(
            r"^web/src/(?:(?:components|hooks|pages|utils)/",
            r"(?:[a-zA-Z0-9_\[\]-]+/)*[a-zA-Z0-9_\[\]-]+|App|Api|main)\.tsx?$"
        ))
        .ok()?;
        let component = Regex::new(r"^[A-Z][a-zA-Z0-9_]{0,63}$").ok()?;
        if !index.git_sha.eq_ignore_ascii_case(sha)
            || index.release != version
            || index
                .files
                .iter()
                .any(|f| f.len() > 160 || !file.is_match(f))
            || index.components.iter().any(|c| !component.is_match(c))
        {
            return None;
        }
        for ranges in index.assets.values() {
            let mut last = (0, 0);
            for &Segment(line, start, end, file, row, col, component) in ranges {
                if (line, start) < last
                    || line == 0
                    || start == 0
                    || start >= end
                    || file >= index.files.len()
                    || !(1..=10_000_000).contains(&row)
                    || !(1..=10_000_000).contains(&col)
                    || component > index.components.len()
                {
                    return None;
                }
                last = (line, end);
            }
        }
        Some(index)
    }

    fn lookup(&self, frame: &Frame) -> Option<Source> {
        let ranges = self.assets.get(frame.asset_id.as_ref()?)?;
        let end = ranges.partition_point(|s| (s.0, s.1) <= (frame.line, frame.column));
        let &Segment(line, _, limit, file, row, column, component) =
            ranges.get(end.checked_sub(1)?)?;
        if line != frame.line || frame.column >= limit {
            return None;
        }
        Some(Source {
            file: self.files.get(file)?.clone(),
            line: row,
            column,
            component: component
                .checked_sub(1)
                .and_then(|i| self.components.get(i))
                .cloned(),
        })
    }

    pub(super) fn resolve(&self, event: &mut Event) {
        if event.source != "Browser"
            || !event.git_sha.eq_ignore_ascii_case(&self.git_sha)
            || event.release != self.release
        {
            return;
        }
        for frame in &mut event.context.frames {
            frame.source = self.lookup(frame);
        }
    }
}
