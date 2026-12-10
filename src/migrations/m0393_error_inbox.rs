use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

pub(crate) const UP_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS "ErrorIssues" (
 id uuid PRIMARY KEY, fingerprint text NOT NULL UNIQUE CHECK(length(fingerprint)<=64),
 source text NOT NULL CHECK(length(source)<=24), code text NOT NULL CHECK(length(code)<=64),
 route text NOT NULL CHECK(length(route)<=256), location text NOT NULL CHECK(length(location)<=256),
 status text NOT NULL DEFAULT 'New' CHECK(status IN ('New','Recurring','Resolved','Ignored')),
 first_seen bigint NOT NULL, last_seen bigint NOT NULL, occurrences bigint NOT NULL DEFAULT 1,
 first_release text NOT NULL, last_release text NOT NULL
);
CREATE INDEX IF NOT EXISTS ix_error_issues_seen ON "ErrorIssues"(last_seen DESC,id);
CREATE TABLE IF NOT EXISTS "ErrorOccurrences" (
 id uuid PRIMARY KEY, issue_id uuid NOT NULL REFERENCES "ErrorIssues"(id) ON DELETE CASCADE,
 seen bigint NOT NULL, release text NOT NULL CHECK(length(release)<=64),
 git_sha text NOT NULL CHECK(length(git_sha)<=64), session_hash text CHECK(length(session_hash)<=64),
 context jsonb NOT NULL CHECK(octet_length(context::text)<=4096)
);
CREATE INDEX IF NOT EXISTS ix_error_occurrences_issue ON "ErrorOccurrences"(issue_id,seen DESC);
CREATE INDEX IF NOT EXISTS ix_error_occurrences_seen ON "ErrorOccurrences"(seen,id);
CREATE TABLE IF NOT EXISTS "ErrorFeedback" (
 id uuid PRIMARY KEY, issue_id uuid NOT NULL REFERENCES "ErrorIssues"(id) ON DELETE CASCADE,
 reference uuid NOT NULL, session_hash text NOT NULL CHECK(length(session_hash)<=64),
 seen bigint NOT NULL, trying text NOT NULL CHECK(octet_length(trying)<=2000),
 expected text NOT NULL CHECK(octet_length(expected)<=2000), contact_user uuid,
 UNIQUE(reference,session_hash)
);
CREATE INDEX IF NOT EXISTS ix_error_feedback_seen ON "ErrorFeedback"(seen,id);
CREATE INDEX IF NOT EXISTS ix_error_feedback_issue ON "ErrorFeedback"(issue_id,seen DESC);
ALTER TABLE IF EXISTS "ControlPlaneJobs" ADD COLUMN IF NOT EXISTS error_request_id uuid;
ALTER TABLE IF EXISTS "ControlPlaneJobs" ADD COLUMN IF NOT EXISTS error_session_hash text;
ALTER TABLE IF EXISTS "AdPatchBuilds" ADD COLUMN IF NOT EXISTS error_request_id uuid;
ALTER TABLE IF EXISTS "AdPatchBuilds" ADD COLUMN IF NOT EXISTS error_session_hash text;
"#;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager.get_connection().execute_unprepared(UP_SQL).await?;
        Ok(())
    }
    async fn down(&self, _: &SchemaManager) -> Result<(), DbErr> {
        Ok(())
    }
}
