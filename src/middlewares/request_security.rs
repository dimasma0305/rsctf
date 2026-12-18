//! Browser request-boundary protections for the cookie-authenticated SPA.

use axum::extract::{Request, State};
use axum::http::header::{
    AUTHORIZATION, CACHE_CONTROL, CONTENT_SECURITY_POLICY, HOST, ORIGIN, REFERER, SET_COOKIE,
};
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, Uri};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

use crate::app_state::SharedState;
use crate::middlewares::privilege_authentication::session_cookie_from_headers;
use crate::utils::error::AppError;

const CSP_VALUE: &str = "base-uri 'self'; frame-ancestors 'none'; object-src 'none'; \
    script-src 'self' https://challenges.cloudflare.com; \
    worker-src 'self' blob:; frame-src https://challenges.cloudflare.com \
    https://www.youtube.com https://www.youtube-nocookie.com";

/// Reject cross-origin browser mutations and cookie-authenticated WebSocket opens.
/// Bearer clients are not CSRF-prone because browsers do not attach their token
/// automatically, so command-line and automation clients remain origin-independent.
pub async fn csrf_middleware(State(st): State<SharedState>, req: Request, next: Next) -> Response {
    if csrf_violation(
        &req,
        st.config
            .network
            .origin(req.headers())
            .or(st.config.public_url.as_deref()),
        st.config.cookie_secure,
    ) {
        return AppError::Forbidden.into_response();
    }
    next.run(req).await
}

fn csrf_violation(req: &Request, public_url: Option<&str>, cookie_secure: bool) -> bool {
    needs_origin_check(req)
        && has_session_cookie(req.headers())
        && !same_origin(req.headers(), public_url, cookie_secure)
}

/// Add headers that are safe for both API responses and the same-origin SPA.
pub async fn security_headers(req: Request, next: Next) -> Response {
    let api_response = req.uri().path().split('/').nth(1).is_some_and(|namespace| {
        namespace.eq_ignore_ascii_case("api") || namespace.eq_ignore_ascii_case("hub")
    });
    let credentialed =
        has_session_cookie(req.headers()) || req.headers().contains_key(AUTHORIZATION);
    let mut response = next.run(req).await;
    let headers = response.headers_mut();
    // API responses are private by default. Only explicitly public anonymous
    // projections may opt into caching; a session or issued cookie overrides
    // that policy. Static assets retain their independent cache lifetime.
    let public_projection = headers.get_all(CACHE_CONTROL).iter().any(|value| {
        value.to_str().is_ok_and(|value| {
            value
                .split(',')
                .any(|directive| directive.trim().eq_ignore_ascii_case("public"))
        })
    });
    if headers.contains_key(SET_COOKIE) || (api_response && (credentialed || !public_projection)) {
        headers.insert(CACHE_CONTROL, HeaderValue::from_static("private, no-store"));
    }
    headers.insert(
        HeaderName::from_static("x-content-type-options"),
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        HeaderName::from_static("x-frame-options"),
        HeaderValue::from_static("DENY"),
    );
    headers.insert(
        HeaderName::from_static("referrer-policy"),
        HeaderValue::from_static("strict-origin-when-cross-origin"),
    );
    headers.insert(
        HeaderName::from_static("permissions-policy"),
        HeaderValue::from_static("camera=(), microphone=(), geolocation=()"),
    );
    // Append, never replace: a handler's stricter policy (for example the
    // `sandbox` on solver downloads) is enforced together with this one.
    headers.append(CONTENT_SECURITY_POLICY, HeaderValue::from_static(CSP_VALUE));
    headers.insert(
        HeaderName::from_static("strict-transport-security"),
        HeaderValue::from_static("max-age=31536000"),
    );
    response
}

fn needs_origin_check(req: &Request) -> bool {
    !matches!(
        *req.method(),
        Method::GET | Method::HEAD | Method::OPTIONS | Method::TRACE
    ) || is_websocket_upgrade(req.headers())
}

fn is_websocket_upgrade(headers: &HeaderMap) -> bool {
    headers
        .get("upgrade")
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.eq_ignore_ascii_case("websocket"))
}

fn has_session_cookie(headers: &HeaderMap) -> bool {
    session_cookie_from_headers(headers).is_some()
}

#[derive(Debug, PartialEq, Eq)]
struct NormalizedOrigin {
    scheme: String,
    authority: String,
}

pub(crate) fn same_origin(
    headers: &HeaderMap,
    public_url: Option<&str>,
    cookie_secure: bool,
) -> bool {
    let expected = match public_url {
        Some(public_url) => parse_origin(public_url),
        None => headers
            .get(HOST)
            .and_then(|value| value.to_str().ok())
            .and_then(normalize_authority)
            .map(|authority| NormalizedOrigin {
                scheme: if cookie_secure { "https" } else { "http" }.to_string(),
                authority,
            }),
    };
    let Some(expected) = expected else {
        return false;
    };

    let source = headers
        .get(ORIGIN)
        .or_else(|| headers.get(REFERER))
        .and_then(|value| value.to_str().ok());
    let Some(source) = source else {
        return false;
    };
    if source.eq_ignore_ascii_case("null") {
        return false;
    }

    parse_origin(source).is_some_and(|source| source == expected)
}

fn parse_origin(value: &str) -> Option<NormalizedOrigin> {
    let uri = value.parse::<Uri>().ok()?;
    let scheme = uri.scheme_str()?.to_ascii_lowercase();
    if !matches!(scheme.as_str(), "http" | "https") {
        return None;
    }
    let authority = normalize_authority(uri.authority()?.as_str())?;
    Some(NormalizedOrigin { scheme, authority })
}

fn normalize_authority(value: &str) -> Option<String> {
    let authority = value.trim().trim_end_matches('.').to_ascii_lowercase();
    if authority.is_empty() || authority.contains(['/', '\\', '@']) {
        return None;
    }
    Some(authority)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::header::{AUTHORIZATION, COOKIE};

    #[tokio::test]
    async fn sensitive_api_headers_override_public_caching_without_disabling_static_assets() {
        use tower::ServiceExt;
        let app = axum::Router::new()
            .route(
                "/api/account/profile",
                axum::routing::get(|| async { "private profile" }),
            )
            .route(
                "/api/posts/latest",
                axum::routing::get(|| async {
                    ([(CACHE_CONTROL, "public, max-age=60")], "public posts")
                }),
            )
            .route(
                "/assets/app.js",
                axum::routing::get(|| async {
                    (
                        [(CACHE_CONTROL, "public, max-age=31536000, immutable")],
                        "asset",
                    )
                }),
            )
            .route(
                "/callback",
                axum::routing::get(|| async {
                    (
                        [
                            (SET_COOKIE, "RSCTF_Token=fixture; HttpOnly"),
                            (CACHE_CONTROL, "public, max-age=60"),
                        ],
                        "signed in",
                    )
                }),
            )
            .layer(axum::middleware::from_fn(security_headers));
        for (path, credential, expected) in [
            ("/api/account/profile", None, "private, no-store"),
            (
                "/api/account/profile",
                Some((COOKIE, "RSCTF_Token=fixture")),
                "private, no-store",
            ),
            ("/api/posts/latest", None, "public, max-age=60"),
            (
                "/api/posts/latest",
                Some((AUTHORIZATION, "Bearer fixture")),
                "private, no-store",
            ),
            (
                "/api/posts/latest",
                Some((COOKIE, "RSCTF_Token=fixture")),
                "private, no-store",
            ),
            (
                "/assets/app.js",
                Some((COOKIE, "RSCTF_Token=fixture")),
                "public, max-age=31536000, immutable",
            ),
            ("/callback", None, "private, no-store"),
        ] {
            let mut request = Request::builder().uri(path);
            if let Some((name, value)) = credential {
                request = request.header(name, value);
            }
            let response = app
                .clone()
                .oneshot(request.body(Body::empty()).unwrap())
                .await
                .unwrap();
            assert_eq!(
                response.headers().get(CACHE_CONTROL).unwrap(),
                expected,
                "{path}"
            );
        }
    }

    fn headers(host: &str, origin: Option<&str>) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert(HOST, host.parse().unwrap());
        if let Some(origin) = origin {
            headers.insert(ORIGIN, origin.parse().unwrap());
        }
        headers
    }

    #[test]
    fn network_ips_keep_browser_mutations_bound_to_one_origin() {
        let aliases = crate::models::internal::network::Network::parse(
            "10.1.0.2,10.1.0.3",
            Some("https://ctf.example"),
        )
        .unwrap();
        for (origin, expected) in [
            ("https://10.1.0.2", true),
            ("https://10.1.0.3", false),
            ("http://10.1.0.2", false),
            ("https://ctf.example", false),
        ] {
            let request = headers("10.1.0.2", Some(origin));
            assert_eq!(
                same_origin(&request, aliases.origin(&request), true),
                expected
            );
        }
    }

    #[test]
    fn same_origin_requires_matching_scheme_and_authority() {
        let secure = headers("ctf.example:8443", Some("https://ctf.example:8443"));
        assert!(same_origin(&secure, None, true));
        assert!(!same_origin(
            &headers("ctf.example:8443", Some("http://ctf.example:8443")),
            None,
            true
        ));
        assert!(same_origin(
            &headers("localhost:8080", Some("http://localhost:8080")),
            None,
            false
        ));
        assert!(!same_origin(
            &headers("ctf.example", Some("https://evil.ctf.example")),
            None,
            true
        ));
        assert!(!same_origin(
            &headers("ctf.example", Some("null")),
            None,
            true
        ));
        assert!(!same_origin(&headers("ctf.example", None), None, true));
    }

    #[test]
    fn configured_public_origin_is_authoritative() {
        let proxied = headers("rsctf:8080", Some("https://ctf.example/account"));
        assert!(same_origin(
            &proxied,
            Some("https://ctf.example/base"),
            true
        ));
        assert!(!same_origin(&proxied, Some("http://ctf.example"), false));
    }

    #[test]
    fn csrf_cookie_parser_accepts_only_the_rsctf_cookie() {
        let mut headers = HeaderMap::new();
        headers.insert(
            COOKIE,
            HeaderValue::from_static("Other=x; RSCTF_Token=session"),
        );
        assert!(has_session_cookie(&headers));
        headers.insert(
            COOKIE,
            HeaderValue::from_static("Other=x; Unknown_Token=stale-session"),
        );
        assert!(!has_session_cookie(&headers));
        headers.insert(COOKIE, HeaderValue::from_static("NotRSCTF_Token=session"));
        assert!(!has_session_cookie(&headers));
    }

    #[test]
    fn bearer_shape_does_not_bypass_cookie_csrf_check() {
        let request = Request::builder()
            .method(Method::POST)
            .header(HOST, "ctf.example")
            .header(ORIGIN, "https://evil.example")
            .header(COOKIE, "RSCTF_Token=session")
            .header(AUTHORIZATION, "Bearer syntactically-nonempty")
            .body(Body::empty())
            .unwrap();
        assert!(csrf_violation(&request, None, true));

        let bearer_only = Request::builder()
            .method(Method::POST)
            .header(AUTHORIZATION, "Bearer api-token")
            .body(Body::empty())
            .unwrap();
        assert!(!csrf_violation(&bearer_only, None, true));
    }

    #[test]
    fn split_cookie_headers_cannot_bypass_cross_origin_mutation_checks() {
        let request = Request::builder()
            .method(Method::POST)
            .header(HOST, "ctf.example")
            .header(ORIGIN, "https://evil.example")
            .header(COOKIE, "preferences=compact")
            .header(COOKIE, "RSCTF_Token=session")
            .body(Body::empty())
            .unwrap();
        assert!(csrf_violation(&request, None, true));
        let mut same_site = request;
        same_site
            .headers_mut()
            .insert(ORIGIN, "https://ctf.example".parse().unwrap());
        assert!(!csrf_violation(&same_site, None, true));
    }

    #[test]
    fn csp_blocks_inline_and_untrusted_scripts_without_breaking_captcha_workers() {
        assert!(CSP_VALUE.contains("script-src 'self' https://challenges.cloudflare.com"));
        assert!(CSP_VALUE.contains("worker-src 'self' blob:"));
        assert!(CSP_VALUE.contains(
            "frame-src https://challenges.cloudflare.com https://www.youtube.com \
            https://www.youtube-nocookie.com"
        ));
        assert!(!CSP_VALUE.contains("'unsafe-inline'"));
        assert!(!CSP_VALUE.contains("'unsafe-eval'"));
    }

    #[tokio::test]
    async fn handler_policies_are_kept_alongside_the_global_csp() {
        use tower::ServiceExt;
        let app = axum::Router::new()
            .route(
                "/sandboxed",
                axum::routing::get(|| async { ([(CONTENT_SECURITY_POLICY, "sandbox")], "x") }),
            )
            .route("/plain", axum::routing::get(|| async { "x" }))
            .layer(axum::middleware::from_fn(security_headers));
        let policies = |response: Response| -> Vec<String> {
            response
                .headers()
                .get_all(CONTENT_SECURITY_POLICY)
                .iter()
                .map(|value| value.to_str().unwrap().to_owned())
                .collect()
        };
        let request = |path: &str| Request::builder().uri(path).body(Body::empty()).unwrap();
        let sandboxed = app.clone().oneshot(request("/sandboxed")).await.unwrap();
        assert_eq!(policies(sandboxed), ["sandbox", CSP_VALUE]);
        let plain = app.oneshot(request("/plain")).await.unwrap();
        assert_eq!(policies(plain), [CSP_VALUE]);
    }
}
