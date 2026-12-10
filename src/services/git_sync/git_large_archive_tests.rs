use super::*;
use crate::services::git_sync::limits::measure_tree;

const ARCHIVE_BYTES: usize = 50 * 1024 * 1024;

async fn replace_zip(path: PathBuf) {
    tokio::task::spawn_blocking(move || {
        use std::io::{Read, Write};
        let mut random = std::fs::File::open("/dev/urandom").unwrap();
        let mut zip = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
        zip.start_file(
            "random.bin",
            zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored),
        )
        .unwrap();
        let mut chunk = vec![0u8; 1024 * 1024];
        for _ in 0..ARCHIVE_BYTES / chunk.len() {
            random.read_exact(&mut chunk).unwrap();
            zip.write_all(&chunk).unwrap();
        }
        zip.finish().unwrap();
    })
    .await
    .unwrap();
}

#[tokio::test]
#[ignore = "100 real 50 MiB archive replacements; disk/CPU integration gate"]
async fn one_hundred_large_zip_updates_remain_bounded() {
    let f = Fixture::new().await;
    git(&f.source, &["config", "core.compression", "0"]).await;
    let baseline = f.root.path().join("persistent-fetch-baseline");
    let source_url = format!("file://{}", f.source.display());
    git(
        f.root.path(),
        &[
            "clone",
            "--depth",
            "1",
            "--single-branch",
            "--no-tags",
            &source_url,
            baseline.to_str().unwrap(),
        ],
    )
    .await;
    git(&baseline, &["config", "gc.auto", "0"]).await;
    let limits = f.config.limits.unwrap();
    let unlimited = CheckoutLimits {
        content: u64::MAX,
        file: u64::MAX,
        metadata: u64::MAX,
    };
    let mut before_exceeded_at = None;
    let mut before_peak = 0;
    let mut fresh_first = 0;
    let mut after_peak = 0;
    let mut records = Vec::new();
    let mut obsolete_blob = String::new();
    for generation in 1..=100 {
        replace_zip(f.source.join("challenge.zip")).await;
        f.commit(&format!("archive generation {generation}")).await;
        if generation == 1 {
            obsolete_blob = git(&f.source, &["rev-parse", "HEAD:challenge.zip"]).await;
        }
        if before_exceeded_at.is_none() {
            git(
                &baseline,
                &["fetch", "--depth", "1", "--no-tags", "origin", "main"],
            )
            .await;
            git(&baseline, &["reset", "--hard", "FETCH_HEAD"]).await;
            git(&baseline, &["clean", "-fdx"]).await;
            before_peak = measure_tree(&baseline, unlimited).await.unwrap().metadata;
            if before_peak > limits.metadata {
                before_exceeded_at = Some(generation);
            }
        }
        f.sync(Some("main")).await.unwrap();
        let usage = measure_tree(&f.live, limits).await.unwrap();
        if generation == 1 {
            fresh_first = usage.metadata;
        }
        assert!(
            usage.metadata < fresh_first + 2 * 1024 * 1024,
            "generation {generation}: {} bytes vs fresh {fresh_first}",
            usage.metadata
        );
        assert!(usage.content >= ARCHIVE_BYTES as u64);
        after_peak = after_peak.max(usage.metadata);
        records.push(serde_json::json!({"generation":generation,"gitBytes":usage.metadata,"contentBytes":usage.content}));
        if generation % 10 == 0 {
            eprintln!(
                "large ZIP generation {generation}: Git {} bytes",
                usage.metadata
            );
        }
    }
    assert!(
        before_exceeded_at.is_some(),
        "persistent fetch baseline must reproduce accumulation"
    );
    // Force-push disconnected history and switch refs; old archive objects must
    // not survive in the newly published checkout.
    git(&f.source, &["checkout", "--orphan", "replacement"]).await;
    replace_zip(f.source.join("challenge.zip")).await;
    f.commit("disconnected replacement").await;
    git(&f.source, &["branch", "--force", "main", "HEAD"]).await;
    f.sync(Some("refs/heads/main")).await.unwrap();
    f.sync(Some("replacement")).await.unwrap();
    let output = tokio::process::Command::new("git")
        .current_dir(&f.live)
        .args(["cat-file", "-e", &obsolete_blob])
        .output()
        .await
        .unwrap();
    assert!(
        !output.status.success(),
        "obsolete archive must not survive publication"
    );
    let final_usage = measure_tree(&f.live, limits).await.unwrap();
    assert!(final_usage.metadata < fresh_first + 2 * 1024 * 1024);
    let evidence = serde_json::json!({"archivePayloadBytes":ARCHIVE_BYTES,"successiveSyncs":100,"gitLimitBytes":limits.metadata,"persistentFetchExceededAt":before_exceeded_at,"persistentFetchGitBytes":before_peak,"freshCloneGitBytes":fresh_first,"stagedPeakGitBytes":after_peak,"forcePushAndRefSwitchGitBytes":final_usage.metadata,"generations":records});
    let evidence_path = std::env::var_os("RSCTF_REPO_SYNC_EVIDENCE")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("rsctf-repository-disk-evidence.json"));
    std::fs::write(
        &evidence_path,
        serde_json::to_vec_pretty(&evidence).unwrap(),
    )
    .unwrap();
    eprintln!("disk evidence: {}", evidence_path.display());
    f.settled().await;
}
