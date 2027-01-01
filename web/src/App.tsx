import { useCallback, useEffect, useRef, useState } from "react";
import {
  Backstage,
  Breadcrumb,
  Button,
  Card,
  CyclingGreeting,
  Dialog,
  Field,
  IconButton,
  List,
  ListRow,
  Spinner,
  SuiteHeader,
  TextField,
} from "@forkable-co/ui";

// file0's brand accent (matches the suite app-switcher tile).
const ACCENT = "#7c3aed";

import { ActionIcon } from "@forkable-co/ui/icons";
import { api, ApiError, type Document, type Folder, type Kind, type Principal } from "./api";
import { ShareDialog } from "./ShareDialog";
import { t, LocalePicker } from "./i18n";

const APPS = [{ key: "file0", name: "file0", href: "/app/" }];

// When file0 runs inside the suite shell (the gateway renders it in an iframe), the
// shell already provides the suite header + app switcher; rendering our own would
// stack a second header. Detect embedding and suppress ours. Standalone file0
// (its own password login, no shell) still shows its header.
const EMBEDDED = (() => {
  try {
    return window.self !== window.top;
  } catch {
    // Cross-origin access to window.top throws — that only happens when embedded.
    return true;
  }
})();

// The suite shell's origin (the gateway), for posting it deep-link requests. When
// embedded, the parent is the gateway, which set us as the iframe src — its origin
// is the referrer. Falls back to "*" if the referrer is unavailable; the payload is
// only a document id (not sensitive) and the shell validates the sender's origin.
const SHELL_ORIGIN = (() => {
  try {
    return document.referrer ? new URL(document.referrer).origin : "*";
  } catch {
    return "*";
  }
})();

// Inside the shell, a document opens in the suite app that handles its format —
// pdf0 for PDFs, word0 for word-processing files, grid0 for spreadsheets — instead of
// downloading to the browser. We map the file's extension to an app key, then ask the
// shell to switch to it and deep-link to this document. Standalone file0 (no shell),
// or any format no app claims, keeps the plain download.
const APP_BY_EXT: Record<string, string> = {
  pdf: "pdf0",
  doc: "word0", docx: "word0", rtf: "word0", odt: "word0", txt: "word0", md: "word0",
  xls: "grid0", xlsx: "grid0", csv: "grid0", tsv: "grid0", ods: "grid0",
};
// Render a server (UTC) timestamp in the viewer's own locale and timezone, rather
// than showing the raw stored value. Falls back to the raw string if unparseable.
function formatWhen(iso: string): string {
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return iso;
  return d.toLocaleString(undefined, { dateStyle: "medium", timeStyle: "short" });
}

// The suite app that opens this document, or null if none (→ download).
function appForDoc(d: Document): string | null {
  const ext = d.title.split(".").pop()?.toLowerCase() ?? "";
  return APP_BY_EXT[ext] ?? null;
}
function openInSuiteApp(app: string, id: string) {
  window.parent.postMessage({ type: "suite:open", app, open: id }, SHELL_ORIGIN);
}

function message(e: unknown): string {
  if (e instanceof ApiError) {
    if (e.status === 403) return t("You don't have permission to do that.");
    if (e.status === 401) return t("Please sign in again.");
  }
  return e instanceof Error ? e.message : t("Something went wrong");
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
        <Spinner label={t("Loading")} />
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
      if (e instanceof ApiError && e.status === 401) setErr(t("Wrong email or password."));
      else if (e instanceof ApiError && e.status === 409)
        setErr(t("That email is already registered."));
      else if (e instanceof ApiError && e.status === 429)
        setErr(t("Too many attempts — please wait and try again."));
      else setErr(message(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="auth-wrap">
      <Card elevated className="auth-card">
        <h1>file0</h1> {/* i18n-ignore: brand wordmark */}
        <p className="muted">
          {mode === "login"
            ? t("Sign in to your document store.")
            : t("Create your organisation's document store.")}
        </p>
        <Field label={t("Email")}>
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
          <Field label={t("Your name")}>
            {(p) => (
              <TextField {...p} value={name} onChange={(e) => setName(e.target.value)} />
            )}
          </Field>
        )}
        {mode === "signup" && (
          <Field label={t("Organisation")}>
            {(p) => <TextField {...p} value={org} onChange={(e) => setOrg(e.target.value)} />}
          </Field>
        )}
        <Field label={t("Password")}>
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
          {mode === "login" ? t("Sign in") : t("Create store")}
        </Button>
        <Button
          variant="link"
          className="switch"
          onClick={() => {
            setMode(mode === "login" ? "signup" : "login");
            setErr(null);
          }}
        >
          {mode === "login"
            ? t("New here? Create an organisation")
            : t("Have an account? Sign in")}
        </Button>
      </Card>
    </div>
  );
}

type Crumb = { id: string | null; name: string };

function Browser({ email, onSignOut }: { email: string; onSignOut: () => void }) {
  const [trail, setTrail] = useState<Crumb[]>([{ id: null, name: t("Home") }]);
  const cur = trail[trail.length - 1].id;
  const [folders, setFolders] = useState<Folder[]>([]);
  const [docs, setDocs] = useState<Document[]>([]);
  const [loading, setLoading] = useState(true);
  const [err, setErr] = useState<string | null>(null);
  const [newFolderOpen, setNewFolderOpen] = useState(false);
  const [newName, setNewName] = useState("");
  const [share, setShare] = useState<{ kind: Kind; id: string; name: string } | null>(null);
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
    if (
      !window.confirm(
        t('Delete folder "{name}"? Anything inside moves to Home.', { name: f.name }),
      )
    )
      return;
    try {
      await api.deleteFolder(f.id);
      await reload();
    } catch (e) {
      setErr(message(e));
    }
  };

  const removeDoc = async (d: Document) => {
    if (!window.confirm(t('Delete "{title}"?', { title: d.title }))) return;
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
      {!EMBEDDED && (
        <SuiteHeader
          product="file0"
          apps={APPS}
          current="file0"
          user={{ name: email || t("Account") }}
          onSignOut={onSignOut}
        />
      )}
      <Backstage
        product="file0"
        accent={ACCENT}
        greeting={<CyclingGreeting />}
        sections={[{ key: "files", label: t("Files") }]}
        active="files"
      >
        <div className="toolbar">
          <Button variant="primary" onClick={() => setNewFolderOpen(true)}>
            {t("New folder")}
          </Button>
          <Button variant="ghost" onClick={() => fileInput.current?.click()}>
            {t("Upload")}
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
          {/* Standalone only: the suite shell owns the account chrome + language setting. */}
          {!EMBEDDED && <LocalePicker />}
        </div>

        <Breadcrumb
          className="crumbs"
          items={trail.map((c, i) => ({
            label: c.name,
            onClick: () => setTrail((prev) => prev.slice(0, i + 1)),
          }))}
        />

        {err && <div className="err">{err}</div>}

        {loading ? (
          <div className="empty">
            <Spinner label={t("Loading")} />
          </div>
        ) : empty ? (
          <div className="empty">
            {t("This folder is empty. Create a folder or upload a file.")}
          </div>
        ) : (
          <Card padded={false}>
            <List>
              {folders.map((f) => (
                <ListRow
                  key={f.id}
                  leading={<ActionIcon name="folder" size={18} />}
                  title={f.name}
                  onActivate={() => setTrail((prev) => [...prev, { id: f.id, name: f.name }])}
                  actions={
                    <>
                      <IconButton
                        icon={<ActionIcon name="share" size={16} />}
                        label={t("Share folder")}
                        onClick={() => setShare({ kind: "folder", id: f.id, name: f.name })}
                      />
                      <IconButton
                        icon={<ActionIcon name="delete" size={16} />}
                        label={t("Delete folder")}
                        onClick={() => void removeFolder(f)}
                      />
                    </>
                  }
                />
              ))}
              {docs.map((d) => {
                // In the shell, open in the suite app for this format; otherwise
                // (standalone, or a format no app claims) download in place.
                const app = EMBEDDED ? appForDoc(d) : null;
                const rowNav = app
                  ? { onActivate: () => openInSuiteApp(app, d.id) }
                  : { href: api.downloadUrl(d.id), linkProps: { download: true } };
                return (
                <ListRow
                  key={d.id}
                  leading={<ActionIcon name="file" size={18} />}
                  title={d.title}
                  {...rowNav}
                  meta={formatWhen(d.created_at)}
                  actions={
                    <>
                      <IconButton
                        icon={<ActionIcon name="share" size={16} />}
                        label={t("Share document")}
                        onClick={() => setShare({ kind: "document", id: d.id, name: d.title })}
                      />
                      <IconButton
                        icon={<ActionIcon name="delete" size={16} />}
                        label={t("Delete document")}
                        onClick={() => void removeDoc(d)}
                      />
                    </>
                  }
                />
                );
              })}
            </List>
          </Card>
        )}
      </Backstage>

      <Dialog
        open={newFolderOpen}
        onOpenChange={setNewFolderOpen}
        title={t("New folder")}
        footer={
          <>
            <Button variant="ghost" onClick={() => setNewFolderOpen(false)}>
              {t("Cancel")}
            </Button>
            <Button variant="primary" onClick={() => void createFolder()}>
              {t("Create")}
            </Button>
          </>
        }
      >
        <div className="dialog-body">
          <Field label={t("Folder name")}>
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
    </div>
  );
}
