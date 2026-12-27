import { useCallback, useEffect, useState } from "react";
import { Button, Dialog, IconButton, Select, Spinner } from "@forkable-co/ui";
import { api, type Grant, type Kind, type Member } from "./api";

const RELATIONS = [
  { value: "viewer", label: "Can view" },
  { value: "editor", label: "Can edit" },
  { value: "owner", label: "Owner" },
];
const RELATION_LABEL: Record<string, string> = {
  viewer: "Can view",
  editor: "Can edit",
  owner: "Owner",
};

const RemoveGlyph = () => (
  <svg width="15" height="15" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">
    <path d="M18.3 5.7 12 12l6.3 6.3-1.4 1.4L10.6 13.4 6.3 17.7 4.9 16.3 11.2 10 4.9 3.7 6.3 2.3 12.6 8.6 18.9 2.3z" />
  </svg>
);

function message(e: unknown): string {
  return e instanceof Error ? e.message : "Something went wrong";
}

export function ShareDialog({
  kind,
  id,
  name,
  onClose,
}: {
  kind: Kind;
  id: string;
  name: string;
  onClose: () => void;
}) {
  const [members, setMembers] = useState<Member[]>([]);
  const [grants, setGrants] = useState<Grant[]>([]);
  const [loading, setLoading] = useState(true);
  const [err, setErr] = useState<string | null>(null);
  const [pick, setPick] = useState("");
  const [relation, setRelation] = useState("viewer");
  const [busy, setBusy] = useState(false);

  const load = useCallback(async () => {
    setLoading(true);
    setErr(null);
    try {
      const [m, g] = await Promise.all([api.listMembers(), api.listGrants(kind, id)]);
      setMembers(m);
      setGrants(g);
    } catch (e) {
      setErr(message(e));
    } finally {
      setLoading(false);
    }
  }, [kind, id]);

  useEffect(() => {
    void load();
  }, [load]);

  const memberName = (uid: string) => {
    const m = members.find((x) => x.user_id === uid);
    return m ? m.display_name || m.email : uid;
  };

  const add = async () => {
    if (!pick) return;
    setBusy(true);
    setErr(null);
    try {
      await api.addGrant(kind, id, pick, relation);
      setPick("");
      await load();
    } catch (e) {
      setErr(message(e));
    } finally {
      setBusy(false);
    }
  };

  const remove = async (g: Grant) => {
    setErr(null);
    try {
      await api.removeGrant(kind, id, g.user_id, g.relation);
      await load();
    } catch (e) {
      setErr(message(e));
    }
  };

  const memberOptions = [
    { value: "", label: "Choose a person…" },
    ...members.map((m) => ({
      value: m.user_id,
      label: m.display_name ? `${m.display_name} (${m.email})` : m.email,
    })),
  ];

  return (
    <Dialog
      open
      onOpenChange={(o) => {
        if (!o) onClose();
      }}
      title={`Share “${name}”`}
      description={
        kind === "folder"
          ? "People you add can reach everything inside this folder."
          : undefined
      }
      footer={
        <Button variant="ghost" onClick={onClose}>
          Done
        </Button>
      }
    >
      <div className="dialog-body">
        {err && <div className="err">{err}</div>}
        {loading ? (
          <Spinner label="Loading" />
        ) : (
          <>
            <div className="share-add">
              <Select value={pick} onChange={setPick} options={memberOptions} ariaLabel="Person" />
              <Select
                value={relation}
                onChange={setRelation}
                options={RELATIONS}
                ariaLabel="Access level"
              />
              <Button variant="primary" loading={busy} disabled={!pick} onClick={() => void add()}>
                Add
              </Button>
            </div>
            <div className="share-list">
              {grants.length === 0 ? (
                <p className="muted">No one has been added yet.</p>
              ) : (
                grants.map((g, i) => (
                  <div className="share-row" key={`${g.user_id}-${g.relation}-${i}`}>
                    <span className="who">{memberName(g.user_id)}</span>
                    <span className="rel">{RELATION_LABEL[g.relation] ?? g.relation}</span>
                    <IconButton
                      icon={<RemoveGlyph />}
                      label="Remove access"
                      onClick={() => void remove(g)}
                    />
                  </div>
                ))
              )}
            </div>
          </>
        )}
      </div>
    </Dialog>
  );
}
