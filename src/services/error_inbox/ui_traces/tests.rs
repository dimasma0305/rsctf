#![allow(clippy::unwrap_used, clippy::expect_used)]
use super::*;
use crate::services::error_inbox::{store, Event};
use serde_json::{json, Value};

const SHA: &str = "1111111111111111111111111111111111111111";
const ASSET: &str = "abcdabcdabcdabcdabcdabcdabcdabcd";

fn manifest() -> Value {
    json!({
        "gitSha": SHA, "release":"1.2.3",
        "files":["web/src/pages/admin/games/[id]/Info.tsx","web/src/utils/Theme.ts"],
        "components":["GameInfo"],
        "assets": {
            (ASSET): [[9,2,9,0,42,12,1],[9,15,23,1,4,1,0]]
        }
    })
}

fn index(data: &Value) -> Option<Index> {
    Index::parse(&serde_json::to_vec(data).unwrap(), SHA, "1.2.3")
}

fn event() -> Event {
    let mut event = Event::new("Browser", "ReactFailure");
    event.git_sha = SHA.to_owned();
    event.release = "1.2.3".into();
    event.context.frames = serde_json::from_value(json!([
        {"line":9, "column":2, "assetId":ASSET},
        {"line":9, "column":8, "assetId":ASSET},
        {"line":9, "column":9, "assetId":ASSET},
        {"line":9, "column":15, "assetId":ASSET},
        {"line":10, "column":2, "assetId":ASSET},
        {"line":9, "column":2, "assetId":"f".repeat(32)},
        {"line":9, "column":2},
        {"line":9, "column":1, "assetId":ASSET}
    ]))
    .unwrap();
    event
}

#[test]
fn browser_locations_require_the_exact_release_asset_line_and_range() {
    let index = index(&manifest()).unwrap();
    let mut occurrence = event();
    let fingerprint = occurrence.fingerprint();
    index.resolve(&mut occurrence);
    assert_eq!(occurrence.fingerprint(), fingerprint);
    let frames = serde_json::to_value(occurrence.context.frames).unwrap();
    assert!(!frames.to_string().contains("assetId"));
    for i in [0, 1] {
        assert_eq!(
            frames[i]["source"],
            json!({"file":"web/src/pages/admin/games/[id]/Info.tsx",
                   "line":42, "column":12, "component":"GameInfo"})
        );
    }
    assert_eq!(
        frames[3]["source"],
        json!({"file":"web/src/utils/Theme.ts","line":4,"column":1})
    );
    for i in [2, 4, 5, 6, 7] {
        assert!(frames[i].get("source").is_none());
    }
    for (sha, version) in [(SHA, "1.2.2"), ("unknown", "1.2.3")] {
        let mut old = event();
        old.git_sha = sha.into();
        old.release = version.into();
        index.resolve(&mut old);
        assert!(old.context.frames.iter().all(|f| f.source.is_none()));
    }
}

#[test]
fn invalid_or_stale_indexes_disable_lookup() {
    for (field, bad) in [
        (
            "files",
            json!(["web/src/pages/../Private.tsx", "web/src/App.tsx"]),
        ),
        ("files", json!(["/host/app.tsx", "web/src/App.tsx"])),
        ("components", json!(["flag{private}"])),
        ("release", json!("1.2.4")),
        ("gitSha", json!("b".repeat(40))),
        (
            "assets",
            json!({(ASSET): [[9,2,8,0,1,1,1],[9,5,9,0,2,2,1]]}),
        ),
        ("assets", json!({(ASSET): [[9,2,8,5,1,1,1]]})),
    ] {
        let mut invalid = manifest();
        invalid[field] = bad;
        assert!(index(&invalid).is_none());
    }
}

#[tokio::test]
#[ignore = "requires RSCTF_TEST_DATABASE_URL"]
async fn resolved_ui_frames_fit_the_postgres_context_and_survive_exact_lookup() {
    let db = crate::utils::test_database::TestDatabase::new("ui_traces").await;
    sqlx::raw_sql(crate::migrations::m0393_error_inbox::UP_SQL)
        .execute(&db.pool)
        .await
        .unwrap();
    let mut data = manifest();
    let file = format!("web/src/pages/{}.tsx", "A".repeat(142));
    data["files"][0] = json!(file);
    data["components"][0] = json!("C".repeat(64));
    data["assets"][ASSET] = json!([[10000000, 1, 10000001, 0, 10000000, 10000000, 1]]);
    let mut occurrence = event();
    let id = occurrence.id;
    occurrence.context.request_id = Some(id);
    occurrence.context.frames =
        vec![
            serde_json::from_value(json!({"line":10000000, "column":10000000, "assetId":ASSET}))
                .unwrap();
            8
        ];
    index(&data).unwrap().resolve(&mut occurrence);
    store::write_batch(&db.pool, &[occurrence]).await.unwrap();
    let issue = sqlx::query_scalar(r#"SELECT issue_id FROM "ErrorOccurrences" WHERE id=$1"#)
        .bind(id)
        .fetch_one(&db.pool)
        .await
        .unwrap();
    let detail = store::detail(&db.pool, issue, Some(id)).await.unwrap();
    let frames = &detail.occurrences[0].context["frames"];
    assert_eq!(frames[7]["source"]["file"], file);
    assert!(!frames.to_string().contains(ASSET));
    db.close().await;
}
