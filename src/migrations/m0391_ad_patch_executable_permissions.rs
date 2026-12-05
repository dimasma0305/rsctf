use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

pub(crate) const UP_SQL: &str = r#"
CREATE OR REPLACE FUNCTION rsctf_patch_allowed(policy jsonb, starter_tree text, manifest text)
RETURNS boolean LANGUAGE SQL IMMUTABLE AS $$
    SELECT CASE WHEN policy IS NULL THEN true ELSE
        policy->>'tree' = starter_tree AND policy->'protected' = (
            SELECT coalesce(jsonb_object_agg(f->>0, f - 0), '{}'::jsonb)
            FROM jsonb_array_elements(manifest::jsonb) f
            WHERE NOT starts_with(f->>0, (policy->>'directory') || '/')
               OR (policy->'protected') ? (f->>0)
        ) AND (
            NOT (policy ? 'fileModes') OR NOT EXISTS (
                -- Canonical non-executable mode is 0644 (420 decimal).
                -- Unknown paths may only introduce non-executable files.
                SELECT 1 FROM jsonb_array_elements(manifest::jsonb) f
                WHERE (f->2) IS DISTINCT FROM
                    coalesce(policy->'fileModes'->(f->>0), '420'::jsonb)
            )
        )
    END
$$;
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
