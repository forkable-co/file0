-- Runs once on first database init (as the superuser POSTGRES_USER).
--
-- Postgres superusers BYPASS row-level security, so the application must NOT
-- connect as the superuser or tenant isolation is silently void. This creates the
-- NOSUPERUSER role the app connects as; RLS is enforced for it.

create role file0_app with login password 'file0_app' nosuperuser;

-- It runs the migrations and owns the resulting tables; FORCE RLS (set in the
-- migrations and the shared schemas) keeps even the owner subject to the policies.
grant all on schema public to file0_app;
grant create on database file0 to file0_app;
