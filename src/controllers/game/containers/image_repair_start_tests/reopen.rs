//! Exercise repeated open, refresh and revocation through real player handlers.
use super::*;

pub(super) async fn exercise(
    st: &SharedState,
    actor: &CurrentUser,
    game: i32,
    challenge: i32,
    original: &ContainerInfoModel,
) -> anyhow::Result<()> {
    let open = |operation: Uuid| {
        let mut headers = HeaderMap::new();
        headers.insert(
            "x-rsctf-operation-id",
            operation.to_string().parse().unwrap(),
        );
        create_container(
            State(st.clone()),
            actor.clone(),
            headers,
            Path((game, challenge)),
        )
    };
    let publication = Uuid::parse_str(&original.id)?;
    let before: String = sqlx::query_scalar(r#"SELECT container_id FROM "Containers" WHERE id=$1"#)
        .bind(publication)
        .fetch_one(st.pg())
        .await?;
    let op = Uuid::new_v4();
    let (a, b, retry) = tokio::join!(open(op), open(Uuid::new_v4()), open(op));
    for response in [a, b, retry] {
        let actual = response.map_err(|error| anyhow::anyhow!("{error}"))?.data;
        anyhow::ensure!(
            actual.id == original.id && actual.entry == original.entry,
            "endpoint changed"
        );
    }
    let receipts: (i64, i64) = sqlx::query_as(
        r#"SELECT COUNT(*),COUNT(shared_verified_at_utc) FROM "PlayerContainerOperations"
            WHERE game_id=$1 AND challenge_id=$2 AND state='Succeeded' AND intent='Create'"#,
    )
    .bind(game)
    .bind(challenge)
    .fetch_one(st.pg())
    .await?;
    anyhow::ensure!(
        receipts == (3, 1),
        "unexpected owner or replay count {receipts:?}"
    );

    // Move the observation past its five-second lifetime. A new owner must
    // verify the existing backend and preserve an already extended lease.
    sqlx::query(
        r#"UPDATE "PlayerContainerOperations"
                   SET shared_verified_at_utc=clock_timestamp()-interval '6 seconds'
                   WHERE challenge_id=$1 AND shared_verified_at_utc IS NOT NULL"#,
    )
    .bind(challenge)
    .execute(st.pg())
    .await?;
    let extended: chrono::DateTime<chrono::Utc> = sqlx::query_scalar(
        r#"UPDATE "Containers" SET expect_stop_at=clock_timestamp()+interval '2 days'
            WHERE id=$1 RETURNING expect_stop_at"#,
    )
    .bind(publication)
    .fetch_one(st.pg())
    .await?;
    let refreshed = open(Uuid::new_v4())
        .await
        .map_err(|error| anyhow::anyhow!("{error}"))?
        .data;
    anyhow::ensure!(refreshed.id == original.id && refreshed.entry == original.entry);
    anyhow::ensure!(
        refreshed.expect_stop_at >= extended,
        "refresh shortened the lease"
    );
    let after: Vec<String> = sqlx::query_scalar(r#"SELECT container_id FROM "Containers""#)
        .fetch_all(st.pg())
        .await?;
    anyhow::ensure!(
        after == [before],
        "shared backend was replaced or duplicated"
    );
    let stale = CurrentUser {
        security_stamp: "stale-test-stamp".into(),
        ..actor.clone()
    };
    let auth = crate::middlewares::privilege_authentication::authenticate_live_identity(
        st,
        stale.id,
        &stale.security_stamp,
    )
    .await;
    anyhow::ensure!(
        matches!(auth, Err(AppError::Unauthorized)),
        "authentication must reject a superseded session"
    );
    // Calling the handler directly skips the session extractor. Its live
    // roster lookup must also withhold the receipt from a stale principal.
    let mut headers = HeaderMap::new();
    headers.insert("x-rsctf-operation-id", op.to_string().parse()?);
    let replay = create_container(State(st.clone()), stale, headers, Path((game, challenge))).await;
    anyhow::ensure!(
        matches!(replay, Err(AppError::BadRequest(ref message)) if message == "Not participating in this game"),
        "stale direct caller was not denied by the live roster check"
    );
    let resumed = open(op)
        .await
        .map_err(|error| anyhow::anyhow!("{error}"))?
        .data;
    anyhow::ensure!(resumed.id == original.id && resumed.entry == original.entry);
    Ok(())
}
