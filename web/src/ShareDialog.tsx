import { useCallback, useEffect, useState } from "react";
import { Button, Dialog, IconButton, List, ListRow, Select, Spinner } from "@forkable-co/ui";
import { ActionIcon } from "@forkable-co/ui/icons";
import { api, type Grant, type Kind, type Member } from "./api";
import { t } from "./i18n";

function message(e: unknown): string {
  return e instanceof Error ? e.message : t("Something went wrong");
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
  // Built per-render so the labels follow the active locale (a module-level
  // constant would freeze at English, evaluated before a catalog loads).
  const RELATIONS = [
    { value: "viewer", label: t("Can view") },
    { value: "editor", label: t("Can edit") },
    { value: "owner", label: t("Owner") },
  ];
  const RELATION_LABEL: Record<string, string> = {
    viewer: t("Can view"),
    editor: t("Can edit"),
    owner: t("Owner"),
  };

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
    { value: "", label: t("Choose a person…") },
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
      title={t("Share “{name}”", { name })}
      description={
        kind === "folder"
          ? t("People you add can reach everything inside this folder.")
          : undefined
      }
      footer={
        <Button variant="ghost" onClick={onClose}>
          {t("Done")}
        </Button>
      }
    >
      <div className="dialog-body">
        {err && <div className="err">{err}</div>}
        {loading ? (
          <Spinner label={t("Loading")} />
        ) : (
          <>
            <div className="share-add">
              <Select
                value={pick}
                onChange={setPick}
                options={memberOptions}
                ariaLabel={t("Person")}
              />
              <Select
                value={relation}
                onChange={setRelation}
                options={RELATIONS}
                ariaLabel={t("Access level")}
              />
              <Button variant="primary" loading={busy} disabled={!pick} onClick={() => void add()}>
                {t("Add")}
              </Button>
            </div>
            {grants.length === 0 ? (
              <p className="muted">{t("No one has been added yet.")}</p>
            ) : (
              <List className="share-list">
                {grants.map((g, i) => (
                  <ListRow
                    key={`${g.user_id}-${g.relation}-${i}`}
                    title={memberName(g.user_id)}
                    meta={RELATION_LABEL[g.relation] ?? g.relation}
                    actions={
                      <IconButton
                        icon={<ActionIcon name="remove" size={15} />}
                        label={t("Remove access")}
                        onClick={() => void remove(g)}
                      />
                    }
                  />
                ))}
              </List>
            )}
          </>
        )}
      </div>
    </Dialog>
  );
}
