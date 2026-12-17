//! controllers/oauth.rs — external OAuth login (Google / Discord), ported from
//! RSCTF `Controllers/AccountController.External.cs`.
//!
//! Two full-page-redirect endpoints implement the hand-rolled OAuth dance the
//! SPA drives (see `web/src/components/OAuthButtons.tsx`):
//!
//!   * `GET /api/oauth/{provider}`          — bounce the browser to the provider
//!     consent screen, after minting a one-time CSRF `state` in the cache.
//!   * `GET /api/oauth/{provider}/callback` — validate `state`, exchange the
//!     `code`, read the userinfo, find-or-create the user, then issue the
//!     rsctf session cookie and land back on `returnUrl`.
//!
//! Credentials come from live admin settings with deployment environment
//! values as fallback; an unconfigured provider is treated as disabled. Every
//! failure path (network, decode, CSRF, missing email, …) degrades to a graceful
//! redirect to `/account/login` — an external sign-in must never surface a 500 or
//! a JSON error envelope to the browser mid-redirect.

use std::time::Duration;

use crate::middlewares::rate_limiter::{limited, Policy};
use axum::extract::{ConnectInfo, Path, Query, State};
use axum::http::header::SET_COOKIE;
use axum::http::{HeaderMap, HeaderValue};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::get;
use axum::Router;
use base64::Engine;
use chrono::Utc;
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::net::SocketAddr;
use std::sync::LazyLock;
use uuid::Uuid;

use crate::app_state::SharedState;
use crate::middlewares::privilege_authentication::set_session_cookie;
use crate::models::data::user;
use crate::services::anti_cheat;
use crate::services::oauth_config::OAuthSettings;
use crate::utils::crypto_utils::hash_password_async;
use crate::utils::enums::Role;
use crate::utils::error::AppError;

#[path = "oauth_response.rs"]
mod response;

/// SPA login route; every unhappy path funnels here.
const LOGIN_PATH: &str = "/account/login";
const OAUTH_STATE_COOKIE: &str = "RSCTF_OAuthState";
const OAUTH_STATE_TTL: u64 = 10 * 60;
const OAUTH_RESPONSE_MAX_BYTES: usize = 64 * 1024;
const OAUTH_CODE_MAX_BYTES: usize = 4 * 1024;
const OAUTH_STATE_MAX_BYTES: usize = 256;
const OAUTH_ACCESS_TOKEN_MAX_BYTES: usize = 8 * 1024;

static OAUTH_HTTP_CLIENT: LazyLock<Result<reqwest::Client, String>> = LazyLock::new(|| {
    reqwest::Client::builder()
        .user_agent("rsctf-oauth/1.0")
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(5))
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(|error| error.to_string())
});

fn oauth_http_client() -> Result<&'static reqwest::Client, AppError> {
    OAUTH_HTTP_CLIENT
        .as_ref()
        .map_err(|error| AppError::internal(format!("http client: {error}")))
}

async fn bounded_oauth_json<T: DeserializeOwned>(
    mut response: reqwest::Response,
    context: &str,
) -> Result<T, AppError> {
    if response
        .content_length()
        .is_some_and(|length| length > OAUTH_RESPONSE_MAX_BYTES as u64)
    {
        return Err(AppError::bad_request(
            "OAuth provider response is too large",
        ));
    }

    let mut body = Vec::with_capacity(
        response
            .content_length()
            .unwrap_or_default()
            .min(OAUTH_RESPONSE_MAX_BYTES as u64) as usize,
    );
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|error| AppError::internal(format!("{context} read: {error}")))?
    {
        if body.len().saturating_add(chunk.len()) > OAUTH_RESPONSE_MAX_BYTES {
            return Err(AppError::bad_request(
                "OAuth provider response is too large",
            ));
        }
        body.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&body)
        .map_err(|error| AppError::internal(format!("{context} decode: {error}")))
}

#[derive(Debug, Serialize, Deserialize)]
struct OAuthState {
    provider: String,
    return_url: String,
    code_verifier: String,
}

pub fn router() -> Router<SharedState> {
    Router::new()
        .route(
            "/api/oauth/{provider}",
            limited(Policy::Register, get(start)),
        )
        .route("/api/oauth/{provider}/callback", get(callback))
}

// ---------------------------------------------------------------------------
// Provider table
// ---------------------------------------------------------------------------

/// OAuth2 endpoint set for one provider.
struct Provider {
    /// Canonical lowercase key used in URLs and the cached state value.
    name: &'static str,
    authorize: String,
    token: String,
    userinfo: String,
    scope: &'static str,
}

/// A provider endpoint, overridable via `RSCTF_{env}_{kind}_URL` (e.g.
/// `RSCTF_GOOGLE_TOKEN_URL`). Overrides let a deployment point at an enterprise
/// or self-hosted IdP — and let the flow be exercised against a mock — while
/// defaulting to the real Google/Discord endpoints.
fn endpoint(env: &str, kind: &str, default: &str) -> String {
    std::env::var(format!("RSCTF_{env}_{kind}_URL"))
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| default.to_string())
}

/// Resolve a provider by its (case-insensitive) name. Unknown -> `None`.
fn lookup_provider(name: &str) -> Option<Provider> {
    match name {
        "google" => Some(Provider {
            name: "google",
            authorize: endpoint(
                "GOOGLE",
                "AUTH",
                "https://accounts.google.com/o/oauth2/v2/auth",
            ),
            token: endpoint("GOOGLE", "TOKEN", "https://oauth2.googleapis.com/token"),
            userinfo: endpoint(
                "GOOGLE",
                "USERINFO",
                "https://www.googleapis.com/oauth2/v3/userinfo",
            ),
            scope: "openid email profile",
        }),
        "discord" => Some(Provider {
            name: "discord",
            authorize: endpoint(
                "DISCORD",
                "AUTH",
                "https://discord.com/api/oauth2/authorize",
            ),
            token: endpoint("DISCORD", "TOKEN", "https://discord.com/api/oauth2/token"),
            userinfo: endpoint("DISCORD", "USERINFO", "https://discord.com/api/users/@me"),
            scope: "identify email",
        }),
        _ => None,
    }
}

/// The redirect URI registered in the provider console for this provider.
fn callback_url(st: &SharedState, provider: &str) -> String {
    let origin = st
        .config
        .public_url
        .as_deref()
        .unwrap_or_default()
        .trim_end_matches('/');
    format!("{origin}/api/oauth/{provider}/callback")
}

/// Constrain `returnUrl` to a same-site absolute path (open-redirect guard):
/// it must start with a single `/` and not `//` (which the browser reads as a
/// protocol-relative external URL). Anything else falls back to `/`.
fn sanitize_return(raw: Option<&str>) -> String {
    // Must be a same-site absolute path: a single leading '/' not followed by
    // another '/' or a '\' (browsers normalize '\'->'/' for special schemes, so
    // `/\evil.com` would become the protocol-relative `//evil.com` = open
    // redirect). Also reject control/whitespace bytes.
    match raw {
        Some(u)
            if u.starts_with('/')
                && !u[1..].starts_with('/')
                && !u[1..].starts_with('\\')
                && !u.chars().any(|c| c.is_control() || c == ' ') =>
        {
            u.to_string()
        }
        _ => "/".to_string(),
    }
}

fn login_redirect() -> Response {
    Redirect::to(LOGIN_PATH).into_response()
}

fn oauth_state_cookie(value: &str, max_age: u64, secure: bool) -> String {
    let secure = if secure { "; Secure" } else { "" };
    format!(
        "{OAUTH_STATE_COOKIE}={value}; Path=/; HttpOnly; SameSite=Lax{secure}; Max-Age={max_age}"
    )
}

fn cookie_value<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get_all(axum::http::header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|cookies| cookies.split(';'))
        .find_map(|pair| {
            let (cookie_name, value) = pair.trim().split_once('=')?;
            (cookie_name == name).then_some(value)
        })
}

// ---------------------------------------------------------------------------
// GET /api/oauth/{provider} — begin sign-in
// ---------------------------------------------------------------------------

#[derive(Debug, Default, Deserialize)]
struct StartQuery {
    #[serde(rename = "returnUrl", default)]
    return_url: Option<String>,
}

/// Redirect the browser to the provider's authorize endpoint. A disabled or
/// unknown provider bounces to the login page instead.
async fn start(
    State(st): State<SharedState>,
    Path(provider): Path<String>,
    Query(q): Query<StartQuery>,
) -> Response {
    // The redirect flow cannot carry the one-time browser proof used by
    // password login. Fail closed instead of silently bypassing that policy.
    match anti_cheat::load_policy_flags(st.pg()).await {
        Ok(policy) if oauth_identity_policy_supported(policy) => {}
        _ => return login_redirect(),
    }
    let provider = provider.to_lowercase();
    let Some(p) = lookup_provider(&provider) else {
        return login_redirect();
    };
    let credentials = match OAuthSettings::load(st.pg()).await {
        Ok(credentials) => credentials,
        Err(_) => return login_redirect(),
    };
    let Some(credentials) = credentials.provider(p.name) else {
        return login_redirect();
    };
    let client_id = &credentials.client_id;

    let return_url = sanitize_return(q.return_url.as_deref());

    // One-time CSRF token binding the callback to this request. `provider|returnUrl`
    // lets the callback both re-confirm the provider and recover where to land.
    let state = crate::utils::codec::random_token(32);
    let code_verifier = crate::utils::codec::random_token(32);
    let code_challenge = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .encode(Sha256::digest(code_verifier.as_bytes()));
    let state_record = OAuthState {
        provider: p.name.to_string(),
        return_url,
        code_verifier,
    };
    let state_record = match serde_json::to_vec(&state_record) {
        Ok(record) => record,
        Err(_) => return login_redirect(),
    };
    st.cache
        .set(
            &format!("oauth_state:{state}"),
            &state_record,
            Some(Duration::from_secs(OAUTH_STATE_TTL)),
        )
        .await;

    let redirect_uri = callback_url(&st, p.name);
    // `parse_with_params` percent-encodes every value (scope has spaces, the
    // redirect_uri has `:` and `/`), so we never hand-roll query encoding.
    let authorize = match reqwest::Url::parse_with_params(
        &p.authorize,
        &[
            ("client_id", client_id.as_str()),
            ("redirect_uri", redirect_uri.as_str()),
            ("response_type", "code"),
            ("scope", p.scope),
            ("state", state.as_str()),
            ("code_challenge", code_challenge.as_str()),
            ("code_challenge_method", "S256"),
        ],
    ) {
        Ok(u) => u,
        Err(_) => return login_redirect(),
    };

    let mut response = Redirect::to(authorize.as_str()).into_response();
    if let Ok(value) = HeaderValue::from_str(&oauth_state_cookie(
        &state,
        OAUTH_STATE_TTL,
        st.config.cookie_secure,
    )) {
        response.headers_mut().append(SET_COOKIE, value);
    }
    response
}

// ---------------------------------------------------------------------------
// GET /api/oauth/{provider}/callback — finish sign-in
// ---------------------------------------------------------------------------

#[derive(Debug, Default, Deserialize)]
struct CallbackQuery {
    #[serde(default)]
    code: Option<String>,
    #[serde(default)]
    state: Option<String>,
}

/// Provider token-endpoint response (only `access_token` is needed).
#[derive(Debug, Deserialize)]
struct TokenResponse {
    #[serde(default)]
    access_token: Option<String>,
}

/// Provider userinfo — one tolerant shape covering both providers. Google emits
/// `name`; Discord emits `username`. `email` may legitimately be absent/null
/// (unverified Discord accounts), so it is optional and its absence aborts.
#[derive(Debug, Deserialize)]
struct UserInfoResponse {
    #[serde(default)]
    email: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    username: Option<String>,
    /// Google uses `email_verified`; some compatible IdPs use the reversed alias.
    #[serde(default, alias = "verified_email")]
    email_verified: Option<bool>,
    /// Discord's verification flag.
    #[serde(default)]
    verified: Option<bool>,
}

fn provider_email_verified(provider: &str, user: &UserInfoResponse) -> bool {
    match provider {
        "google" => user.email_verified == Some(true),
        "discord" => user.verified == Some(true),
        _ => false,
    }
}

fn oauth_account_active(role: Role, email_confirmed: bool) -> bool {
    role != Role::Banned && email_confirmed
}

fn oauth_identity_policy_supported(policy: anti_cheat::PolicyFlags) -> bool {
    // OAuth cannot carry the one-time proof collected by the password form.
    !policy.fingerprint_required()
}

/// Outer handler: any error from the exchange becomes the login redirect, so the
/// browser is never shown a 500 or a JSON error body mid-flow.
async fn callback(
    State(st): State<SharedState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Path(provider): Path<String>,
    headers: HeaderMap,
    Query(q): Query<CallbackQuery>,
) -> Response {
    let secure = st.config.cookie_secure;
    let result = callback_inner(st, provider.clone(), headers, q, peer).await;
    response::callback_response(result, &provider, secure)
}

async fn callback_inner(
    st: SharedState,
    provider: String,
    headers: HeaderMap,
    q: CallbackQuery,
    peer: SocketAddr,
) -> Result<Response, AppError> {
    let provider = provider.to_lowercase();
    let p = lookup_provider(&provider).ok_or_else(|| AppError::bad_request("unknown provider"))?;
    callback_with_provider(st, p, headers, q, peer).await
}

async fn callback_with_provider(
    st: SharedState,
    p: Provider,
    headers: HeaderMap,
    q: CallbackQuery,
    peer: SocketAddr,
) -> Result<Response, AppError> {
    let identity_policy = anti_cheat::load_policy_flags(st.pg()).await?;
    if !oauth_identity_policy_supported(identity_policy) {
        return Err(AppError::Forbidden);
    }
    let credentials = OAuthSettings::load(st.pg()).await?;
    let credentials = credentials
        .provider(p.name)
        .ok_or_else(|| AppError::bad_request("provider not configured"))?;
    let client_id = &credentials.client_id;
    let client_secret = &credentials.client_secret;

    let code = q
        .code
        .filter(|code| !code.is_empty() && code.len() <= OAUTH_CODE_MAX_BYTES)
        .ok_or_else(|| AppError::bad_request("missing code"))?;
    let state = q
        .state
        .filter(|state| !state.is_empty() && state.len() <= OAUTH_STATE_MAX_BYTES)
        .ok_or_else(|| AppError::bad_request("missing state"))?;
    if cookie_value(&headers, OAUTH_STATE_COOKIE) != Some(state.as_str()) {
        return Err(AppError::bad_request(
            "state was not initiated by this browser",
        ));
    }

    // CSRF guard: the state must correspond to this browser and a live one-time
    // server record. Atomic consume prevents concurrent callback replay.
    let key = format!("oauth_state:{state}");
    let stored: OAuthState = st
        .cache
        .get_and_remove(&key)
        .await
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .ok_or_else(|| AppError::bad_request("invalid state"))?;
    if stored.provider != p.name {
        return Err(AppError::bad_request("provider mismatch"));
    }
    let return_url = sanitize_return(Some(&stored.return_url));

    // The shared client bounds connection + total request time and refuses
    // redirects, so a misconfigured provider cannot pin callback tasks or
    // redirect credential-bearing requests to an unexpected origin.
    let client = oauth_http_client()?;

    // Exchange the authorization code for an access token.
    let redirect_uri = callback_url(&st, p.name);
    let token_resp = client
        .post(p.token.as_str())
        .form(&[
            ("client_id", client_id.as_str()),
            ("client_secret", client_secret.as_str()),
            ("code", code.as_str()),
            ("grant_type", "authorization_code"),
            ("redirect_uri", redirect_uri.as_str()),
            ("code_verifier", stored.code_verifier.as_str()),
        ])
        .send()
        .await
        .map_err(|e| AppError::internal(format!("token request: {e}")))?;
    if !token_resp.status().is_success() {
        return Err(AppError::bad_request("token exchange failed"));
    }
    let token_body: TokenResponse = bounded_oauth_json(token_resp, "token response").await?;
    let access_token = token_body
        .access_token
        .filter(|token| !token.is_empty() && token.len() <= OAUTH_ACCESS_TOKEN_MAX_BYTES)
        .ok_or_else(|| AppError::bad_request("no access token"))?;

    // Read the user profile.
    let ui_resp = client
        .get(p.userinfo.as_str())
        .bearer_auth(&access_token)
        .send()
        .await
        .map_err(|e| AppError::internal(format!("userinfo request: {e}")))?;
    if !ui_resp.status().is_success() {
        return Err(AppError::bad_request("userinfo failed"));
    }
    let ui: UserInfoResponse = bounded_oauth_json(ui_resp, "userinfo response").await?;

    if !provider_email_verified(p.name, &ui) {
        return Err(AppError::bad_request("provider email is not verified"));
    }

    // A provider-verified email is required to find or create the account.
    let email = ui
        .email
        .map(|e| e.trim().to_lowercase())
        .filter(|email| {
            email.len() <= crate::controllers::account::MAX_EMAIL_BYTES && email.contains('@')
        })
        .ok_or_else(|| AppError::bad_request("no email"))?;
    let display = ui.name.or(ui.username);
    let norm_email = email.to_uppercase();

    let current_ip = anti_cheat::client_ip(&headers, Some(peer.ip()));

    // Find by email, or provision a fresh external account (no password).
    let provisioned = match user::Entity::find()
        .filter(user::Column::NormalizedEmail.eq(norm_email.clone()))
        .one(&st.db)
        .await?
    {
        Some(account) => ProvisionedOAuthAccount {
            account,
            admission: None,
        },
        None => {
            create_external_user(
                &st,
                &email,
                &norm_email,
                display.as_deref(),
                p.name,
                current_ip.as_deref(),
            )
            .await?
        }
    };
    let ProvisionedOAuthAccount {
        account,
        admission: initial_admission,
    } = provisioned;

    if account.role == Role::Banned {
        return Err(AppError::Forbidden);
    }
    if !oauth_account_active(account.role, account.email_confirmed) {
        return Err(AppError::Unauthorized);
    }

    // Anti-cheat login gate (RSCTF `CheckAntiCheatConflictAsync`). The OAuth
    // redirect flow collects no browser fingerprint, so only the IP checks apply
    // (fingerprint = None). A conflict records a block and — mirroring RSCTF's
    // `OAuthError("anti_cheat")` — bounces to the login page without minting the
    // cookie (the outer handler turns this Err into `login_redirect()`).
    let security_stamp = account
        .security_stamp
        .clone()
        .filter(|stamp| !stamp.is_empty())
        .unwrap_or_else(|| Uuid::new_v4().to_string());
    let admission = match initial_admission {
        Some(outcome) => outcome,
        None => {
            anti_cheat::admit_existing_user(
                st.pg(),
                st.config.as_ref(),
                account.id,
                account.user_name.as_deref(),
                current_ip.as_deref(),
                None,
                anti_cheat::IdentitySource::OAuth,
                &security_stamp,
                Some(&norm_email),
                crate::services::captcha::CaptchaAdmission::OAuthProvider,
            )
            .await?
        }
    };
    if admission == anti_cheat::AdmissionOutcome::Blocked {
        return Err(AppError::Forbidden);
    }

    let id = account.id;
    let role = account.role;
    let user_name = account.user_name.clone().unwrap_or_default();

    // Issue the session cookie and land back on the requested page.
    let jwt = st.token.issue(id, role, &user_name, &security_stamp)?;
    let cookie = set_session_cookie(&jwt, st.config.jwt_ttl_secs, st.config.cookie_secure);
    let mut resp = Redirect::to(&return_url).into_response();
    let value = HeaderValue::from_str(&cookie)
        .map_err(|e| AppError::internal(format!("invalid Set-Cookie: {e}")))?;
    resp.headers_mut().insert(SET_COOKIE, value);
    Ok(resp)
}

// ---------------------------------------------------------------------------
// Account provisioning
// ---------------------------------------------------------------------------

struct ProvisionedOAuthAccount {
    account: user::Model,
    /// Present when provisioning evaluated identity atomically with insertion.
    admission: Option<anti_cheat::AdmissionOutcome>,
}

/// Create a new `Role::User` account for an externally-authenticated identity.
/// External users have no usable password, so a random one is hashed and stored;
/// the email is trusted (provider-verified) and marked confirmed. Field layout
/// mirrors `account::register`.
async fn create_external_user(
    st: &SharedState,
    email: &str,
    norm_email: &str,
    display: Option<&str>,
    provider: &str,
    current_ip: Option<&str>,
) -> Result<ProvisionedOAuthAccount, AppError> {
    let domain_list = crate::controllers::account::load_email_domain_list(st).await?;
    if !crate::controllers::account::verify_email_domain(email, &domain_list) {
        return Err(AppError::bad_request("email domain is not allowed"));
    }
    let base = derive_base_name(display, email, provider);
    let now = Utc::now();
    let id = Uuid::now_v7();
    // No password login for external users — hash an unguessable random value so
    // the column is never empty and cannot be used to authenticate.
    let password_hash = hash_password_async(Uuid::new_v4().to_string()).await?;

    let mut txn = st
        .pg()
        .begin()
        .await
        .map_err(|error| AppError::internal(error.to_string()))?;
    sqlx::query("SELECT pg_advisory_xact_lock($1)")
        .bind(crate::controllers::account::REGISTRATION_LOCK_ID)
        .execute(&mut *txn)
        .await
        .map_err(|error| AppError::internal(error.to_string()))?;
    let account_policy =
        anti_cheat::lock_and_load_account_policy(&mut txn, st.config.as_ref()).await?;
    // OAuth provider authentication is the deliberate exemption from the
    // local password-flow captcha policy; keep it explicit at the canonical
    // policy snapshot instead of passing an unversioned success boolean.
    account_policy.authorize_captcha(crate::services::captcha::CaptchaAdmission::OAuthProvider)?;
    let has_admin: bool =
        sqlx::query_scalar(r#"SELECT EXISTS (SELECT 1 FROM "AspNetUsers" WHERE role IN ($1, $2))"#)
            .bind(Role::Admin as i16)
            .bind(Role::SuperAdmin as i16)
            .fetch_one(&mut *txn)
            .await
            .map_err(|error| AppError::internal(error.to_string()))?;
    if !has_admin {
        txn.rollback()
            .await
            .map_err(|error| AppError::internal(error.to_string()))?;
        return Err(AppError::bad_request(
            "bootstrap an administrator with password registration before OAuth provisioning",
        ));
    }
    if !account_policy.allow_register {
        txn.rollback()
            .await
            .map_err(|error| AppError::internal(error.to_string()))?;
        return Err(AppError::bad_request("registration is disabled"));
    }
    let active_on_register = account_policy.active_on_register;
    if !crate::controllers::account::verify_email_domain(email, &account_policy.email_domain_list) {
        return Err(AppError::bad_request("email domain is not allowed"));
    }
    // The pre-lock callback lookup may race another successful provider callback.
    if let Some(existing_id) =
        sqlx::query_scalar::<_, Uuid>(r#"SELECT id FROM "AspNetUsers" WHERE normalized_email = $1"#)
            .bind(norm_email)
            .fetch_optional(&mut *txn)
            .await
            .map_err(|error| AppError::internal(error.to_string()))?
    {
        txn.rollback()
            .await
            .map_err(|error| AppError::internal(error.to_string()))?;
        let existing = user::Entity::find_by_id(existing_id)
            .one(&st.db)
            .await?
            .ok_or_else(|| AppError::internal("OAuth account disappeared"))?;
        return Ok(ProvisionedOAuthAccount {
            account: existing,
            admission: None,
        });
    }
    let user_name = unique_user_name(&mut txn, &base).await?;
    let norm_name = user_name.to_uppercase();
    let security_stamp = Uuid::new_v4().to_string();
    let concurrency_stamp = Uuid::new_v4().to_string();
    let admission = if active_on_register {
        Some(
            anti_cheat::admit_new_user_in_transaction(
                &mut txn,
                st.config.as_ref(),
                id,
                Some(&user_name),
                current_ip,
                None,
                anti_cheat::IdentitySource::OAuth,
            )
            .await?,
        )
    } else {
        anti_cheat::mark_identity_neutral_insert(&mut txn).await?;
        None
    };
    let accepted_ip = if admission == Some(anti_cheat::AdmissionOutcome::Accepted) {
        current_ip.unwrap_or("0.0.0.0")
    } else {
        "0.0.0.0"
    };
    sqlx::query(
        r#"INSERT INTO "AspNetUsers"
             (id, user_name, normalized_user_name, email, normalized_email,
              email_confirmed, password_hash, security_stamp, concurrency_stamp,
              phone_number, phone_number_confirmed, two_factor_enabled, lockout_end,
              lockout_enabled, access_failed_count, role, ip, browser_fingerprint,
              last_signed_in_utc, last_visited_utc, register_time_utc, bio,
              real_name, std_number, exercise_visible, avatar_hash)
           VALUES
             ($1, $2, $3, $4, $5, $6, $7, $8, $9,
              NULL, FALSE, FALSE, NULL, FALSE, 0, $10, $11, NULL,
              $12, $12, $12, '', '', '', TRUE, NULL)"#,
    )
    .bind(id)
    .bind(&user_name)
    .bind(&norm_name)
    .bind(email)
    .bind(norm_email)
    .bind(active_on_register)
    .bind(&password_hash)
    .bind(&security_stamp)
    .bind(&concurrency_stamp)
    .bind(Role::User as i16)
    .bind(accepted_ip)
    .bind(now)
    .execute(&mut *txn)
    .await
    .map_err(|error| AppError::internal(error.to_string()))?;
    txn.commit()
        .await
        .map_err(|error| AppError::internal(error.to_string()))?;
    Ok(ProvisionedOAuthAccount {
        account: user::Model {
            id,
            user_name: Some(user_name),
            normalized_user_name: Some(norm_name),
            email: Some(email.to_string()),
            normalized_email: Some(norm_email.to_string()),
            email_confirmed: active_on_register,
            password_hash: Some(password_hash),
            security_stamp: Some(security_stamp),
            concurrency_stamp: Some(concurrency_stamp),
            phone_number: None,
            phone_number_confirmed: false,
            two_factor_enabled: false,
            lockout_end: None,
            lockout_enabled: false,
            access_failed_count: 0,
            role: Role::User,
            ip: accepted_ip.to_string(),
            browser_fingerprint: None,
            last_signed_in_utc: now,
            last_visited_utc: now,
            register_time_utc: now,
            bio: String::new(),
            real_name: String::new(),
            std_number: String::new(),
            exercise_visible: true,
            avatar_hash: None,
        },
        admission,
    })
}

/// Derive the base username: the provider display name, else the email local
/// part, else the provider name; trimmed and capped at 24 chars.
fn derive_base_name(display: Option<&str>, email: &str, provider: &str) -> String {
    let mut base = display
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| {
            email
                .split('@')
                .next()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        })
        .unwrap_or_else(|| provider.to_string());

    if base.chars().count() > 24 {
        base = base.chars().take(24).collect();
    }
    if base.trim().is_empty() {
        base = provider.to_string();
    }
    base
}

/// Return `base` if free, else `base_NNNN` with a random 4-digit suffix, probing
/// up to 50 times before falling back to a uuid suffix (RSCTF parity).
async fn unique_user_name(
    transaction: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    base: &str,
) -> Result<String, AppError> {
    if !name_taken(transaction, base).await? {
        return Ok(base.to_string());
    }
    for _ in 0..50 {
        let candidate = format!("{base}_{}", rand_suffix());
        if !name_taken(transaction, &candidate).await? {
            return Ok(candidate);
        }
    }
    Ok(format!("{base}_{}", Uuid::new_v4().simple()))
}

async fn name_taken(
    transaction: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    name: &str,
) -> Result<bool, AppError> {
    sqlx::query_scalar::<_, bool>(
        r#"SELECT EXISTS (
               SELECT 1 FROM "AspNetUsers" WHERE normalized_user_name = $1
           )"#,
    )
    .bind(name.to_uppercase())
    .fetch_one(&mut **transaction)
    .await
    .map_err(|error| AppError::internal(error.to_string()))
}

/// A `[1000, 10000)` suffix drawn from random uuid bytes (avoids pulling in the
/// `rand` crate, which is not a direct dependency here).
fn rand_suffix() -> u32 {
    let bytes = Uuid::new_v4().into_bytes();
    1000 + (u16::from_le_bytes([bytes[0], bytes[1]]) as u32 % 9000)
}

#[cfg(test)]
#[path = "oauth_integration_tests.rs"]
mod integration_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oauth_state_is_read_from_every_cookie_header() {
        let mut headers = HeaderMap::new();
        headers.append(
            axum::http::header::COOKIE,
            HeaderValue::from_static("preferences=compact"),
        );
        headers.append(
            axum::http::header::COOKIE,
            HeaderValue::from_static("RSCTF_OAuthState=browser-state"),
        );
        assert_eq!(
            cookie_value(&headers, OAUTH_STATE_COOKIE),
            Some("browser-state")
        );
    }

    #[test]
    fn rejects_unverified_provider_email() {
        let discord: UserInfoResponse =
            serde_json::from_str(r#"{"email":"user@example.test","verified":false}"#).unwrap();
        assert!(!provider_email_verified("discord", &discord));

        let google: UserInfoResponse =
            serde_json::from_str(r#"{"email":"user@example.test","email_verified":true}"#).unwrap();
        assert!(provider_email_verified("google", &google));
        assert!(!provider_email_verified("discord", &google));
    }

    #[test]
    fn oauth_state_cookie_has_browser_binding_attributes() {
        let cookie = oauth_state_cookie("state", OAUTH_STATE_TTL, true);
        assert!(cookie.contains("HttpOnly"));
        assert!(cookie.contains("SameSite=Lax"));
        assert!(cookie.contains("Secure"));
    }

    #[test]
    fn return_url_stays_same_origin() {
        assert_eq!(sanitize_return(Some("/games/1")), "/games/1");
        assert_eq!(sanitize_return(Some("//evil.test")), "/");
        assert_eq!(sanitize_return(Some("/\\evil.test")), "/");
    }

    #[test]
    fn oauth_never_activates_pending_or_banned_accounts() {
        assert!(oauth_account_active(Role::User, true));
        assert!(!oauth_account_active(Role::User, false));
        assert!(!oauth_account_active(Role::Banned, true));
    }

    #[test]
    fn oauth_fails_closed_for_every_fingerprint_collection_policy() {
        assert!(oauth_identity_policy_supported(
            anti_cheat::PolicyFlags::default()
        ));
        assert!(!oauth_identity_policy_supported(anti_cheat::PolicyFlags {
            enable_browser_fingerprint: true,
            ..Default::default()
        }));
        assert!(!oauth_identity_policy_supported(anti_cheat::PolicyFlags {
            enable_browser_fingerprint: true,
            require_unique_fingerprint_global: true,
            ..Default::default()
        }));
    }

    #[tokio::test]
    async fn provider_json_rejects_oversized_content_length_before_reading() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let (release, wait_for_release) = tokio::sync::oneshot::channel::<()>();
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            // Read the request before replying, and leave the advertised body pending.
            // Closing an unread socket can reset it before Hyper receives the headers.
            let mut request = Vec::new();
            while !request.ends_with(b"\r\n\r\n") {
                assert!(request.len() < 8192);
                request.push(socket.read_u8().await.unwrap());
            }
            socket
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 65537\r\nConnection: close\r\n\r\n")
                .await
                .unwrap();
            let _ = wait_for_release.await;
        });

        let response = oauth_http_client()
            .unwrap()
            .get(format!("http://{address}"))
            .send()
            .await
            .unwrap();
        let result = tokio::time::timeout(
            std::time::Duration::from_secs(2),
            bounded_oauth_json::<serde_json::Value>(response, "test"),
        )
        .await
        .expect("oversized headers must be rejected without waiting for a body");
        assert!(
            matches!(result, Err(AppError::BadRequest(message)) if message == "OAuth provider response is too large")
        );
        release.send(()).unwrap();
        server.await.unwrap();
    }
}
