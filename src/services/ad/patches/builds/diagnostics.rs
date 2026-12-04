//! Strictly typed capsule counters; raw compiler output is never logged.

#[derive(Debug, PartialEq)]
struct Usage<'a> {
    stage: &'a str,
    area: &'a str,
    unit: &'a str,
    used: u64,
    available: u64,
}

fn parse(line: &str) -> Option<Usage<'_>> {
    let mut fields = line.split_ascii_whitespace();
    if fields.next()? != "RSCTF_PATCH_USAGE" {
        return None;
    }
    let stage = fields.next()?;
    let area = fields.next()?;
    let unit = fields.next()?;
    if !matches!(
        stage,
        "prepare_source" | "prepare_base" | "bootstrap" | "build_or_export" | "output"
    ) || !matches!(area, "work" | "tmp")
        || !matches!(unit, "kib" | "inodes")
    {
        return None;
    }
    let used = fields.next()?.parse().ok()?;
    let available = fields.next()?.parse().ok()?;
    if fields.next().is_some() {
        return None;
    }
    Some(Usage {
        stage,
        area,
        unit,
        used,
        available,
    })
}

pub(super) fn record(attempt: uuid::Uuid, output: &[u8]) {
    let Ok(output) = std::str::from_utf8(output) else {
        return;
    };
    for usage in output.lines().filter_map(parse).take(4) {
        tracing::warn!(
            %attempt,
            stage = usage.stage,
            area = usage.area,
            unit = usage.unit,
            used = usage.used,
            available = usage.available,
            "ZIP patch build filesystem usage at failure"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_only_fixed_stages_and_numeric_filesystem_counters() {
        assert_eq!(
            parse("RSCTF_PATCH_USAGE build_or_export work kib 8192 0"),
            Some(Usage {
                stage: "build_or_export",
                area: "work",
                unit: "kib",
                used: 8192,
                available: 0,
            })
        );
        assert!(parse("RSCTF_PATCH_USAGE prepare_base tmp inodes 8 100").is_some());
        for line in [
            "private compiler output",
            "RSCTF_PATCH_USAGE /private/source work kib 1 0",
            "RSCTF_PATCH_USAGE output /host/path kib 1 0",
            "RSCTF_PATCH_USAGE output work private-value 1 0",
            "RSCTF_PATCH_USAGE output work kib secret 0",
            "RSCTF_PATCH_USAGE output work kib -1 0",
            "RSCTF_PATCH_USAGE output work kib 18446744073709551616 0",
            "RSCTF_PATCH_USAGE output work kib 1 0 private compiler output",
            "RSCTF_PATCH_USAGE output work kib 1",
        ] {
            assert_eq!(parse(line), None);
        }
    }
}
