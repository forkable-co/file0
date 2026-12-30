-- Advisory single-editor lease locks for live edit-in-place (content plane).
--
-- A lock on (document, format) means: one editor holds the right to write that
-- rendition until the lease expires or is released. It is advisory and scoped
-- per (document, format): a one-shot derived write to a DIFFERENT format (e.g.
-- `doc.render` producing `pdf` while someone edits `original`) is never blocked,
-- and an unlocked rendition stays writable exactly as before. The rendition PUT
-- path consults this table and refuses a write to a format another user holds a
-- live lock on (409), so a live editing session is never clobbered under it.
--
-- Leases auto-expire (`expires_at`): a crashed or vanished client never wedges a
-- document. Expired rows are ignored by every read and lazily overwritten on the
-- next acquire, so no background sweeper is needed. A holder keeps the lease by
-- re-acquiring (a heartbeat) before it elapses.
--
-- Tenant-scoped under the same RLS pattern as every table (keyed on
-- `app.tenant_id`, set per request by `zero_tenant::begin_tenant`).

create table document_locks (
    tenant_id   uuid not null references tenants (id) on delete cascade,
    document_id uuid not null,
    format      text not null,
    holder_id   uuid not null references users (id) on delete cascade,
    token       uuid not null default gen_random_uuid(),
    acquired_at timestamptz not null default now(),
    expires_at  timestamptz not null,
    primary key (tenant_id, document_id, format)
);

create index document_locks_expiry_idx on document_locks (tenant_id, expires_at);

alter table document_locks enable row level security;
alter table document_locks force row level security;

create policy document_locks_tenant_isolation on document_locks
    using (tenant_id = nullif(current_setting('app.tenant_id', true), '')::uuid);
