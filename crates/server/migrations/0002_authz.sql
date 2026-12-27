-- ReBAC relationship tuples for per-folder/document sharing (zero-authz).
--
-- A tuple means: on object (object_type, object_id), subject (subject_type,
-- subject_id) holds `relation`. `subject_type = 'user'` is a direct grant; any
-- other subject_type is an object reference (e.g. a document's 'folder' parent),
-- which the policy follows for inheritance. Tenant-scoped under the same RLS
-- pattern as every table, so grants never leak across tenants.

create table relationships (
    tenant_id    uuid not null references tenants (id) on delete cascade,
    object_type  text not null,
    object_id    uuid not null,
    relation     text not null,
    subject_type text not null,
    subject_id   uuid not null,
    created_at   timestamptz not null default now(),
    primary key (tenant_id, object_type, object_id, relation, subject_type, subject_id)
);

create index relationships_subject_idx on relationships (tenant_id, subject_type, subject_id);
create index relationships_object_idx on relationships (tenant_id, object_type, object_id);

alter table relationships enable row level security;
alter table relationships force row level security;

create policy relationships_tenant_isolation on relationships
    using (tenant_id = nullif(current_setting('app.tenant_id', true), '')::uuid);
