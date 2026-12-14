#![allow(clippy::unwrap_used, clippy::expect_used)]
use super::{
    archive,
    limits::{Limits, MIB},
    oci::Budget,
    spool::Spool,
    Failure,
};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};

#[tokio::test]
async fn streamed_image_limits_reject_overflow_and_transport_failures_without_files() {
    let dir = std::env::temp_dir().join(format!("rsctf-image-test-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir(&dir).unwrap();
    for (chunks, expected) in [
        (
            vec![
                Ok(bytes::Bytes::from_static(b"1234")),
                Ok(bytes::Bytes::from_static(b"5")),
            ],
            Failure::BaseTooLarge,
        ),
        (
            vec![Ok(bytes::Bytes::from_static(b"1234")), Err(())],
            Failure::Image,
        ),
    ] {
        let failure = super::runner::bounded(
            futures::stream::iter(chunks),
            &dir,
            4,
            Failure::BaseTooLarge,
        )
        .await
        .err()
        .unwrap();
        assert_eq!(failure.code(), expected.code());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
    }
    let stream = futures::stream::iter([Ok::<_, ()>(bytes::Bytes::from_static(b"1234"))]);
    let exact = super::runner::bounded(stream, &dir, 4, Failure::BaseTooLarge)
        .await
        .unwrap();
    assert_eq!(exact.bytes(), b"1234");
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
    std::fs::remove_dir(&dir).unwrap();
    let configured: Limits =
        serde_json::from_str(r#"{"baseArchiveMiB":512,"outputArchiveMiB":512}"#).unwrap();
    assert_eq!(configured.base_archive_mib, 512);
    assert_eq!(configured.output_archive_mib, 512);
    configured.validate().unwrap();
}

pub(super) async fn database_image_limits(pool: &sqlx::PgPool) {
    // Exercise both the widened integer and the final chunk at the 2 GiB boundary.
    let mut tx = pool.begin().await.unwrap();
    sqlx::query(r#"UPDATE "AdPatchCandidates" SET archive_bytes=$1 WHERE service_id=20"#)
        .bind(super::limits::MAX_ARCHIVE_BYTES as i64)
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query(
        r#"INSERT INTO "AdPatchCandidateChunks"(service_id,part,payload) VALUES(20,2047,$1)"#,
    )
    .bind(b"last".as_slice())
    .execute(&mut *tx)
    .await
    .unwrap();
    let size: i64 =
        sqlx::query_scalar(r#"SELECT archive_bytes FROM "AdPatchCandidates" WHERE service_id=20"#)
            .fetch_one(&mut *tx)
            .await
            .unwrap();
    assert_eq!(size, super::limits::MAX_ARCHIVE_BYTES as i64);
    tx.rollback().await.unwrap();
    for value in [0, super::limits::MAX_ARCHIVE_BYTES as i64 + 1] {
        assert!(sqlx::query(
            r#"UPDATE "AdPatchCandidates" SET archive_bytes=$1 WHERE service_id=20"#
        )
        .bind(value)
        .execute(pool)
        .await
        .is_err());
    }
    for part in [-1, 2048] {
        assert!(sqlx::query(
            r#"INSERT INTO "AdPatchCandidateChunks"(service_id,part,payload) VALUES(20,$1,$2)"#
        )
        .bind(part)
        .bind(b"outside".as_slice())
        .execute(pool)
        .await
        .is_err());
    }
}

#[test]
fn build_budgets_cover_large_bases_and_reject_inconsistent_or_unbounded_limits() {
    let limits = Limits::default();
    let resources = limits.resources(1300 * MIB, 1300 * MIB, 16 * MIB).unwrap();
    assert_eq!(resources.work, 8192 * MIB);
    assert_eq!(resources.memory, 10240 * MIB);
    let larger = Limits {
        work_storage_mib: 12288,
        memory_mib: 14336,
        ..limits
    }
    .resources(1300 * MIB, 1300 * MIB, 16 * MIB)
    .unwrap();
    assert_eq!(larger.work, 12288 * MIB);
    assert_eq!(larger.memory, 14336 * MIB);
    assert!(limits.resources(u64::MAX, u64::MAX, 1).is_err());
    assert!(Limits {
        output_archive_mib: 2049,
        ..limits
    }
    .validate()
    .is_err());
    assert!(Limits {
        work_storage_mib: 10240,
        memory_mib: 10240,
        ..limits
    }
    .validate()
    .is_err());
    assert!(Limits {
        work_storage_mib: 1536,
        ..limits
    }
    .resources(1300 * MIB, 1300 * MIB, 1)
    .is_err());
    assert!(serde_json::from_str::<Limits>(r#"{"unexpectedLimit":1}"#).is_err());
    assert_ne!(Failure::Base.code(), Failure::BaseTooLarge.code());
}

#[test]
fn private_spools_bound_writes_and_unlink_before_receiving_image_data() {
    let mut spool = Spool::new_in(&std::env::temp_dir(), 8).unwrap();
    spool.write_all(b"12345678").unwrap();
    assert_eq!(
        spool.write(b"9").unwrap_err().kind(),
        std::io::ErrorKind::FileTooLarge
    );
    assert_eq!(spool.len, 8);
    use std::os::unix::fs::MetadataExt;
    assert_eq!(spool.file.metadata().unwrap().nlink(), 0);
    assert_eq!(spool.file.metadata().unwrap().mode() & 0o777, 0o600);
    assert_eq!(spool.bytes(), b"12345678");
}

#[test]
#[ignore = "requires 5 GiB disposable disk space for the large-image regression"]
fn large_approved_image_streams_through_verification_and_import() {
    // Same scale as the reported 1.27 GB base. No archive-sized Vec allocation.
    let payload = 1300 * MIB;
    let mut hasher = Sha256::new();
    let zeros = [0; 65536];
    for _ in 0..payload / zeros.len() as u64 {
        hasher.update(zeros);
    }
    let layer_id = format!("sha256:{}", hex::encode(hasher.finalize()));
    let config = serde_json::to_vec(&serde_json::json!({"os":"linux","architecture":"amd64","config":{},"rootfs":{"type":"layers","diff_ids":[layer_id]}})).unwrap();
    let id = archive::digest(&config);
    let budget = Budget {
        archive: 2048 * MIB,
        expanded: 2048 * MIB,
        oversized: Failure::BaseTooLarge,
    };
    let mut saved =
        tar::Builder::new(Spool::new_in(&std::env::temp_dir(), budget.archive).unwrap());
    archive::append(&mut saved, "config.json", &config, 0o600).unwrap();
    let mut header = tar::Header::new_gnu();
    header.set_size(payload);
    header.set_mode(0o600);
    header.set_cksum();
    saved
        .append_data(&mut header, "layer.tar", std::io::repeat(0).take(payload))
        .unwrap();
    archive::append(
        &mut saved,
        "manifest.json",
        br#"[{"Config":"config.json","Layers":["layer.tar"]}]"#,
        0o600,
    )
    .unwrap();
    saved.finish().unwrap();
    let image = archive::base_layout(saved.into_inner().unwrap(), &id, budget).unwrap();
    assert_eq!(image.expanded, payload);
    assert!(image.archive.len > 256 * MIB);
    let mut tiny = budget;
    tiny.archive = 256 * MIB;
    assert!(matches!(
        archive::for_import(&image, "rsctf-patch/test:too-big", tiny),
        Err(Failure::BaseTooLarge)
    ));
    let imported = archive::for_import(&image, "rsctf-patch/test:large", budget).unwrap();
    let expected_manifest = image.manifest.clone();
    drop(image);
    let verified = archive::verify(imported, budget).unwrap();
    assert_eq!(verified.config, id);
    assert_eq!(verified.manifest, expected_manifest);
    assert_eq!(verified.expanded, payload);
}

fn candidate_image(settings: serde_json::Value) -> Spool {
    let raw = vec![0; 2 * 1024 * 1024];
    let mut gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    gzip.write_all(&raw).unwrap();
    let compressed = gzip.finish().unwrap();
    let config=serde_json::to_vec(&serde_json::json!({"os":"linux","architecture":"amd64","config":settings,"rootfs":{"type":"layers","diff_ids":[archive::digest(&raw)]}})).unwrap();
    let descriptor = |bytes: &[u8], media: &str| serde_json::json!({"digest":archive::digest(bytes),"size":bytes.len(),"mediaType":media});
    let manifest=serde_json::to_vec(&serde_json::json!({"schemaVersion":2,"mediaType":"application/vnd.oci.image.manifest.v1+json","config":descriptor(&config,"application/vnd.oci.image.config.v1+json"),"layers":[descriptor(&compressed,"application/vnd.oci.image.layer.v1.tar+gzip")]})).unwrap();
    let index=serde_json::to_vec(&serde_json::json!({"schemaVersion":2,"manifests":[descriptor(&manifest,"application/vnd.oci.image.manifest.v1+json")]})).unwrap();
    let mut tar = tar::Builder::new(Vec::new());
    archive::append(
        &mut tar,
        "oci-layout",
        br#"{"imageLayoutVersion":"1.0.0"}"#,
        0o600,
    )
    .unwrap();
    archive::append(&mut tar, "index.json", &index, 0o600).unwrap();
    for bytes in [&config, &compressed, &manifest] {
        archive::append(
            &mut tar,
            &format!("blobs/sha256/{}", &archive::digest(bytes)[7..]),
            bytes,
            0o600,
        )
        .unwrap();
    }
    tar.finish().unwrap();
    Spool::from_bytes(&tar.into_inner().unwrap())
}

#[test]
fn stateless_candidate_rejects_declared_volumes_even_with_valid_oci_digests() {
    let verify = |settings| {
        archive::verify(
            candidate_image(settings),
            Budget {
                archive: 16 * MIB,
                expanded: 16 * MIB,
                oversized: Failure::OutputTooLarge,
            },
        )
    };
    assert!(verify(serde_json::json!({"Volumes": {}})).is_ok());
    assert!(matches!(
        verify(serde_json::json!({"Volumes": {"/data": {}}})),
        Err(Failure::PersistentVolumes)
    ));
}

#[test]
fn compressed_layers_cannot_bypass_the_expanded_image_budget() {
    let archive = candidate_image(serde_json::json!({}));
    assert!(matches!(
        super::archive::verify(
            archive,
            Budget {
                archive: 16 * MIB,
                expanded: MIB,
                oversized: Failure::OutputTooLarge
            }
        ),
        Err(Failure::OutputTooLarge)
    ));
}
