import { useCallback, useEffect, useRef, useState } from "react";
import {
  Button,
  Dialog,
  Field,
  IconButton,
  Spinner,
  SuiteHeader,
  TextField,
} from "@forkable-co/ui";
import { api, ApiError, type Document, type Folder, type Kind, type Principal } from "./api";
import { ShareDialog } from "./ShareDialog";
import { VersionsDialog } from "./VersionsDialog";

const APPS = [{ key: "file0", name: "file0", href: "/app/" }];

const FolderGlyph = () => (
  <svg width="18" height="18" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">
    <path d="M10 4H4a2 2 0 0 0-2 2v12a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2V8a2 2 0 0 0-2-2h-8l-2-2z" />
  </svg>
);
const FileGlyph = () => (
  <svg width="18" height="18" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">
    <path d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8l-6-6zm0 2 4 4h-4V4z" />
  </svg>
);
const TrashGlyph = () => (
  <svg width="16" height="16" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">
    <path d="M6 7h12v13a1 1 0 0 1-1 1H7a1 1 0 0 1-1-1V7zm3-3h6l1 2h4v2H4V6h4l1-2z" />
  </svg>
);
const ShareGlyph = () => (
  <svg width="16" height="16" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">
    <path d="M18 16a3 3 0 0 0-2.3 1.1l-6.1-3.1a3 3 0 0 0 0-2l6.1-3.1a3 3 0 1 0-.7-1.9l-6.1 3.1a3 3 0 1 0 0 5.8l6.1 3.1A3 3 0 1 0 18 16z" />
  </svg>
);
const HistoryGlyph = () => (
  <svg width="16" height="16" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">
    <path d="M13 3a9 9 0 1 0 8.9 10.5h-2a7 7 0 1 1-1.9-6.1L15 10h6V4l-2.3 2.3A9 9 0 0 0 13 3zm-1 5v5l4 2 .8-1.3-3.3-2V8h-1.5z" />
  </svg>
);

function message(e: unknown): string {
  if (e instanceof ApiError) {
    if (e.status === 403) return "You don't have permission to do that.";
    if (e.status === 401) return "Please sign in again.";
  }
  return e instanceof Error ? e.message : "Something went wrong";
}

export default function App() {
  // undefined = still checking the session; null = signed out.
  const [me, setMe] = useState<Principal | null | undefined>(undefined);
  const [email, setEmail] = useState("");

  useEffect(() => {
    api.me().then(setMe).catch(() => setMe(null));
  }, []);

  if (me === undefined) {
    return (
      <div className="auth-wrap">
        <Spinner label="Loading" />
      </div>
    );
  }
  if (me === null) {
    return (
      <AuthScreen
        onAuthed={(p, e) => {
          setEmail(e);
          setMe(p);
        }}
      />
    );
  }
  return (
    <Browser
      email={email}
      onSignOut={() => {
        void api.logout().finally(() => setMe(null));
      }}
    />
  );
}

function AuthScreen({ onAuthed }: { onAuthed: (p: Principal, email: string) => void }) {
  const [mode, setMode] = useState<"login" | "signup">("login");
  const [email, setEmail] = useState("");
  const [password, setPassword] = useState("");
  const [name, setName] = useState("");
  const [org, setOrg] = useState("");
  const [err, setErr] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const submit = async () => {
    setErr(null);
    setBusy(true);
    try {
      const p =
        mode === "login"
          ? await api.login(email.trim(), password)
          : await api.signup({
              email: email.trim(),
              display_name: name.trim(),
              password,
              org_name: org.trim(),
            });
      onAuthed(p, email.trim());
    } catch (e) {
      if (e instanceof ApiError && e.status === 401) setErr("Wrong email or password.");
      else if (e instanceof ApiError && e.status === 409)
        setErr("That email is already registered.");
      else if (e instanceof ApiError && e.status === 429)
        setErr("Too many attempts — please wait and try again.");
      else setErr(message(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="auth-wrap">
      <div className="auth-card">
        <h1>file0</h1>
        <p className="muted">
          {mode === "login"
            ? "Sign in to your document store."
            : "Create your organisation's document store."}
        </p>
        <Field label="Email">
          {(p) => (
            <TextField
              {...p}
              type="email"
              autoComplete="email"
              value={email}
              onChange={(e) => setEmail(e.target.value)}
            />
          )}
        </Field>
        {mode === "signup" && (
          <Field label="Your name">
            {(p) => (
              <TextField {...p} value={name} onChange={(e) => setName(e.target.value)} />
            )}
          </Field>
        )}
        {mode === "signup" && (
          <Field label="Organisation">
            {(p) => <TextField {...p} value={org} onChange={(e) => setOrg(e.target.value)} />}
          </Field>
        )}
        <Field label="Password">
          {(p) => (
            <TextField
              {...p}
              type="password"
              autoComplete={mode === "login" ? "current-password" : "new-password"}
              value={password}
              onChange={(e) => setPassword(e.target.value)}
            />
          )}
        </Field>
        {err && <div className="err">{err}</div>}
        <Button variant="primary" loading={busy} onClick={() => void submit()}>
          {mode === "login" ? "Sign in" : "Create store"}
        </Button>
        <button
          className="switch"
          onClick={() => {
            setMode(mode === "login" ? "signup" : "login");
            setErr(null);
          }}
        >
          {mode === "login"
            ? "New here? Create an organisation"
            : "Have an account? Sign in"}
        </button>
      </div>
    </div>
  );
}

type Crumb = { id: string | null; name: string };

function Browser({ email, onSignOut }: { email: string; onSignOut: () => void }) {
  const [trail, setTrail] = useState<Crumb[]>([{ id: null, name: "Home" }]);
  const cur = trail[trail.length - 1].id;
  const [folders, setFolders] = useState<Folder[]>([]);
  const [docs, setDocs] = useState<Document[]>([]);
  const [loading, setLoading] = useState(true);
  const [err, setErr] = useState<string | null>(null);
  const [newFolderOpen, setNewFolderOpen] = useState(false);
  const [newName, setNewName] = useState("");
  const [share, setShare] = useState<{ kind: Kind; id: string; name: string } | null>(null);
  const [versionsFor, setVersionsFor] = useState<{ id: string; name: string } | null>(null);
  const fileInput = useRef<HTMLInputElement>(null);

  const reload = useCallback(async () => {
    setLoading(true);
    setErr(null);
    try {
      const [f, d] = await Promise.all([api.listFolders(cur), api.listDocuments(cur)]);
      setFolders(f);
      setDocs(d);
    } catch (e) {
      setErr(message(e));
    } finally {
      setLoading(false);
    }
  }, [cur]);

  useEffect(() => {
    void reload();
  }, [reload]);

  const createFolder = async () => {
    const name = newName.trim();
    if (!name) return;
    try {
      await api.createFolder(name, cur);
      setNewFolderOpen(false);
      setNewName("");
      await reload();
    } catch (e) {
      setErr(message(e));
    }
  };

  const upload = async (files: FileList | null) => {
    if (!files) return;
    try {
      for (const file of Array.from(files)) {
        await api.uploadDocument(file, cur);
      }
      await reload();
    } catch (e) {
      setErr(message(e));
    }
  };

  const removeFolder = async (f: Folder) => {
    if (!window.confirm(`Delete folder "${f.name}"? Anything inside moves to Home.`)) return;
    try {
      await api.deleteFolder(f.id);
      await reload();
    } catch (e) {
      setErr(message(e));
    }
  };

  const removeDoc = async (d: Document) => {
    if (!window.confirm(`Delete "${d.title}"?`)) return;
    try {
      await api.deleteDocument(d.id);
      await reload();
    } catch (e) {
      setErr(message(e));
    }
  };

  const empty = folders.length === 0 && docs.length === 0;

  return (
    <div className="shell">
      <SuiteHeader
        product="file0"
        apps={APPS}
        current="file0"
        user={{ name: email || "Account" }}
        onSignOut={onSignOut}
      />
      <main className="main">
        <div className="toolbar">
          <Button variant="primary" onClick={() => setNewFolderOpen(true)}>
            New folder
          </Button>
          <Button variant="ghost" onClick={() => fileInput.current?.click()}>
            Upload
          </Button>
          <input
            ref={fileInput}
            type="file"
            multiple
            hidden
            onChange={(e) => {
              void upload(e.target.files);
              e.target.value = "";
            }}
          />
          <span className="spacer" />
        </div>

        <nav className="crumbs" aria-label="Breadcrumb">
          {trail.map((c, i) => (
            <span key={`${c.id ?? "root"}-${i}`}>
              {i > 0 && <span className="sep">/</span>}
              <button onClick={() => setTrail((t) => t.slice(0, i + 1))}>{c.name}</button>
            </span>
          ))}
        </nav>

        {err && <div className="err">{err}</div>}

        {loading ? (
          <div className="empty">
            <Spinner label="Loading" />
          </div>
        ) : empty ? (
          <div className="empty">This folder is empty. Create a folder or upload a file.</div>
        ) : (
          <div className="list">
            {folders.map((f) => (
              <div className="row clickable" key={f.id}>
                <span className="glyph">
                  <FolderGlyph />
                </span>
                <span
                  className="name"
                  role="button"
                  tabIndex={0}
                  onClick={() => setTrail((t) => [...t, { id: f.id, name: f.name }])}
                  onKeyDown={(e) => {
                    if (e.key === "Enter" || e.key === " ")
                      setTrail((t) => [...t, { id: f.id, name: f.name }]);
                  }}
                >
                  {f.name}
                </span>
                <span className="actions">
                  <IconButton
                    icon={<ShareGlyph />}
                    label="Share folder"
                    onClick={() => setShare({ kind: "folder", id: f.id, name: f.name })}
                  />
                  <IconButton
                    icon={<TrashGlyph />}
                    label="Delete folder"
                    onClick={() => void removeFolder(f)}
                  />
                </span>
              </div>
            ))}
            {docs.map((d) => (
              <div className="row" key={d.id}>
                <span className="glyph">
                  <FileGlyph />
                </span>
                <a className="name" href={api.downloadUrl(d.id)} download>
                  {d.title}
                </a>
                <span className="meta">{d.created_at}</span>
                <span className="actions">
                  <IconButton
                    icon={<HistoryGlyph />}
                    label="Version history"
                    onClick={() => setVersionsFor({ id: d.id, name: d.title })}
                  />
                  <IconButton
                    icon={<ShareGlyph />}
                    label="Share document"
                    onClick={() => setShare({ kind: "document", id: d.id, name: d.title })}
                  />
                  <IconButton
                    icon={<TrashGlyph />}
                    label="Delete document"
                    onClick={() => void removeDoc(d)}
                  />
                </span>
              </div>
            ))}
          </div>
        )}
      </main>

      <Dialog
        open={newFolderOpen}
        onOpenChange={setNewFolderOpen}
        title="New folder"
        footer={
          <>
            <Button variant="ghost" onClick={() => setNewFolderOpen(false)}>
              Cancel
            </Button>
            <Button variant="primary" onClick={() => void createFolder()}>
              Create
            </Button>
          </>
        }
      >
        <div className="dialog-body">
          <Field label="Folder name">
            {(p) => (
              <TextField
                {...p}
                value={newName}
                onChange={(e) => setNewName(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === "Enter") void createFolder();
                }}
              />
            )}
          </Field>
        </div>
      </Dialog>

      {share && (
        <ShareDialog
          kind={share.kind}
          id={share.id}
          name={share.name}
          onClose={() => setShare(null)}
        />
      )}

      {versionsFor && (
        <VersionsDialog
          id={versionsFor.id}
          name={versionsFor.name}
          onClose={() => setVersionsFor(null)}
          onChanged={() => void reload()}
        />
      )}
    </div>
  );
}
