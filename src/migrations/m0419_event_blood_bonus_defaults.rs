//! New events have zero blood rewards. New challenges follow the event.
//! Retain every saved percentage and challenge override, including live scores.
use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

const UP_SQL: &str = r#"
ALTER TABLE "Games" ALTER COLUMN blood_bonus_value SET DEFAULT 0;
ALTER TABLE "GameChallenges" ALTER COLUMN disable_blood_bonus SET DEFAULT FALSE;
"#;

const DOWN_SQL: &str = r#"
ALTER TABLE "Games" ALTER COLUMN blood_bonus_value DROP DEFAULT;
ALTER TABLE "GameChallenges" ALTER COLUMN disable_blood_bonus SET DEFAULT TRUE;
"#;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager.get_connection().execute_unprepared(UP_SQL).await?;
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .get_connection()
            .execute_unprepared(DOWN_SQL)
            .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{DOWN_SQL, UP_SQL};
    use sqlx::Connection;

    #[tokio::test]
    #[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
    async fn bonus_defaults_apply_to_new_rows_only() {
        let url = std::env::var("RSCTF_TEST_DATABASE_URL").unwrap();
        let mut db = sqlx::PgConnection::connect(&url).await.unwrap();
        sqlx::raw_sql(
            r#"CREATE TEMP TABLE "Games" (id serial, blood_bonus_value bigint NOT NULL);
               CREATE TEMP TABLE "GameChallenges" (
                   id serial, disable_blood_bonus boolean NOT NULL DEFAULT TRUE
               );
               INSERT INTO "Games" (blood_bonus_value) VALUES (52459530);
               INSERT INTO "GameChallenges" DEFAULT VALUES;"#,
        )
        .execute(&mut db)
        .await
        .unwrap();
        for _ in 0..2 {
            sqlx::raw_sql(UP_SQL).execute(&mut db).await.unwrap();
        }
        sqlx::raw_sql(
            r#"INSERT INTO "Games" DEFAULT VALUES;
               INSERT INTO "GameChallenges" DEFAULT VALUES;"#,
        )
        .execute(&mut db)
        .await
        .unwrap();
        sqlx::raw_sql(DOWN_SQL).execute(&mut db).await.unwrap();
        let pairs = sqlx::query_as::<_, (i64, bool)>(
            r#"SELECT blood_bonus_value, disable_blood_bonus
                 FROM "Games" JOIN "GameChallenges" USING (id) ORDER BY id"#,
        )
        .fetch_all(&mut db)
        .await
        .unwrap();
        assert_eq!(pairs, [(52459530, true), (0, false)]);
    }
}
