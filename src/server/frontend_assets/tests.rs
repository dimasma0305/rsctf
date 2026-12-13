use super::*;
use axum::{
    body::{to_bytes, Body},
    routing::get,
    Router,
};
use tower::ServiceExt;

const LIMITS: Limits = Limits {
    grace: Duration::from_secs(86400),
    releases: 2,
    bytes: 1024,
};

fn dir() -> PathBuf {
    let path = std::env::temp_dir().join(format!("frontend-{}", uuid::Uuid::new_v4()));
    fs::create_dir(&path).unwrap();
    path
}

fn source(path: &Path, name: &str, payload: &str) -> PathBuf {
    let source = path.join(payload);
    fs::create_dir(&source).unwrap();
    fs::write(source.join(name), payload).unwrap();
    fs::write(source.join("private.map"), "do not publish").unwrap();
    source
}

fn replica(root: &Path, source: &Path, html: &'static str) -> Router {
    let cache = publish(root, source, LIMITS).unwrap();
    Router::new()
        .route("/", get(move || async move { html }))
        .route("/static/{file}", get(serve))
        .layer(Extension(Retention(Arc::new(cache))))
}

async fn read(app: &Router, path: &str, expected: &str) {
    let response = app
        .clone()
        .oneshot(Request::builder().uri(path).body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    if path != "/" {
        assert_eq!(
            response.headers()[header::CACHE_CONTROL],
            "public, max-age=31536000, immutable"
        );
    }
    assert_eq!(
        to_bytes(response.into_body(), 1024).await.unwrap(),
        expected.as_bytes()
    );
}

#[tokio::test]
async fn rolling_replicas_serve_both_generations_and_only_current_html() {
    let path = dir();
    let root = path.join("cache");
    let a = source(&path, "aaaaaaaa.js", "old");
    let b = source(&path, "index.bbbbbbbb.js", "new");
    fs::write(a.join("en-US.09d2d37e.json"), r#"{"title":"Old"}"#).unwrap();
    fs::write(b.join("en-US.1234abcd.json"), r#"{"title":"New"}"#).unwrap();
    for source in [&a, &b] {
        fs::write(source.join("id-ID.cfa42deb.json"), r#"{"title":"Judul"}"#).unwrap();
        fs::write(source.join("settings.json"), "private").unwrap();
    }
    let a1 = replica(&root, &a, "/static/aaaaaaaa.js");
    let a2 = replica(&root, &a, "/static/aaaaaaaa.js");
    read(&a1, "/", "/static/aaaaaaaa.js").await;
    read(&a1, "/static/en-US.09d2d37e.json", r#"{"title":"Old"}"#).await;
    drop(a1);
    let b1 = replica(&root, &b, "/static/index.bbbbbbbb.js");
    read(&a2, "/static/index.bbbbbbbb.js", "new").await;
    read(&a2, "/static/en-US.1234abcd.json", r#"{"title":"New"}"#).await;
    read(&b1, "/static/aaaaaaaa.js?cache=1", "old").await;
    drop(a2);
    fs::remove_dir_all(a).unwrap();
    let b2 = replica(&root, &b, "/static/index.bbbbbbbb.js");
    for app in [&b1, &b2] {
        read(app, "/", "/static/index.bbbbbbbb.js").await;
        read(app, "/static/aaaaaaaa.js", "old").await;
        read(app, "/static/index.bbbbbbbb.js", "new").await;
        read(app, "/static/en-US.09d2d37e.json", r#"{"title":"Old"}"#).await;
        read(app, "/static/en-US.1234abcd.json", r#"{"title":"New"}"#).await;
        read(app, "/static/id-ID.cfa42deb.json", r#"{"title":"Judul"}"#).await;
    }
    let active = publish(
        &root,
        &b,
        Limits {
            grace: Duration::ZERO,
            ..LIMITS
        },
    )
    .unwrap();
    active.sweep().unwrap();
    assert!(active.previous("aaaaaaaa.js").unwrap().is_none());
    read(&b2, "/static/index.bbbbbbbb.js", "new").await;
    for name in [
        "aaaaaaaa.js",
        "en-US.09d2d37e.json",
        "settings.json",
        "en-US.nothashz.json",
        "private.map",
        "%2e%2e%2fprivate",
        "unknown.js",
    ] {
        let response = b1
            .clone()
            .oneshot(
                Request::builder()
                    .uri(format!("/static/{name}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        assert!(!response.headers().contains_key(header::CACHE_CONTROL));
    }
    drop((active, b1, b2));
    fs::remove_dir_all(path).unwrap();
}

#[test]
fn grace_never_displaces_live_replicas_and_budget_is_enforced_before_publication() {
    let path = dir();
    let root = path.join("cache");
    let a = source(&path, "aaaaaaaa.css", "old");
    let b = source(&path, "bbbbbbbb.woff2", "now");
    let c = source(&path, "worker-cccccccc.js", "future");
    let a1 = publish(&root, &a, LIMITS).unwrap();
    let a2 = publish(&root, &a, LIMITS).unwrap();
    let active = publish(&root, &b, LIMITS).unwrap();
    drop(a1);
    assert!(publish(&root, &c, LIMITS).is_err());
    drop(a2);
    assert!(publish(&root, &c, Limits { bytes: 8, ..LIMITS }).is_err());
    assert!(active.previous("aaaaaaaa.css").unwrap().is_some());
    let next = publish(&root, &c, LIMITS).unwrap();
    assert!(next.previous("aaaaaaaa.css").unwrap().is_none());
    assert!(next.previous("bbbbbbbb.woff2").unwrap().is_some());
    let stray = root.join(format!("release-{}", "d".repeat(64)));
    fs::create_dir(&stray).unwrap();
    fs::write(stray.join("keep"), "foreign").unwrap();
    assert!(active.sweep().is_err());
    assert_eq!(fs::read(stray.join("keep")).unwrap(), b"foreign");
    #[cfg(unix)]
    {
        fs::remove_dir_all(&stray).unwrap();
        std::os::unix::fs::symlink(&c, &stray).unwrap();
        assert!(active.sweep().is_err());
        assert!(c.join("worker-cccccccc.js").is_file());
        let foreign = path.join("external");
        fs::remove_file(root.join(".publish.lock")).unwrap();
        std::os::unix::fs::symlink(&foreign, root.join(".publish.lock")).unwrap();
        assert!(fence(&root).is_err());
        assert!(!foreign.exists());
    }
    drop((next, active));
    fs::remove_dir_all(path).unwrap();
}
