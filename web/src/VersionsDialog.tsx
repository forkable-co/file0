import { useCallback, useEffect, useRef, useState } from "react";
import { Button, Dialog, IconButton, Spinner } from "@forkable-co/ui";
import { api, type Member, type Version } from "./api";

function message(e: unknown): string {
  return e instanceof Error ? e.message : "Something went wrong";
}

function fmtSize(n: number): string {
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(1)} KB`;
  return `${(n / 1024 / 1024).toFixed(1)} MB`;
}

const DownloadGlyph = () => (
  <svg width="15" height="15" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">
    <path d="M12 3v10.6l3.3-3.3 1.4 1.4L12 17.4 6.3 11.7l1.4-1.4L11 13.6V3h1zM5 19h14v2H5z" />
  </svg>
);
const RestoreGlyph = () => (
  <svg width="15" height="15" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">
    <path d="M12 5V2L7 7l5 5V8a6 6 0 1 1-6 6H4a8 8 0 1 0 8-9z" />
  </svg>
);

export function VersionsDialog({
  id,
  name,
  onClose,
  onChanged,
}: {
  id: string;
  name: string;
  onClose: () => void;
  onChanged: () => void;
}) {
  const [versions, setVersions] = useState<Version[]>([]);
  const [members, setMembers] = useState<Member[]>([]);
  const [loading, setLoading] = useState(true);
  const [err, setErr] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const fileInput = useRef<HTMLInputElement>(null);

  const load = useCallback(async () => {
    setLoading(true);
    setErr(null);
    try {
      const [v, m] = await Promise.all([api.listVersions(id), api.listMembers()]);
      setVersions(v);
      setMembers(m);
    } catch (e) {
      setErr(message(e));
    } finally {
      setLoading(false);
    }
  }, [id]);

  useEffect(() => {
    void load();
  }, [load]);

  const who = (actor: string | null) => {
    if (!actor) return "—";
    const m = members.find((x) => x.user_id === actor);
    return m ? m.display_name || m.email : "someone";
  };
  const current = versions.reduce((max, v) => Math.max(max, v.version), 0);

  const upload = async (files: FileList | null) => {
    if (!files || files.length === 0) return;
    setBusy(true);
    setErr(null);
    try {
      await api.uploadNewVersion(id, files[0]);
      await load();
      onChanged();
    } catch (e) {
      setErr(message(e));
    } finally {
      setBusy(false);
    }
  };

  const restore = async (version: number) => {
    if (!window.confirm(`Restore version ${version} as the current version?`)) return;
    setErr(null);
    try {
      await api.restoreVersion(id, version);
      await load();
      onChanged();
    } catch (e) {
      setErr(message(e));
    }
  };

  return (
    <Dialog
      open
      onOpenChange={(o) => {
        if (!o) onClose();
      }}
      title={`Versions of “${name}”`}
      size="md"
      footer={
        <Button variant="ghost" onClick={onClose}>
          Done
        </Button>
      }
    >
      <div className="dialog-body">
        {err && <div className="err">{err}</div>}
        <div className="share-add">
          <span className="muted" style={{ flex: 1 }}>
            Upload a new version — the current one is kept in history.
          </span>
          <Button variant="primary" loading={busy} onClick={() => fileInput.current?.click()}>
            Upload new version
          </Button>
          <input
            ref={fileInput}
            type="file"
            hidden
            onChange={(e) => {
              void upload(e.target.files);
              e.target.value = "";
            }}
          />
        </div>
        {loading ? (
          <Spinner label="Loading" />
        ) : (
          <div className="share-list">
            {versions.length === 0 ? (
              <p className="muted">No versions.</p>
            ) : (
              versions.map((v) => (
                <div className="share-row" key={v.version}>
                  <span className="who">
                    v{v.version}
                    {v.version === current ? " · current" : ""}
                  </span>
                  <span className="rel">
                    {fmtSize(v.byte_len)} · {who(v.actor)} · {v.created_at}
                  </span>
                  <a
                    className="ic-link"
                    href={api.versionDownloadUrl(id, v.version)}
                    download
                    title={`Download version ${v.version}`}
                    aria-label={`Download version ${v.version}`}
                  >
                    <DownloadGlyph />
                  </a>
                  {v.version !== current && (
                    <IconButton
                      icon={<RestoreGlyph />}
                      label={`Restore version ${v.version}`}
                      onClick={() => void restore(v.version)}
                    />
                  )}
                </div>
              ))
            )}
          </div>
        )}
      </div>
    </Dialog>
  );
}
