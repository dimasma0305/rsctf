//! Application configuration, loaded from environment variables with
//! sensible defaults so the server boots for local development.

use std::env;
use std::fmt;
use std::str::FromStr;

/// Which responsibilities this copy of the single rsctf binary owns.
///
/// `all` deliberately preserves the historical one-process deployment. The
/// narrower roles let larger installations run more copies of the same image
/// without every HTTP replica also trying to own the round engine or host
/// networking.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum RuntimeRole {
    #[default]
    All,
    Development,
    Web,
    Control,
    Engine,
    Network,
    Migrate,
}

/// Static role capabilities used both by the composition root and readiness
/// metadata. These are intentionally coarse: operators choose a supported
/// topology instead of assembling arbitrary combinations of internal services.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RuntimeCapabilities {
    pub api: bool,
    pub health: bool,
    pub maintenance: bool,
    pub round_engine: bool,
    pub network: bool,
    pub migrations: bool,
}

impl RuntimeRole {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Development => "development",
            Self::Web => "web",
            Self::Control => "control",
            Self::Engine => "engine",
            Self::Network => "network",
            Self::Migrate => "migrate",
        }
    }

    pub const fn capabilities(self) -> RuntimeCapabilities {
        match self {
            Self::All => RuntimeCapabilities {
                api: true,
                health: true,
                maintenance: true,
                round_engine: true,
                network: true,
                migrations: true,
            },
            Self::Development => RuntimeCapabilities {
                api: true,
                health: true,
                maintenance: false,
                round_engine: false,
                network: false,
                migrations: true,
            },
            Self::Web => RuntimeCapabilities {
                api: true,
                health: true,
                maintenance: false,
                round_engine: false,
                network: false,
                migrations: false,
            },
            Self::Control => RuntimeCapabilities {
                api: true,
                health: true,
                maintenance: true,
                round_engine: true,
                network: true,
                migrations: false,
            },
            Self::Engine => RuntimeCapabilities {
                api: false,
                health: true,
                maintenance: true,
                round_engine: true,
                network: false,
                migrations: false,
            },
            Self::Network => RuntimeCapabilities {
                // BYOC agents connect over an HTTP WebSocket route, so a
                // network owner must serve the API router. Deployments should
                // route only network-owned paths to this role.
                api: true,
                health: true,
                maintenance: false,
                // Network-bound (BYOC) games must advance on the replica that
                // owns their live tunnel registry. The scheduler is scoped to
                // those games; managed-container games stay with `engine`.
                round_engine: true,
                network: true,
                migrations: false,
            },
            Self::Migrate => RuntimeCapabilities {
                api: false,
                health: false,
                maintenance: false,
                round_engine: false,
                network: false,
                migrations: true,
            },
        }
    }

    /// Stable, allocation-free representation for readiness response metadata.
    pub const fn capability_header(self) -> &'static str {
        match self {
            Self::All => "api,health,maintenance,round-engine,network,migrations",
            Self::Development => "api,health,migrations,suspicion-reconciliation,development",
            Self::Web => "api,health",
            Self::Control => "api,health,maintenance,round-engine,network",
            Self::Engine => "health,maintenance,round-engine",
            Self::Network => "api,health,network,network-rounds",
            Self::Migrate => "migrations",
        }
    }
}

impl fmt::Display for RuntimeRole {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for RuntimeRole {
    type Err = anyhow::Error;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value.trim().to_ascii_lowercase().as_str() {
            "all" => Ok(Self::All),
            "development" => Ok(Self::Development),
            "web" => Ok(Self::Web),
            "control" => Ok(Self::Control),
            "engine" => Ok(Self::Engine),
            "network" => Ok(Self::Network),
            "migrate" => Ok(Self::Migrate),
            _ => anyhow::bail!(
                "invalid RSCTF_ROLE {value:?}; expected all, development, web, control, engine, network, or migrate"
            ),
        }
    }
}

/// Physical owner of container lifecycle HTTP requests. Both modes use the
/// same authenticated endpoints and durable operation receipts.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum RuntimeRouting {
    #[default]
    Direct,
    Control,
}

impl FromStr for RuntimeRouting {
    type Err = anyhow::Error;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "direct" => Ok(Self::Direct),
            "control" => Ok(Self::Control),
            _ => anyhow::bail!("RSCTF_RUNTIME_ROUTING must be direct or control"),
        }
    }
}

#[derive(Debug, Clone)]
pub struct AppConfig {
    pub runtime_role: RuntimeRole,
    pub runtime_routing: RuntimeRouting,
    runtime_role_error: Option<String>,
    pub bind_addr: String,
    pub database_url: String,
    pub redis_url: Option<String>,
    pub jwt_secret: String,
    /// Stable deployment secret used only for domain-separated identity HMACs.
    /// It must not rotate with the JWT signing key or historical observations
    /// would become silently incomparable.
    pub identity_hash_key: String,
    /// Dedicated secret for event-VPN credential encryption and proof signing.
    /// It may be empty while every event VPN feature remains disabled.
    pub event_vpn_credential_key: String,
    /// Bearer secret accepted only by the bounded event-network sensor API.
    pub event_sensor_token: String,
    /// Bearer secret accepted only by trusted solve-verifier workloads.
    pub solve_receipt_issuer_token: String,
    /// Emergency operator capability for irreversibly erasing an event and
    /// its competition evidence. This remains disabled unless the deployment
    /// explicitly opts in; ordinary event deletion never consults it.
    pub allow_competition_history_purge: bool,
    pub jwt_ttl_secs: i64,
    jwt_ttl_error: Option<String>,
    /// Emit the session cookie with `Secure`. Disable only for explicit local
    /// development over plain HTTP.
    pub cookie_secure: bool,
    /// Canonical browser-facing base URL. When absent, request security derives
    /// the expected scheme from `cookie_secure` and the request Host header.
    pub public_url: Option<String>,
    pub(crate) network: super::network::Network,
    network_error: Option<String>,
    /// Internal rsctf origin injected into managed Leaderboard KotH targets.
    /// It is deliberately separate from the browser origin so an isolated
    /// challenge network never needs public Internet egress.
    pub koth_reporter_base_url: Option<String>,
    pub storage_root: String,
    /// Optional short-lived object-store GET signature. `None` keeps the
    /// backwards-compatible RSCTF streaming path.
    pub asset_signed_url_ttl_secs: Option<u64>,
    asset_signed_url_ttl_error: Option<String>,
    pub account: AccountPolicy,
    pub global: GlobalConfig,
}

#[derive(Debug, Clone)]
pub struct AccountPolicy {
    pub allow_register: bool,
    pub allow_password_registration: bool,
    pub email_confirmation_required: bool,
    pub admin_confirmation_required: bool,
    /// Whether newly-registered accounts are active immediately.
    pub active_on_register: bool,
    pub use_captcha: bool,
}

#[derive(Debug, Clone)]
pub struct GlobalConfig {
    pub title: String,
    pub slogan: String,
    pub footer_info: Option<String>,
}

impl Default for AccountPolicy {
    fn default() -> Self {
        Self {
            allow_register: true,
            allow_password_registration: true,
            email_confirmation_required: false,
            admin_confirmation_required: false,
            active_on_register: true,
            use_captcha: false,
        }
    }
}

impl Default for GlobalConfig {
    fn default() -> Self {
        Self {
            title: "rsctf".into(),
            slogan: "Capture. Compete. Conquer.".into(),
            footer_info: None,
        }
    }
}

fn env_or(key: &str, default: &str) -> String {
    env::var(key).unwrap_or_else(|_| default.to_string())
}

fn env_bool(key: &str, default: bool) -> bool {
    env::var(key)
        .ok()
        .and_then(|v| match v.to_ascii_lowercase().as_str() {
            "1" | "true" | "yes" | "on" => Some(true),
            "0" | "false" | "no" | "off" => Some(false),
            _ => None,
        })
        .unwrap_or(default)
}

impl AppConfig {
    pub fn from_env() -> Self {
        let public_url = env::var("RSCTF_PUBLIC_URL")
            .ok()
            .filter(|value| !value.trim().is_empty());
        let (network, network_error) = match super::network::Network::parse(
            &env_or("RSCTF_NETWORK_IPS", ""),
            public_url.as_deref(),
        ) {
            Ok(value) => (value, None),
            Err(error) => (Default::default(), Some(error.to_string())),
        };
        let (runtime_role, mut runtime_role_error) = match env::var("RSCTF_ROLE") {
            Ok(value) => match value.parse::<RuntimeRole>() {
                Ok(role) => (role, None),
                Err(error) => (RuntimeRole::All, Some(error.to_string())),
            },
            Err(_) => (RuntimeRole::All, None),
        };
        let runtime_routing = match env::var_os("RSCTF_RUNTIME_ROUTING")
            .unwrap_or_else(|| "direct".into())
            .to_string_lossy()
            .parse::<RuntimeRouting>()
        {
            Ok(routing) => routing,
            Err(error) => {
                runtime_role_error = Some(error.to_string());
                RuntimeRouting::Direct
            }
        };
        let (jwt_ttl_secs, jwt_ttl_error) = parse_jwt_ttl(env::var("RSCTF_JWT_TTL_SECS").ok());
        let (asset_signed_url_ttl_secs, asset_signed_url_ttl_error) =
            parse_asset_signed_url_ttl(env::var("RSCTF_ASSET_SIGNED_URL_TTL_SECS").ok());
        Self {
            // Invalid values are rejected by `validate`. Keeping `from_env`
            // infallible preserves its existing public contract.
            runtime_role,
            runtime_routing,
            runtime_role_error,
            bind_addr: env_or("RSCTF_BIND", "0.0.0.0:8080"),
            database_url: env_or(
                "RSCTF_DATABASE_URL",
                "postgres://postgres:postgres@localhost:5432/rsctf",
            ),
            redis_url: env::var("RSCTF_REDIS_URL").ok(),
            jwt_secret: env_or("RSCTF_JWT_SECRET", "insecure-dev-secret-change-me"),
            identity_hash_key: env_or("RSCTF_IDENTITY_HASH_KEY", ""),
            event_vpn_credential_key: env_or("RSCTF_EVENT_VPN_CREDENTIAL_KEY", ""),
            event_sensor_token: env_or("RSCTF_EVENT_SENSOR_TOKEN", ""),
            solve_receipt_issuer_token: env_or("RSCTF_SOLVE_RECEIPT_ISSUER_TOKEN", ""),
            allow_competition_history_purge: env_bool(
                "RSCTF_ALLOW_COMPETITION_HISTORY_PURGE",
                false,
            ),
            jwt_ttl_secs,
            jwt_ttl_error,
            cookie_secure: env_bool("RSCTF_COOKIE_SECURE", true),
            public_url,
            network,
            network_error,
            koth_reporter_base_url: env::var("RSCTF_KOTH_REPORTER_BASE_URL")
                .ok()
                .filter(|value| !value.trim().is_empty()),
            storage_root: env_or("RSCTF_STORAGE_ROOT", "./files"),
            asset_signed_url_ttl_secs,
            asset_signed_url_ttl_error,
            account: AccountPolicy {
                allow_register: env_bool("RSCTF_ALLOW_REGISTER", true),
                allow_password_registration: env_bool("RSCTF_ALLOW_PASSWORD_REGISTRATION", true),
                email_confirmation_required: env_bool("RSCTF_EMAIL_CONFIRM", false),
                admin_confirmation_required: env_bool("RSCTF_ADMIN_CONFIRM", false),
                active_on_register: env_bool("RSCTF_ACTIVE_ON_REGISTER", true),
                use_captcha: env_bool("RSCTF_USE_CAPTCHA", false),
            },
            global: GlobalConfig::default(),
        }
    }

    /// Reject secrets that make every session forgeable. This is deliberately a
    /// startup error instead of a warning: a public service must never silently
    /// run with a repository-known signing key.
    pub fn validate(&self) -> anyhow::Result<()> {
        self.validate_runtime_role()?;
        if let Some(error) = &self.network_error {
            anyhow::bail!("{error}");
        }
        validate_development_bind(self.runtime_role, &self.bind_addr)?;
        validate_jwt_secret(&self.jwt_secret)?;
        self.validate_identity_hash_key()?;
        if let Some(error) = self.jwt_ttl_error.as_deref() {
            anyhow::bail!(error.to_string());
        }
        if self.jwt_ttl_secs <= 0 {
            anyhow::bail!("RSCTF_JWT_TTL_SECS must be a positive integer");
        }
        if let Some(error) = self.asset_signed_url_ttl_error.as_deref() {
            anyhow::bail!(error.to_string());
        }
        if let Some(public_url) = self.public_url.as_deref() {
            validate_public_url(public_url)?;
        }
        if let Some(base_url) = self.koth_reporter_base_url.as_deref() {
            validate_koth_reporter_base_url(base_url)?;
        }
        Ok(())
    }

    /// The migration role needs only this security secret to complete the
    /// keyed legacy identity bootstrap after applying m0090.
    pub fn validate_identity_hash_key(&self) -> anyhow::Result<()> {
        validate_identity_hash_key(&self.identity_hash_key, &self.jwt_secret)
    }

    /// Role validation is separate so the migration-only process can reject a
    /// typo without requiring HTTP-only configuration such as a JWT secret.
    pub fn validate_runtime_role(&self) -> anyhow::Result<()> {
        if let Some(error) = self.runtime_role_error.as_deref() {
            anyhow::bail!(error.to_string());
        }
        if self.runtime_routing == RuntimeRouting::Control
            && !matches!(
                self.runtime_role,
                RuntimeRole::Web | RuntimeRole::Control | RuntimeRole::Migrate
            )
        {
            anyhow::bail!("RSCTF_RUNTIME_ROUTING=control requires split web and control roles");
        }
        Ok(())
    }
}

fn parse_jwt_ttl(value: Option<String>) -> (i64, Option<String>) {
    let Some(value) = value else {
        return (604_800, None);
    };
    match value.trim().parse::<i64>() {
        Ok(ttl) => (ttl, None),
        Err(_) => (
            604_800,
            Some("RSCTF_JWT_TTL_SECS must be a positive integer".to_string()),
        ),
    }
}

fn parse_asset_signed_url_ttl(value: Option<String>) -> (Option<u64>, Option<String>) {
    let Some(value) = value else {
        return (None, None);
    };
    let value = value.trim();
    if value.is_empty() || value == "0" {
        return (None, None);
    }
    match value.parse::<u64>() {
        Ok(ttl @ 30..=3600) => (Some(ttl), None),
        _ => (
            None,
            Some(
                "RSCTF_ASSET_SIGNED_URL_TTL_SECS must be 0 (disabled) or 30 through 3600"
                    .to_string(),
            ),
        ),
    }
}

fn validate_public_url(value: &str) -> anyhow::Result<()> {
    let uri = value
        .parse::<axum::http::Uri>()
        .map_err(|_| anyhow::anyhow!("RSCTF_PUBLIC_URL must be an absolute HTTP(S) URL"))?;
    let authority = uri.authority().map(|value| value.as_str());
    if !matches!(uri.scheme_str(), Some("http" | "https"))
        || authority.is_none_or(|value| value.contains('@'))
    {
        anyhow::bail!("RSCTF_PUBLIC_URL must be an absolute HTTP(S) URL");
    }
    Ok(())
}

fn validate_koth_reporter_base_url(value: &str) -> anyhow::Result<()> {
    let uri = value.parse::<axum::http::Uri>().map_err(|_| {
        anyhow::anyhow!("RSCTF_KOTH_REPORTER_BASE_URL must be an absolute HTTP(S) origin")
    })?;
    let authority = uri.authority().map(|value| value.as_str());
    if !matches!(uri.scheme_str(), Some("http" | "https"))
        || authority.is_none_or(|value| value.contains('@'))
        || uri.authority().and_then(|authority| authority.port_u16()) == Some(0)
        || !matches!(uri.path(), "" | "/")
        || uri.query().is_some()
    {
        anyhow::bail!("RSCTF_KOTH_REPORTER_BASE_URL must be an absolute HTTP(S) origin");
    }
    Ok(())
}

fn validate_development_bind(role: RuntimeRole, value: &str) -> anyhow::Result<()> {
    if role != RuntimeRole::Development {
        return Ok(());
    }
    let address = value.parse::<std::net::SocketAddr>().map_err(|_| {
        anyhow::anyhow!("RSCTF_ROLE=development requires an explicit loopback socket address")
    })?;
    if !address.ip().is_loopback() {
        anyhow::bail!("RSCTF_ROLE=development may bind only to a loopback address");
    }
    Ok(())
}

fn validate_jwt_secret(secret: &str) -> anyhow::Result<()> {
    let secret = secret.trim();
    const KNOWN_INSECURE: &[&str] = &["insecure-dev-secret-change-me", "change-me-in-production"];
    if KNOWN_INSECURE.contains(&secret) {
        anyhow::bail!("RSCTF_JWT_SECRET is set to a repository-known insecure default");
    }
    if secret.len() < 32 {
        anyhow::bail!("RSCTF_JWT_SECRET must contain at least 32 bytes");
    }
    Ok(())
}

fn validate_identity_hash_key(secret: &str, jwt_secret: &str) -> anyhow::Result<()> {
    const KNOWN_INSECURE: &[&str] = &[
        "insecure-dev-secret-change-me",
        "change-me-in-production",
        "insecure-dev-identity-key-change-me",
    ];
    if KNOWN_INSECURE.contains(&secret) {
        anyhow::bail!("RSCTF_IDENTITY_HASH_KEY is set to a repository-known insecure default");
    }
    if secret.chars().any(char::is_whitespace) {
        anyhow::bail!("RSCTF_IDENTITY_HASH_KEY must not contain whitespace");
    }
    if secret.len() < 32 {
        anyhow::bail!("RSCTF_IDENTITY_HASH_KEY must contain at least 32 bytes");
    }
    if secret == jwt_secret {
        anyhow::bail!("RSCTF_IDENTITY_HASH_KEY must differ from RSCTF_JWT_SECRET");
    }
    Ok(())
}

impl Default for AppConfig {
    fn default() -> Self {
        Self::from_env()
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn control_routes_require_the_exact_web_control_topology() {
        use super::{AppConfig, RuntimeRole, RuntimeRouting};
        assert_eq!(
            "direct".parse::<RuntimeRouting>().unwrap(),
            RuntimeRouting::Direct
        );
        assert_eq!(
            "control".parse::<RuntimeRouting>().unwrap(),
            RuntimeRouting::Control
        );
        for invalid in ["", "CONTROL", " control ", "engine", "true"] {
            assert!(invalid.parse::<RuntimeRouting>().is_err());
        }
        let mut config = AppConfig {
            runtime_routing: RuntimeRouting::Control,
            runtime_role_error: None,
            ..AppConfig::default()
        };
        for role in [RuntimeRole::Control, RuntimeRole::Web, RuntimeRole::Migrate] {
            config.runtime_role = role;
            assert!(config.validate_runtime_role().is_ok());
        }
        for role in [
            RuntimeRole::Engine,
            RuntimeRole::Network,
            RuntimeRole::All,
            RuntimeRole::Development,
        ] {
            config.runtime_role = role;
            assert!(config.validate_runtime_role().is_err());
        }
    }

    use super::{
        parse_asset_signed_url_ttl, parse_jwt_ttl, validate_development_bind,
        validate_identity_hash_key, validate_jwt_secret, validate_koth_reporter_base_url,
        validate_public_url, RuntimeRole,
    };

    #[test]
    fn rejects_known_or_short_jwt_secrets() {
        assert!(validate_jwt_secret("change-me-in-production").is_err());
        assert!(validate_jwt_secret("insecure-dev-secret-change-me").is_err());
        assert!(validate_jwt_secret("short").is_err());
    }

    #[test]
    fn accepts_long_random_jwt_secret() {
        assert!(validate_jwt_secret("0123456789abcdef0123456789abcdef").is_ok());
    }

    #[test]
    fn identity_hash_key_is_dedicated_and_at_least_32_bytes() {
        let jwt = "abcdef0123456789abcdef0123456789";
        assert!(validate_identity_hash_key("", jwt).is_err());
        assert!(validate_identity_hash_key("short", jwt).is_err());
        assert!(validate_identity_hash_key("change-me-in-production", jwt).is_err());
        assert!(validate_identity_hash_key("0123456789abcdef 0123456789abcdef", jwt).is_err());
        assert!(validate_identity_hash_key(jwt, jwt).is_err());
        assert!(validate_identity_hash_key("0123456789abcdef0123456789abcdef", jwt).is_ok());
    }

    #[test]
    fn invalid_jwt_ttl_is_not_silently_replaced() {
        assert_eq!(parse_jwt_ttl(None), (604_800, None));
        assert_eq!(parse_jwt_ttl(Some(" 60 ".to_string())), (60, None));
        let (_, error) = parse_jwt_ttl(Some("forever".to_string()));
        assert!(error.is_some());
    }

    #[test]
    fn signed_asset_ttl_is_explicit_and_short_lived() {
        assert_eq!(parse_asset_signed_url_ttl(None), (None, None));
        assert_eq!(parse_asset_signed_url_ttl(Some("0".into())), (None, None));
        assert_eq!(
            parse_asset_signed_url_ttl(Some(" 300 ".into())),
            (Some(300), None)
        );
        assert!(parse_asset_signed_url_ttl(Some("29".into())).1.is_some());
        assert!(parse_asset_signed_url_ttl(Some("3601".into())).1.is_some());
        assert!(parse_asset_signed_url_ttl(Some("forever".into()))
            .1
            .is_some());
    }

    #[test]
    fn public_url_requires_an_http_origin() {
        assert!(validate_public_url("https://ctf.example").is_ok());
        assert!(validate_public_url("http://localhost:8080").is_ok());
        assert!(validate_public_url("ctf.example").is_err());
        assert!(validate_public_url("javascript:alert(1)").is_err());
        assert!(validate_public_url("https://user@ctf.example").is_err());
    }

    #[test]
    fn koth_reporter_url_is_an_internal_http_origin_without_a_path() {
        assert!(validate_koth_reporter_base_url("http://rsctf-koth-reporter:8080").is_ok());
        assert!(validate_koth_reporter_base_url("https://rsctf.internal/").is_ok());
        assert!(validate_koth_reporter_base_url("rsctf.internal").is_err());
        assert!(validate_koth_reporter_base_url("http://user@rsctf.internal").is_err());
        assert!(validate_koth_reporter_base_url("http://rsctf.internal:0").is_err());
        assert!(validate_koth_reporter_base_url("http://rsctf.internal/api").is_err());
        assert!(validate_koth_reporter_base_url("http://rsctf.internal/?target=other").is_err());
    }

    #[test]
    fn runtime_roles_parse_case_insensitively() {
        for (value, expected) in [
            ("all", RuntimeRole::All),
            ("Development", RuntimeRole::Development),
            (" WEB ", RuntimeRole::Web),
            ("control", RuntimeRole::Control),
            ("Engine", RuntimeRole::Engine),
            ("network", RuntimeRole::Network),
            ("migrate", RuntimeRole::Migrate),
        ] {
            assert_eq!(value.parse::<RuntimeRole>().unwrap(), expected);
        }
        assert!("worker".parse::<RuntimeRole>().is_err());
        assert!("".parse::<RuntimeRole>().is_err());
    }

    #[test]
    fn runtime_role_capabilities_are_narrow_and_scale_to_one() {
        let all = RuntimeRole::All.capabilities();
        assert!(all.api && all.health && all.maintenance);
        assert!(all.round_engine && all.network && all.migrations);

        let development = RuntimeRole::Development.capabilities();
        assert!(development.api && development.health && development.migrations);
        assert!(!development.maintenance && !development.round_engine && !development.network);

        let web = RuntimeRole::Web.capabilities();
        assert!(web.api && web.health);
        assert!(!web.maintenance && !web.round_engine && !web.network && !web.migrations);

        let control = RuntimeRole::Control.capabilities();
        assert!(control.api && control.health && control.maintenance);
        assert!(control.round_engine && control.network && !control.migrations);

        let engine = RuntimeRole::Engine.capabilities();
        assert!(!engine.api && engine.health && engine.maintenance);
        assert!(engine.round_engine && !engine.network && !engine.migrations);

        let network = RuntimeRole::Network.capabilities();
        assert!(network.api && network.health && network.network && network.round_engine);
        assert!(!network.maintenance && !network.migrations);

        let migrate = RuntimeRole::Migrate.capabilities();
        assert!(!migrate.api && !migrate.health && !migrate.maintenance);
        assert!(!migrate.round_engine && !migrate.network && migrate.migrations);
    }

    #[test]
    fn development_role_is_loopback_only() {
        assert!(validate_development_bind(RuntimeRole::Development, "127.0.0.1:18080").is_ok());
        assert!(validate_development_bind(RuntimeRole::Development, "[::1]:18080").is_ok());
        assert!(validate_development_bind(RuntimeRole::Development, "0.0.0.0:18080").is_err());
        assert!(validate_development_bind(RuntimeRole::Development, "dev.example:18080").is_err());
        assert!(validate_development_bind(RuntimeRole::All, "0.0.0.0:8080").is_ok());
    }
}
