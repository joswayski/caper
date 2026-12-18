use crate::RuntimeEnvironment;
use sqlx::{
    Connection, PgPool,
    postgres::{PgConnectOptions, PgPoolOptions, PgSslMode},
};
use std::{str::FromStr, time::Duration};

const IDLE_PING_AFTER: Duration = Duration::from_secs(30);
/// Runtime pool size per process unless `DATABASE_MAX_CONNECTIONS` overrides
/// it. Every API and gateway pod holds its own pool, so replicas multiply it.
const DEFAULT_MAX_CONNECTIONS: u32 = 10;
const MAX_CONNECTIONS_LIMIT: u32 = 100;

/// Migrates through the direct connection, then connects using the application role.
///
/// `DATABASE_URL` is optional so local and image checks still boot without a
/// database. Use PlanetScale's pooled port 6432 for application queries.
pub async fn connect_database(environment: &RuntimeEnvironment) -> Result<Option<PgPool>, String> {
    let Some(url) = environment
        .get("DATABASE_URL")
        .filter(|value| !value.trim().is_empty())
    else {
        tracing::info!("DATABASE_URL unset; starting without a database");
        return Ok(None);
    };
    // Validate runtime configuration before performing any schema changes.
    connect_options(&url)?;
    max_connections()?;
    migrate_database(environment).await?;
    let pool = connect(&url).await?;
    Ok(Some(pool))
}

/// Startup and explicit migration command; never falls back to the application URL.
pub async fn migrate_database(environment: &RuntimeEnvironment) -> Result<(), String> {
    let url = environment
        .get("MIGRATION_DATABASE_URL")
        .filter(|value| !value.trim().is_empty())
        .ok_or("MIGRATION_DATABASE_URL is required to run migrations")?;
    let options =
        connect_options(&url).map_err(|_| "MIGRATION_DATABASE_URL must be a PostgreSQL URL")?;
    validate_migration_options(&options)?;
    let runtime_role = runtime_role_from_env(environment).await?;
    migrate_database_with(options, runtime_role.as_deref()).await
}

async fn runtime_role_from_env(environment: &RuntimeEnvironment) -> Result<Option<String>, String> {
    let Some(url) = environment
        .get("DATABASE_URL")
        .filter(|value| !value.trim().is_empty())
    else {
        return Ok(None);
    };
    let pool = connect(&url).await?;
    let role = sqlx::query_scalar("SELECT current_user")
        .fetch_one(&pool)
        .await
        .map_err(|_| "failed to identify the database runtime role")?;
    pool.close().await;
    Ok(Some(role))
}

async fn migrate_database_with(
    mut options: PgConnectOptions,
    runtime_role: Option<&str>,
) -> Result<(), String> {
    validate_migration_options(&options)?;
    // The migration role or database may have a schema first in its search path.
    // Pin only this short-lived direct connection; PlanetScale's runtime pool must
    // not receive startup parameters through PgBouncer.
    options = options.options([("search_path", "public")]);
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .acquire_timeout(Duration::from_secs(10))
        .connect_with(options)
        .await
        .map_err(|_| "failed to connect to MIGRATION_DATABASE_URL")?;
    let result = async {
        migrate(&pool).await?;
        if let Some(runtime_role) = runtime_role {
            grant_runtime_access(&pool, runtime_role).await?;
        }
        Ok(())
    }
    .await;
    pool.close().await;
    result
}

fn validate_migration_options(options: &PgConnectOptions) -> Result<(), String> {
    // SQLx migrations need a session-level advisory lock, not transaction pooling.
    if options.get_port() == 6432 {
        return Err(
            "MIGRATION_DATABASE_URL must use a direct connection, not pooled port 6432".into(),
        );
    }
    Ok(())
}

pub(crate) fn connect_options(url: &str) -> Result<PgConnectOptions, String> {
    let allow_insecure = std::env::var("DATABASE_ALLOW_INSECURE")
        .ok()
        .is_some_and(|value| value == "true" || value == "1");
    connect_options_with(url, allow_insecure)
}

fn connect_options_with(url: &str, allow_insecure: bool) -> Result<PgConnectOptions, String> {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return Err("DATABASE_URL must be a PostgreSQL URL".into());
    }
    let scheme = trimmed.split(':').next().unwrap_or_default();
    if scheme != "postgres" && scheme != "postgresql" {
        return Err("DATABASE_URL must be a PostgreSQL URL".into());
    }
    let mut options = PgConnectOptions::from_str(trimmed)
        .map_err(|_| "DATABASE_URL must be a PostgreSQL URL".to_string())?;
    let local = matches!(options.get_host(), "localhost" | "127.0.0.1" | "::1")
        || (allow_insecure && options.get_host() == "postgres");
    if !local && !matches!(options.get_ssl_mode(), PgSslMode::VerifyFull) {
        options = options.ssl_mode(PgSslMode::VerifyFull);
    }
    Ok(options)
}

fn max_connections() -> Result<u32, String> {
    max_connections_from(std::env::var("DATABASE_MAX_CONNECTIONS").ok().as_deref())
}

fn max_connections_from(value: Option<&str>) -> Result<u32, String> {
    let Some(value) = value.map(str::trim).filter(|value| !value.is_empty()) else {
        return Ok(DEFAULT_MAX_CONNECTIONS);
    };
    value
        .parse()
        .ok()
        .filter(|size| (1..=MAX_CONNECTIONS_LIMIT).contains(size))
        .ok_or_else(|| {
            format!(
                "DATABASE_MAX_CONNECTIONS must be a whole number from 1 to {MAX_CONNECTIONS_LIMIT}"
            )
        })
}

async fn connect(url: &str) -> Result<PgPool, String> {
    let options = connect_options(url)?;
    PgPoolOptions::new()
        .max_connections(max_connections()?)
        .acquire_timeout(Duration::from_secs(10))
        .idle_timeout(Some(Duration::from_secs(60)))
        // SQLx already pings every connection as it returns to the pool, so a
        // second ping on each checkout only adds a round trip per query. Keep
        // the check for connections that sat idle long enough to have dropped.
        .test_before_acquire(false)
        .before_acquire(|connection, meta| {
            Box::pin(async move {
                if meta.idle_for >= IDLE_PING_AFTER {
                    connection.ping().await?;
                }
                Ok(true)
            })
        })
        .connect_with(options)
        .await
        .map_err(|_| "failed to connect to DATABASE_URL".to_string())
}

/// Gateway replicas use only the runtime role and never run migrations.
pub async fn connect_runtime_database(environment: &RuntimeEnvironment) -> Result<PgPool, String> {
    let url = environment
        .get("DATABASE_URL")
        .ok_or("DATABASE_URL is required")?;
    connect(&url).await
}

async fn migrate(pool: &PgPool) -> Result<(), String> {
    sqlx::migrate!("./migrations")
        .run(pool)
        .await
        .map_err(|_| "database migration failed".to_string())?;
    tracing::info!("database migrations applied");
    Ok(())
}

async fn grant_runtime_access(pool: &PgPool, runtime_role: &str) -> Result<(), String> {
    let role = quote_identifier(runtime_role);
    for statement in [
        format!("GRANT USAGE ON SCHEMA public TO {role}"),
        format!("GRANT SELECT, INSERT, UPDATE ON public.users TO {role}"),
        format!(
            "GRANT SELECT, INSERT, UPDATE, DELETE ON public.auth_email_challenges, public.account_sessions TO {role}"
        ),
        format!("GRANT USAGE ON SEQUENCE public.users_id_seq TO {role}"),
        format!(
            "GRANT SELECT, INSERT, UPDATE ON public.spaces, public.channels, public.chat_sessions, public.messages, public.channel_events TO {role}"
        ),
        format!("GRANT SELECT, INSERT ON public.message_versions TO {role}"),
        format!(
            "GRANT SELECT, INSERT, UPDATE, DELETE ON public.message_reactions, public.message_reaction_activity, public.message_pin_activity TO {role}"
        ),
        format!("GRANT SELECT, INSERT, UPDATE ON public.assets, public.space_emojis TO {role}"),
        format!(
            "GRANT SELECT, INSERT, UPDATE, DELETE ON public.space_members, public.channel_members, public.channel_joins TO {role}"
        ),
        format!(
            "GRANT SELECT, INSERT, UPDATE ON public.space_invitations, public.space_invite_limits, public.channel_invitations TO {role}"
        ),
        format!(
            "GRANT SELECT, INSERT, UPDATE ON public.space_invite_links, public.space_invite_link_uses TO {role}"
        ),
        format!(
            "GRANT SELECT, INSERT, UPDATE, DELETE ON public.direct_conversations, public.direct_reads TO {role}"
        ),
        // Leaving or being removed from a group sets deleted_at.
        format!(
            "GRANT SELECT, INSERT, UPDATE ON public.direct_groups, public.direct_group_members TO {role}"
        ),
        format!(
            "GRANT EXECUTE ON FUNCTION public.direct_group_member(bigint, bigint), public.direct_group_title(bigint, bigint) TO {role}"
        ),
        // Read positions are retained and only ever advanced in place.
        format!(
            "GRANT SELECT, INSERT, UPDATE ON public.channel_reads, public.thread_reads TO {role}"
        ),
        format!("GRANT SELECT, INSERT, UPDATE ON public.user_blocks TO {role}"),
        // Operators manage the feedback team; the API only reads it. Every
        // access check reads both tables through `feedback_access`. Reports
        // are kept as the record of what was asked; archiving updates them.
        format!("GRANT SELECT ON public.feedback_team TO {role}"),
        format!("GRANT SELECT, INSERT, UPDATE ON public.feedback_reports TO {role}"),
        format!("GRANT USAGE ON SEQUENCE public.feedback_reports_id_seq TO {role}"),
        format!("GRANT EXECUTE ON FUNCTION public.feedback_access(bigint, bigint) TO {role}"),
        format!(
            "GRANT EXECUTE ON FUNCTION public.space_permissions(bigint, bigint), public.channel_permissions(bigint, bigint), public.can_view_channel(bigint, bigint), public.space_rank(bigint, bigint) TO {role}"
        ),
        // Roles, member roles and overwrites are removed by setting deleted_at;
        // the audit log is append-only.
        format!(
            "GRANT SELECT, INSERT, UPDATE ON public.space_roles, public.space_member_roles, public.channel_overwrites TO {role}"
        ),
        format!("GRANT SELECT, INSERT ON public.space_audit_log TO {role}"),
        format!(
            "GRANT USAGE ON SEQUENCE public.space_roles_id_seq, public.space_member_roles_id_seq, public.channel_overwrites_id_seq, public.space_audit_log_id_seq TO {role}"
        ),
        // Devices are revoked and preferences updated in place; only finished
        // jobs and deliveries (operational state) are pruned.
        format!(
            "GRANT SELECT, INSERT, UPDATE ON public.notification_devices, public.notification_settings, public.notification_overrides, public.notifications TO {role}"
        ),
        // Mark unread revokes acknowledgements in place; they are never deleted.
        format!("GRANT SELECT, INSERT, UPDATE ON public.notification_inbox_reads TO {role}"),
        // Drafts are updated in place (sending stores empty text); badge
        // refreshes reuse one row per phone.
        format!(
            "GRANT SELECT, INSERT, UPDATE ON public.message_drafts, public.notification_badge_syncs TO {role}"
        ),
        // Scheduled messages are sent, failed and canceled in place; rows are kept.
        format!("GRANT SELECT, INSERT, UPDATE ON public.scheduled_messages TO {role}"),
        format!("GRANT USAGE ON SEQUENCE public.scheduled_messages_id_seq TO {role}"),
        format!("GRANT SELECT ON public.notification_invitation_sources TO {role}"),
        format!("GRANT SELECT ON public.notification_request_sources TO {role}"),
        format!("GRANT SELECT ON public.notification_voice_sources TO {role}"),
        format!("GRANT SELECT, INSERT, UPDATE ON public.voice_notification_state TO {role}"),
        format!(
            "GRANT EXECUTE ON FUNCTION public.voice_notification_allowed(bigint, bigint, bigint), public.direct_call_member(bigint, bigint) TO {role}"
        ),
        format!(
            "GRANT SELECT, INSERT, UPDATE, DELETE ON public.notification_jobs, public.notification_deliveries, public.notification_retractions TO {role}"
        ),
        format!(
            "GRANT USAGE ON SEQUENCE public.notification_devices_id_seq, public.notification_overrides_id_seq, public.notification_jobs_id_seq, public.notifications_id_seq, public.notification_deliveries_id_seq, public.notification_retractions_id_seq TO {role}"
        ),
        // Transcription and other AI jobs are operational and may be pruned;
        // the AI call log is kept for comparing models.
        format!("GRANT SELECT, INSERT, UPDATE, DELETE ON public.ai_jobs TO {role}"),
        format!("GRANT SELECT, INSERT ON public.ai_calls TO {role}"),
        format!("GRANT USAGE ON SEQUENCE public.ai_jobs_id_seq, public.ai_calls_id_seq TO {role}"),
        // Search indexing jobs, backfill cursor, and space index tracking are
        // operational state maintained by the search worker and message trigger.
        format!(
            "GRANT SELECT, INSERT, UPDATE, DELETE ON public.search_jobs, public.search_space_state, public.search_backfill_state TO {role}"
        ),
        format!("GRANT SELECT, INSERT, UPDATE ON public.search_history TO {role}"),
        format!("GRANT USAGE ON SEQUENCE public.search_history_id_seq TO {role}"),
        // Caper loader squishes accumulate in place per client and per account.
        format!(
            "GRANT SELECT, INSERT, UPDATE ON public.caper_squish_totals, public.user_caper_squishes TO {role}"
        ),
        format!(
            "GRANT USAGE ON SEQUENCE public.spaces_id_seq, public.channels_id_seq, public.chat_sessions_id_seq, public.messages_id_seq, public.message_reaction_activity_id_seq, public.message_reactions_id_seq, public.space_members_id_seq, public.channel_members_id_seq, public.channel_joins_id_seq, public.message_pin_activity_id_seq, public.assets_id_seq, public.space_emojis_id_seq, public.space_invite_links_id_seq, public.space_invite_link_uses_id_seq TO {role}"
        ),
    ] {
        sqlx::query(sqlx::AssertSqlSafe(statement))
            .execute(pool)
            .await
            .map_err(|_| "failed to grant database access to the runtime role")?;
    }
    tracing::info!("database runtime grants applied");
    Ok(())
}

fn quote_identifier(value: &str) -> String {
    format!(r#""{}""#, value.replace('"', "\"\""))
}

#[cfg(test)]
mod tests {
    use super::*;
    use sqlx::Executor;
    use uuid::Uuid;

    #[test]
    fn non_loopback_database_requires_verified_tls_unless_explicitly_allowed() {
        let url = "postgres://user:password@postgres:5432/caperchat?sslmode=disable";

        assert!(matches!(
            connect_options_with(url, false).unwrap().get_ssl_mode(),
            PgSslMode::VerifyFull
        ));
        assert!(matches!(
            connect_options_with(url, true).unwrap().get_ssl_mode(),
            PgSslMode::Disable
        ));
        assert!(matches!(
            connect_options_with(
                "postgres://user:password@hosted.example/caperchat?sslmode=disable",
                true
            )
            .unwrap()
            .get_ssl_mode(),
            PgSslMode::VerifyFull
        ));
    }

    #[test]
    fn pool_size_defaults_to_five_and_rejects_invalid_overrides() {
        assert_eq!(max_connections_from(None), Ok(10));
        assert_eq!(max_connections_from(Some(" ")), Ok(10));
        assert_eq!(max_connections_from(Some("12")), Ok(12));
        assert_eq!(max_connections_from(Some(" 100 ")), Ok(100));
        for invalid in ["0", "101", "-1", "1.5", "many"] {
            assert!(max_connections_from(Some(invalid)).is_err(), "{invalid}");
        }
    }

    #[test]
    fn embedded_migration_versions_are_unique_and_increasing() {
        let versions: Vec<_> = sqlx::migrate!("./migrations")
            .iter()
            .map(|migration| migration.version)
            .collect();
        assert!(
            versions.windows(2).all(|pair| pair[0] < pair[1]),
            "migration versions must be unique and increasing: {versions:?}"
        );
    }

    #[test]
    fn runtime_role_is_quoted_as_a_postgres_identifier() {
        assert_eq!(quote_identifier("caper-runtime"), r#""caper-runtime""#);
        assert_eq!(quote_identifier("quoted\"role"), r#""quoted""role""#);
    }

    #[sqlx::test(migrations = false)]
    #[ignore = "requires disposable Postgres DATABASE_URL"]
    async fn dm_migrations_upgrade_channel_joining_without_rewriting_history(pool: PgPool) {
        let mut before = sqlx::migrate!("./migrations");
        before.migrations = std::borrow::Cow::Owned(
            before
                .iter()
                .filter(|migration| migration.version < 202610030001)
                .cloned()
                .collect(),
        );
        before.run(&pool).await.unwrap();
        let ledger: Vec<(i64, Vec<u8>)> =
            sqlx::query_as("SELECT version, checksum FROM _sqlx_migrations ORDER BY version")
                .fetch_all(&pool)
                .await
                .unwrap();
        assert_eq!(ledger.last().unwrap().0, 202610010001);
        pool.execute(
            "INSERT INTO users(external_id) VALUES('upgrade-owner'),('upgrade-peer');
             INSERT INTO spaces(external_id,name,owner_id)
                SELECT 'upgrade-space','Retained space',id FROM users WHERE external_id='upgrade-owner';
             INSERT INTO channels(external_id,space_id,name,last_seq)
                SELECT 'upgrade-room',id,'general',1 FROM spaces WHERE external_id='upgrade-space';
             INSERT INTO channel_joins(channel_id,user_id)
                SELECT c.id,u.id FROM channels c,users u
                WHERE c.external_id='upgrade-room' AND u.external_id='upgrade-owner';
             INSERT INTO space_invitations(space_id,user_id,status)
                SELECT s.id,u.id,'pending' FROM spaces s,users u
                WHERE s.external_id='upgrade-space' AND u.external_id='upgrade-peer';
             INSERT INTO chat_sessions(external_id,token_hash,name)
                VALUES('upgrade-chat',decode('01','hex'),'Retained author');
             INSERT INTO chat_sessions(external_id,token_hash,user_id,name)
                SELECT 'upgrade-account-chat',decode('03','hex'),id,'Retained owner'
                FROM users WHERE external_id='upgrade-owner';
             INSERT INTO messages(external_id,channel_id,session_id,client_message_id,request_hash,channel_seq,payload)
                SELECT 'upgrade-msg',c.id,s.id,'00000000-0000-4000-8000-000000000001',decode('02','hex'),1,
                    '{\"content\":{\"text\":\"Retained message\"}}'::jsonb
                FROM channels c,chat_sessions s
                WHERE c.external_id='upgrade-room' AND s.external_id='upgrade-chat';
             INSERT INTO messages(external_id,channel_id,session_id,client_message_id,request_hash,channel_seq,payload)
                SELECT 'upgrade-account-msg',c.id,s.id,'00000000-0000-4000-8000-000000000002',decode('04','hex'),2,
                    '{\"content\":{\"text\":\"Account message\"}}'::jsonb
                FROM channels c,chat_sessions s
                WHERE c.external_id='upgrade-room' AND s.external_id='upgrade-account-chat';",
        )
        .await
        .unwrap();
        let after = sqlx::migrate!("./migrations");
        after.run(&pool).await.unwrap();
        after.run(&pool).await.unwrap();
        assert_eq!(
            sqlx::query_as::<_, (i64, Vec<u8>)>(
                "SELECT version,checksum FROM _sqlx_migrations WHERE version < 202610030001 ORDER BY version",
            )
            .fetch_all(&pool)
            .await
            .unwrap(),
            ledger,
            "applied versions and checksums must not change",
        );
        assert_eq!(
            sqlx::query_scalar::<_, String>(
                "SELECT payload->'content'->>'text' FROM messages WHERE external_id='upgrade-msg'",
            )
            .fetch_one(&pool)
            .await
            .unwrap(),
            "Retained message",
        );
        // Backfill populates messages.user_id for account messages and leaves legacy guests NULL.
        assert_eq!(
            sqlx::query_scalar::<_, Option<i64>>(
                "SELECT user_id FROM messages WHERE external_id='upgrade-msg'",
            )
            .fetch_one(&pool)
            .await
            .unwrap(),
            None,
        );
        assert_eq!(
            sqlx::query_scalar::<_, Option<i64>>(
                "SELECT user_id FROM messages WHERE external_id='upgrade-account-msg'",
            )
            .fetch_one(&pool)
            .await
            .unwrap(),
            Some(
                sqlx::query_scalar::<_, i64>(
                    "SELECT id FROM users WHERE external_id='upgrade-owner'",
                )
                .fetch_one(&pool)
                .await
                .unwrap(),
            ),
        );
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM channel_joins")
                .fetch_one(&pool)
                .await
                .unwrap(),
            1,
        );
        assert_eq!(
            sqlx::query_scalar::<_, i64>(
                "SELECT count(*) FROM space_invitations WHERE status='pending'",
            )
            .fetch_one(&pool)
            .await
            .unwrap(),
            1,
        );
        pool.execute(
            "INSERT INTO channels(external_id,name,private) VALUES('upgrade-dm','Direct',true)",
        )
        .await
        .unwrap();
        // The unused SNS-era tables are gone; their replacements exist and are empty.
        assert_eq!(
            sqlx::query_as::<_, (Option<String>, i64)>(
                "SELECT to_regclass('public.push_devices')::text, count(*) FROM notification_devices",
            )
            .fetch_one(&pool)
            .await
            .unwrap(),
            (None, 0),
        );
    }

    #[tokio::test]
    #[ignore = "requires disposable Postgres DATABASE_URL"]
    async fn migrations_pin_public_despite_username_schema_and_database_search_path() {
        let base_url =
            std::env::var("DATABASE_URL").expect("DATABASE_URL must point at disposable Postgres");
        let admin_options = PgConnectOptions::from_str(&base_url).unwrap();
        let admin = PgPoolOptions::new()
            .max_connections(1)
            .connect_with(admin_options.clone())
            .await
            .unwrap();
        let database = format!("caper_migration_{}", Uuid::new_v4().simple());
        let runtime_role = format!("caper_runtime_{}", Uuid::new_v4().simple());
        admin
            .execute(sqlx::AssertSqlSafe(format!(
                r#"CREATE DATABASE "{database}""#
            )))
            .await
            .unwrap();
        admin
            .execute(sqlx::AssertSqlSafe(format!(
                r#"CREATE ROLE "{runtime_role}""#
            )))
            .await
            .unwrap();

        let migration_options = admin_options.clone().database(&database);
        let setup = PgPoolOptions::new()
            .max_connections(1)
            .connect_with(migration_options.clone())
            .await
            .unwrap();
        let username_schema: String = sqlx::query_scalar("SELECT quote_ident(current_user)")
            .fetch_one(&setup)
            .await
            .unwrap();
        setup
            .execute(sqlx::AssertSqlSafe(format!(
                "CREATE SCHEMA {username_schema}"
            )))
            .await
            .unwrap();
        setup.execute("CREATE SCHEMA custom").await.unwrap();
        setup.close().await;

        // The default "$user", public path would create tables in the user schema.
        migrate_database_with(migration_options.clone(), Some(&runtime_role))
            .await
            .unwrap();
        let verify = PgPoolOptions::new()
            .max_connections(1)
            .connect_with(migration_options.clone())
            .await
            .unwrap();
        let locations: Vec<(String, String)> = sqlx::query_as(
            "SELECT schemaname, tablename FROM pg_tables
             WHERE tablename IN ('users', '_sqlx_migrations')
             ORDER BY tablename, schemaname",
        )
        .fetch_all(&verify)
        .await
        .unwrap();
        assert_eq!(
            locations,
            vec![
                ("public".into(), "_sqlx_migrations".into()),
                ("public".into(), "users".into()),
            ]
        );
        for (object, privilege) in [
            ("public.users", "SELECT"),
            ("public.users", "INSERT"),
            ("public.users", "UPDATE"),
            ("public.auth_email_challenges", "DELETE"),
            ("public.account_sessions", "DELETE"),
            ("public.space_members", "UPDATE"),
            ("public.channel_joins", "UPDATE"),
            ("public.message_reactions", "UPDATE"),
            ("public.message_versions", "SELECT"),
            ("public.message_versions", "INSERT"),
            ("public.notification_devices", "UPDATE"),
            ("public.notification_overrides", "INSERT"),
            ("public.notification_inbox_reads", "SELECT"),
            ("public.notification_inbox_reads", "INSERT"),
            ("public.notification_inbox_reads", "UPDATE"),
            ("public.notification_voice_sources", "SELECT"),
            ("public.voice_notification_state", "SELECT"),
            ("public.voice_notification_state", "INSERT"),
            ("public.voice_notification_state", "UPDATE"),
            ("public.notification_jobs", "DELETE"),
            ("public.notification_deliveries", "DELETE"),
            ("public.notification_retractions", "INSERT"),
            ("public.notification_retractions", "DELETE"),
            ("public.feedback_team", "SELECT"),
            ("public.feedback_reports", "SELECT"),
            ("public.feedback_reports", "INSERT"),
            ("public.feedback_reports", "UPDATE"),
            ("public.channel_reads", "UPDATE"),
            ("public.thread_reads", "SELECT"),
            ("public.thread_reads", "INSERT"),
            ("public.thread_reads", "UPDATE"),
            ("public.scheduled_messages", "SELECT"),
            ("public.scheduled_messages", "INSERT"),
            ("public.scheduled_messages", "UPDATE"),
            ("public.space_roles", "UPDATE"),
            ("public.space_member_roles", "UPDATE"),
            ("public.channel_overwrites", "UPDATE"),
            ("public.space_audit_log", "INSERT"),
        ] {
            assert!(
                sqlx::query_scalar::<_, bool>("SELECT has_table_privilege($1, $2, $3)")
                    .bind(&runtime_role)
                    .bind(object)
                    .bind(privilege)
                    .fetch_one(&verify)
                    .await
                    .unwrap(),
                "{runtime_role} lacks {privilege} on {object}"
            );
        }
        for privilege in ["UPDATE", "DELETE"] {
            assert!(
                !sqlx::query_scalar::<_, bool>("SELECT has_table_privilege($1, $2, $3)")
                    .bind(&runtime_role)
                    .bind("public.message_versions")
                    .bind(privilege)
                    .fetch_one(&verify)
                    .await
                    .unwrap(),
                "retained message versions must be append-only for {runtime_role}"
            );
        }
        for object in [
            "public.notification_devices",
            "public.notification_settings",
            "public.notification_overrides",
            "public.notifications",
            "public.notification_inbox_reads",
            "public.feedback_team",
            "public.feedback_reports",
            "public.channel_reads",
            "public.thread_reads",
            "public.scheduled_messages",
            "public.space_roles",
            "public.space_member_roles",
            "public.channel_overwrites",
            "public.space_audit_log",
        ] {
            assert!(
                !sqlx::query_scalar::<_, bool>("SELECT has_table_privilege($1, $2, 'DELETE')")
                    .bind(&runtime_role)
                    .bind(object)
                    .fetch_one(&verify)
                    .await
                    .unwrap(),
                "{object} is revoked or updated in place, never deleted"
            );
        }
        for privilege in ["INSERT", "UPDATE"] {
            assert!(
                !sqlx::query_scalar::<_, bool>("SELECT has_table_privilege($1, $2, $3)")
                    .bind(&runtime_role)
                    .bind("public.feedback_team")
                    .bind(privilege)
                    .fetch_one(&verify)
                    .await
                    .unwrap(),
                "only operators change the feedback team"
            );
        }
        assert!(
            sqlx::query_scalar::<_, bool>(
                "SELECT has_function_privilege($1, 'public.feedback_access(bigint,bigint)', 'EXECUTE')"
            )
            .bind(&runtime_role)
            .fetch_one(&verify)
            .await
            .unwrap()
        );
        assert!(
            sqlx::query_scalar::<_, bool>("SELECT has_sequence_privilege($1, $2, $3)")
                .bind(&runtime_role)
                .bind("public.users_id_seq")
                .bind("USAGE")
                .fetch_one(&verify)
                .await
                .unwrap()
        );
        let user_id: i64 = sqlx::query_scalar(
            "INSERT INTO public.users (external_id) VALUES ('migration-rerun-data') RETURNING id",
        )
        .fetch_one(&verify)
        .await
        .unwrap();
        // Exclude public entirely for the second connection and shadow users.
        // Migration must still reuse the public ledger; runtime must target public.users.
        sqlx::query("CREATE TABLE custom.users (id bigint)")
            .execute(&verify)
            .await
            .unwrap();
        verify
            .execute(sqlx::AssertSqlSafe(format!(
                r#"ALTER DATABASE "{database}" SET search_path TO custom"#
            )))
            .await
            .unwrap();
        let ledger_entries: i64 =
            sqlx::query_scalar("SELECT count(*) FROM public._sqlx_migrations")
                .fetch_one(&verify)
                .await
                .unwrap();
        verify.close().await;

        migrate_database_with(migration_options, Some(&runtime_role))
            .await
            .unwrap();
        let verify = PgPoolOptions::new()
            .max_connections(1)
            .connect_with(admin_options.database(&database))
            .await
            .unwrap();
        assert_eq!(
            sqlx::query_scalar::<_, String>("SELECT current_schema()")
                .fetch_one(&verify)
                .await
                .unwrap(),
            "custom"
        );
        let profile = crate::accounts::set_profile(&verify, user_id, "schema_test", "Schema Test")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(profile.username.as_deref(), Some("schema_test"));
        assert_eq!(
            sqlx::query_scalar::<_, i64>(
                "SELECT count(*) FROM pg_tables WHERE tablename = '_sqlx_migrations' AND schemaname <> 'public'",
            )
            .fetch_one(&verify)
            .await
            .unwrap(),
            0
        );
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM public._sqlx_migrations")
                .fetch_one(&verify)
                .await
                .unwrap(),
            ledger_entries
        );
        assert_eq!(
            sqlx::query_scalar::<_, i64>(
                "SELECT count(*) FROM public.users WHERE external_id = 'migration-rerun-data'",
            )
            .fetch_one(&verify)
            .await
            .unwrap(),
            1
        );
        verify.close().await;

        admin
            .execute(sqlx::AssertSqlSafe(format!(
                r#"DROP DATABASE "{database}""#
            )))
            .await
            .unwrap();
        admin
            .execute(sqlx::AssertSqlSafe(format!(
                r#"DROP ROLE "{runtime_role}""#
            )))
            .await
            .unwrap();
    }
}
