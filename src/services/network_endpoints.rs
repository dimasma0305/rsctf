//! Aliases affect new connection details only. They never change listener,
//! certificate, enrollment authorization, or peer ownership.
#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]

use crate::app_state::SharedState;
use crate::utils::error::{AppError, AppResult};
use axum::http::HeaderMap;
use std::net::Ipv4Addr;

pub(crate) const KEY: &str = "GlobalConfig:NetworkIps";

pub(crate) fn selection(approved: &[Ipv4Addr], stored: Option<&str>) -> Vec<Ipv4Addr> {
    approved
        .iter()
        .copied()
        .filter(|ip| {
            stored.is_none_or(|csv| {
                csv.split(',')
                    .any(|s| s.parse::<Ipv4Addr>().ok() == Some(*ip))
            })
        })
        .collect()
}

pub(crate) fn encode(approved: &[Ipv4Addr], selected: &[Ipv4Addr]) -> AppResult<String> {
    if selected.len() > approved.len()
        || selected
            .iter()
            .enumerate()
            .any(|(i, ip)| !approved.contains(ip) || selected[..i].contains(ip))
    {
        return Err(AppError::bad_request(
            "Choose each server-approved IP at most once",
        ));
    }
    Ok(selected
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(","))
}

async fn enabled(pool: &sqlx::PgPool, ip: Ipv4Addr) -> AppResult<bool> {
    let stored = sqlx::query_scalar::<_, Option<String>>(
        r#"SELECT value FROM "Configs" WHERE config_key = $1"#,
    )
    .bind(KEY)
    .fetch_optional(pool)
    .await
    .map_err(|error| AppError::internal(error.to_string()))?
    .flatten();
    Ok(!selection(&[ip], stored.as_deref()).is_empty())
}

pub(crate) async fn alternate_host(
    st: &SharedState,
    headers: &HeaderMap,
) -> AppResult<Option<Ipv4Addr>> {
    let Some(ip) = st.config.network.ip(headers) else {
        return Ok(None);
    };
    Ok(enabled(st.pg(), ip).await?.then_some(ip))
}

pub(crate) fn endpoint(primary: &str, ip: Ipv4Addr) -> AppResult<String> {
    let port = primary
        .parse::<axum::http::uri::Authority>()
        .ok()
        .and_then(|authority| authority.port_u16())
        .filter(|port| *port != 0)
        .ok_or_else(|| AppError::unavailable("Endpoint requires a valid public port"))?;
    Ok(format!("{ip}:{port}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn network_ips_allow_only_operator_addresses_and_keep_public_port() {
        let a = Ipv4Addr::new(10, 1, 0, 1);
        let b = Ipv4Addr::new(10, 1, 0, 2);
        assert!(encode(&[a], &[b]).is_err());
        assert!(encode(&[a, b], &[a, a]).is_err());
        assert_eq!(selection(&[a, b], None), [a, b]);
        assert!(selection(&[a], Some("10.1.0.2")).is_empty());
        assert_eq!(
            selection(&[a, b], Some(&encode(&[a, b], &[b]).unwrap())),
            [b]
        );
        assert_eq!(endpoint("vpn.example:51821", a).unwrap(), "10.1.0.1:51821");
        assert_eq!(endpoint("10.0.0.5:9443", b).unwrap(), "10.1.0.2:9443");
        assert!(endpoint("vpn.example", a).is_err());
    }

    #[tokio::test]
    #[ignore = "requires disposable RSCTF_TEST_DATABASE_URL"]
    async fn network_ips_persist_empty_selection_and_reenable() {
        let pool = sqlx::postgres::PgPoolOptions::new()
            .max_connections(1)
            .connect(&std::env::var("RSCTF_TEST_DATABASE_URL").unwrap())
            .await
            .unwrap();
        sqlx::query(r#"CREATE TEMP TABLE "Configs" (config_key TEXT PRIMARY KEY, value TEXT)"#)
            .execute(&pool)
            .await
            .unwrap();
        let ip = Ipv4Addr::new(10, 1, 0, 2);
        assert!(enabled(&pool, ip).await.unwrap());
        for selected in [vec![], vec![ip]] {
            sqlx::query(r#"INSERT INTO "Configs" VALUES ($1,$2) ON CONFLICT(config_key) DO UPDATE SET value=excluded.value"#)
                .bind(KEY).bind(encode(&[ip], &selected).unwrap()).execute(&pool).await.unwrap();
            assert_eq!(enabled(&pool, ip).await.unwrap(), !selected.is_empty());
        }
    }
}
