//! Mandatory tenant-isolation test (0-contrib testing.md §2).
//!
//! Proves tenant-A data is invisible under tenant-B through the real query paths
//! (the `zero-docstore` store and the authz table), against a real Postgres as the
//! NOSUPERUSER app role. `#[ignore]` so plain `cargo test` passes with no database:
//!
//! ```sh
//! docker compose up -d
//! DATABASE_URL=postgres://file0_app:file0_app@localhost:5432/file0 \
//!   cargo test -p file0-server -- --ignored --test-threads=1
//! ```
//!
//! A superuser bypasses RLS, so the URL MUST point at the NOSUPERUSER role.

use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use uuid::Uuid;
use zero_docstore::DocStore;
use zero_tenant::begin_tenant;

type TestResult = std::result::Result<(), Box<dyn std::error::Error>>;

/// Connect as the app role, skip if there is no DB or it is a superuser (RLS would
/// not bite), and run every migration/ schema the server runs at startup.
async fn setup() -> std::result::Result<Option<PgPool>, Box<dyn std::error::Error>> {
    let url = match std::env::var("TEST_DATABASE_URL").or_else(|_| std::env::var("DATABASE_URL")) {
        Ok(u) => u,
        Err(_) => return Ok(None),
    };
    let pool = PgPoolOptions::new()
        .max_connections(5)
        .connect(&url)
        .await?;
    let is_superuser: String = sqlx::query_scalar("select current_setting('is_superuser')")
        .fetch_one(&pool)
        .await?;
    if is_superuser == "on" {
        eprintln!("skipping: RLS test needs a NOSUPERUSER role");
        return Ok(None);
    }
    sqlx::migrate!("./migrations").run(&pool).await?;
    sqlx::raw_sql(zero_auth::lockout::MIGRATION_SQL)
        .execute(&pool)
        .await?;
    sqlx::raw_sql(zero_docstore::MIGRATION_SQL)
        .execute(&pool)
        .await?;
    Ok(Some(pool))
}

async fn new_tenant(
    pool: &PgPool,
    label: &str,
) -> std::result::Result<Uuid, Box<dyn std::error::Error>> {
    let id = sqlx::query_scalar("insert into tenants (slug, name) values ($1, $2) returning id")
        .bind(format!("{label}-{}", Uuid::new_v4()))
        .bind(label)
        .fetch_one(pool)
        .await?;
    Ok(id)
}

// A document and a folder created under tenant A are invisible under tenant B,
// through the real DocStore paths — RLS alone decides visibility.
#[tokio::test]
#[ignore = "needs Postgres as the NOSUPERUSER file0_app role; run with --test-threads=1"]
async fn documents_and_folders_are_tenant_isolated() -> TestResult {
    let pool = match setup().await? {
        Some(p) => p,
        None => return Ok(()),
    };
    let store = DocStore::with_pg_blobs(pool.clone());
    let a = new_tenant(&pool, "tenant-a").await?;
    let b = new_tenant(&pool, "tenant-b").await?;

    let folder_a = store.create_folder(a, None, "A files").await?;
    let doc_a = store.create_document(a, "A.txt").await?;

    // Tenant A sees its own; tenant B sees nothing of A's.
    assert_eq!(
        store.list_folders(a, None).await?.len(),
        1,
        "A sees its folder"
    );
    assert!(
        store.list_folders(b, None).await?.is_empty(),
        "B sees no folder of A"
    );
    assert!(
        store.document(b, doc_a).await?.is_none(),
        "B cannot read A's document"
    );
    assert!(
        store.folder(b, folder_a).await?.is_none(),
        "B cannot read A's folder"
    );
    assert!(
        store.document(a, doc_a).await?.is_some(),
        "A still sees its own document"
    );
    Ok(())
}

// A bare pool connection sets no app.tenant_id: the content-plane policies must
// yield zero rows (fail-closed), not everything.
#[tokio::test]
#[ignore = "needs Postgres as the NOSUPERUSER file0_app role; run with --test-threads=1"]
async fn rls_is_fail_closed_without_a_tenant() -> TestResult {
    let pool = match setup().await? {
        Some(p) => p,
        None => return Ok(()),
    };
    let store = DocStore::with_pg_blobs(pool.clone());
    let a = new_tenant(&pool, "fc").await?;
    store.create_document(a, "doc").await?;

    let docs: i64 = sqlx::query_scalar("select count(*) from documents")
        .fetch_one(&pool)
        .await?;
    assert_eq!(docs, 0, "no tenant set must expose no rows (fail-closed)");
    Ok(())
}

// The authz tuple table is a tenant resource: a grant written in one tenant is
// invisible under another, so sharing can never leak across tenants.
#[tokio::test]
#[ignore = "needs Postgres as the NOSUPERUSER file0_app role; run with --test-threads=1"]
async fn relationship_grants_are_tenant_isolated() -> TestResult {
    let pool = match setup().await? {
        Some(p) => p,
        None => return Ok(()),
    };
    let a = new_tenant(&pool, "rel-a").await?;
    let b = new_tenant(&pool, "rel-b").await?;
    add_grant(&pool, a).await?;
    add_grant(&pool, b).await?;
    assert_eq!(grant_count(&pool, a).await?, 1, "A sees only its own grant");
    assert_eq!(grant_count(&pool, b).await?, 1, "B sees only its own grant");
    Ok(())
}

async fn add_grant(pool: &PgPool, tenant: Uuid) -> TestResult {
    let mut tx = begin_tenant(pool, tenant).await?;
    sqlx::query(
        "insert into relationships \
         (tenant_id, object_type, object_id, relation, subject_type, subject_id) \
         values ($1, 'document', $2, 'owner', 'user', $3)",
    )
    .bind(tenant)
    .bind(Uuid::new_v4())
    .bind(Uuid::new_v4())
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

async fn grant_count(
    pool: &PgPool,
    tenant: Uuid,
) -> std::result::Result<i64, Box<dyn std::error::Error>> {
    let mut tx = begin_tenant(pool, tenant).await?;
    let n: i64 = sqlx::query_scalar("select count(*) from relationships")
        .fetch_one(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(n)
}

// The edit lease-lock (migration 0003) is single-editor per (document, format): a
// second user is refused while the lease is live, a different format is independent,
// an expired lease can be taken over, and a lock never leaks across tenants. These
// statements mirror `routes::locks`; the crate is a binary, so they are restated
// here to prove the table + the ON CONFLICT predicate against real RLS.
#[tokio::test]
#[ignore = "needs Postgres as the NOSUPERUSER file0_app role; run with --test-threads=1"]
async fn edit_locks_are_single_editor_and_expire() -> TestResult {
    let pool = match setup().await? {
        Some(p) => p,
        None => return Ok(()),
    };
    let store = DocStore::with_pg_blobs(pool.clone());
    let a = new_tenant(&pool, "lock-a").await?;
    let b = new_tenant(&pool, "lock-b").await?;
    let u1 = new_user(&pool, "u1").await?;
    let u2 = new_user(&pool, "u2").await?;
    let doc = store.create_document(a, "contract").await?;

    assert!(acquire(&pool, a, doc, "pdf", u1).await?, "u1 acquires pdf");
    assert!(
        !acquire(&pool, a, doc, "pdf", u2).await?,
        "u2 is refused while u1 holds a live lease"
    );
    assert!(
        acquire(&pool, a, doc, "pdf", u1).await?,
        "u1 refreshes its own lease"
    );
    assert!(
        acquire(&pool, a, doc, "original", u2).await?,
        "a different format is an independent lock"
    );

    expire(&pool, a, doc, "pdf").await?;
    assert!(
        acquire(&pool, a, doc, "pdf", u2).await?,
        "u2 takes over an expired lease"
    );

    assert_eq!(lock_count(&pool, b).await?, 0, "B sees no lock of A");
    assert_eq!(lock_count(&pool, a).await?, 2, "A holds pdf + original");

    release(&pool, a, doc, "pdf", u1).await?;
    assert_eq!(
        lock_count(&pool, a).await?,
        2,
        "releasing a lock you do not hold is a no-op"
    );
    release(&pool, a, doc, "pdf", u2).await?;
    assert_eq!(lock_count(&pool, a).await?, 1, "u2 released pdf");
    Ok(())
}

async fn new_user(
    pool: &PgPool,
    label: &str,
) -> std::result::Result<Uuid, Box<dyn std::error::Error>> {
    let id = sqlx::query_scalar(
        "insert into users (email, display_name) values ($1, $2) returning id",
    )
    .bind(format!("{label}-{}@lock.test", Uuid::new_v4()))
    .bind(label)
    .fetch_one(pool)
    .await?;
    Ok(id)
}

// Acquire/refresh, mirroring `routes::locks::acquire`: true if the caller holds the
// lock afterwards, false if another user holds a live lease.
async fn acquire(
    pool: &PgPool,
    tenant: Uuid,
    doc: Uuid,
    format: &str,
    holder: Uuid,
) -> std::result::Result<bool, Box<dyn std::error::Error>> {
    let mut tx = begin_tenant(pool, tenant).await?;
    let token: Option<Uuid> = sqlx::query_scalar(
        "insert into document_locks (tenant_id, document_id, format, holder_id, expires_at)
         values ($1, $2, $3, $4, now() + make_interval(secs => 60))
         on conflict (tenant_id, document_id, format) do update
            set holder_id = excluded.holder_id,
                token = gen_random_uuid(),
                acquired_at = now(),
                expires_at = excluded.expires_at
            where document_locks.holder_id = excluded.holder_id
               or document_locks.expires_at <= now()
         returning token",
    )
    .bind(tenant)
    .bind(doc)
    .bind(format)
    .bind(holder)
    .fetch_optional(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(token.is_some())
}

async fn expire(pool: &PgPool, tenant: Uuid, doc: Uuid, format: &str) -> TestResult {
    let mut tx = begin_tenant(pool, tenant).await?;
    sqlx::query(
        "update document_locks set expires_at = now() - make_interval(secs => 1)
         where document_id = $1 and format = $2",
    )
    .bind(doc)
    .bind(format)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

async fn release(pool: &PgPool, tenant: Uuid, doc: Uuid, format: &str, holder: Uuid) -> TestResult {
    let mut tx = begin_tenant(pool, tenant).await?;
    sqlx::query(
        "delete from document_locks where document_id = $1 and format = $2 and holder_id = $3",
    )
    .bind(doc)
    .bind(format)
    .bind(holder)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

async fn lock_count(
    pool: &PgPool,
    tenant: Uuid,
) -> std::result::Result<i64, Box<dyn std::error::Error>> {
    let mut tx = begin_tenant(pool, tenant).await?;
    let n: i64 = sqlx::query_scalar("select count(*) from document_locks")
        .fetch_one(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(n)
}
