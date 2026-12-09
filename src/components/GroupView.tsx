import { useCallback, useEffect, useState } from "react";
import { coverUrl } from "../lib/api";
import { groupsApi, groupsChanged, memberLabel, typeLabel, type GroupDetail, type GroupSummary, type GroupType, type Member } from "../lib/groups";
import { isTamil } from "./Cover";
import { CombineAudiobooks } from "./SelectionPanel";

type Props = {
  groupId: number;
  dataDir: string | undefined;
  selectedId: number | null;
  onSelect: (id: number) => void;
  onOpen: (id: number, kind: string) => void;
  /** The group was removed or merged away. */
  onGone: () => void;
  onRenamed: (name: string) => void;
  /** Its audiobook files were combined into this one audiobook. */
  onCombined?: (itemId: number) => void;
};

/** One series or magazine: its books in order, with editing. */
export function GroupView({ groupId, dataDir, selectedId, onSelect, onOpen, onGone, onRenamed, onCombined }: Props) {
  const [combining, setCombining] = useState(false);
  const [g, setG] = useState<GroupDetail | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [editing, setEditing] = useState(false);
  const [name, setName] = useState("");
  const [type, setType] = useState<GroupType>("series");
  const [picked, setPicked] = useState<Set<number>>(new Set());
  const [dragging, setDragging] = useState<number | null>(null);
  const [others, setOthers] = useState<GroupSummary[] | null>(null);
  const [confirmRemove, setConfirmRemove] = useState(false);

  const load = useCallback(() => {
    groupsApi
      .get(groupId)
      .then((d) => {
        setG(d);
        setName(d.name);
        setType(d.type);
      })
      .catch((e) => setError(String(e)));
  }, [groupId]);
  useEffect(() => {
    load();
    setPicked(new Set());
    setEditing(false);
    setOthers(null);
    setConfirmRemove(false);
  }, [load]);

  const run = async (f: () => Promise<unknown>) => {
    try {
      setError(null);
      await f();
      groupsChanged();
      load();
    } catch (e) {
      setError(String(e));
    }
  };

  if (!g) return <div className="group-view" aria-busy="true">{error && <p className="error-text">{error}</p>}</div>;

  const reorderTo = (from: number, to: number) => {
    if (from === to) return;
    const list = [...g.members];
    const [m] = list.splice(from, 1);
    list.splice(to, 0, m);
    setG({ ...g, members: list.map((x, i) => ({ ...x, position: i + 1, issueDate: null })) });
    run(() => groupsApi.reorder(g.id, list.map((x) => x.itemId)));
  };
  const toggle = (id: number) =>
    setPicked((p) => {
      const n = new Set(p);
      if (n.has(id)) n.delete(id);
      else n.add(id);
      return n;
    });
  const pickedIds = [...picked];

  return (
    <div className="group-view">
      <header className="group-head">
        {editing ? (
          <form
            className="group-edit"
            onSubmit={(e) => {
              e.preventDefault();
              run(async () => {
                await groupsApi.update(g.id, name, type);
                onRenamed(name.trim());
                setEditing(false);
              });
            }}
          >
            <input className="input" value={name} onChange={(e) => setName(e.target.value)} aria-label="Group name" autoFocus />
            <select className="select" value={type} onChange={(e) => setType(e.target.value as GroupType)} aria-label="Group type">
              <option value="series">Series (ordered by number)</option>
              <option value="magazine">Magazine (ordered by issue date)</option>
            </select>
            <button type="submit" className="btn btn-primary btn-sm">
              Save
            </button>
            <button type="button" className="btn btn-ghost btn-sm" onClick={() => setEditing(false)}>
              Cancel
            </button>
          </form>
        ) : (
          <>
            <div>
              <div className="group-kind">
                {typeLabel(g.type)} · {g.members.length} {g.type === "magazine" ? "issues" : "books"}
                {g.status === "suggested" ? " · suggestion" : ""}
              </div>
            </div>
            <div className="group-actions">
              {g.status === "suggested" && (
                <button type="button" className="btn btn-primary btn-sm" onClick={() => run(() => groupsApi.accept([g.id]))}>
                  Accept group
                </button>
              )}
              <button type="button" className="btn btn-sm" onClick={() => setEditing(true)}>
                Edit
              </button>
              <button
                type="button"
                className="btn btn-sm"
                onClick={() => groupsApi.list(undefined, undefined).then((l) => setOthers(l.filter((x) => x.id !== g.id && x.status === "accepted")))}
              >
                Merge into…
              </button>
              {confirmRemove ? (
                <>
                  <span className="muted-text">Remove this group? The books stay in your library.</span>
                  <button
                    type="button"
                    className="btn btn-danger btn-sm"
                    onClick={() =>
                      groupsApi
                        .remove(g.id)
                        .then(() => {
                          groupsChanged();
                          onGone();
                        })
                        .catch((e) => setError(String(e)))
                    }
                  >
                    Remove group
                  </button>
                  <button type="button" className="btn btn-ghost btn-sm" onClick={() => setConfirmRemove(false)}>
                    Keep
                  </button>
                </>
              ) : (
                <button type="button" className="btn btn-ghost btn-sm" onClick={() => setConfirmRemove(true)}>
                  Remove group
                </button>
              )}
            </div>
          </>
        )}
      </header>
      {others && (
        <div className="banner">
          <span>Merge "{g.name}" into:</span>
          <select
            className="select"
            defaultValue=""
            aria-label="Group to merge into"
            onChange={(e) => {
              const target = Number(e.target.value);
              if (!target) return;
              groupsApi
                .merge(target, [g.id])
                .then(() => {
                  groupsChanged();
                  onGone();
                })
                .catch((err) => setError(String(err)));
            }}
          >
            <option value="">Choose a group…</option>
            {others.map((o) => (
              <option key={o.id} value={o.id}>
                {o.name} ({typeLabel(o.type)}, {o.count})
              </option>
            ))}
          </select>
          <button type="button" className="btn btn-ghost btn-sm" onClick={() => setOthers(null)}>
            Cancel
          </button>
        </div>
      )}
      {g.members.length > 1 && g.members.every((m) => m.kind === "audiobook") && (
        <div className="banner combine-banner">
          {combining ? (
            <CombineAudiobooks
              items={g.members.map((m) => ({ id: m.itemId, kind: m.kind, title: m.title }))}
              defaultTitle={g.name}
              onDone={(id) => {
                setCombining(false);
                onCombined?.(id);
              }}
              onCancel={() => setCombining(false)}
            />
          ) : (
            <>
              <span>
                These are separate audio files. To play them straight through as one audiobook, and link it to its ebook, combine them.
              </span>
              <button type="button" className="btn btn-primary btn-sm" onClick={() => setCombining(true)}>
                Combine into one audiobook
              </button>
            </>
          )}
        </div>
      )}
      {picked.size > 0 && (
        <SelectionBar
          count={picked.size}
          onRemove={() => run(() => groupsApi.removeMembers(g.id, pickedIds).then(() => setPicked(new Set())))}
          onSplit={(newName) => run(() => groupsApi.split(g.id, pickedIds, newName).then(() => setPicked(new Set())))}
          onClear={() => setPicked(new Set())}
        />
      )}
      {error && <p className="error-text">{error}</p>}
      <p className="hint-text">Drag books to change the order. Select books to remove them or move them to a new group.</p>
      <ol className="member-list">
        {g.members.map((m, i) => (
          <li
            key={m.itemId}
            className={`member${dragging === i ? " dragging" : ""}`}
            draggable
            onDragStart={(e) => {
              setDragging(i);
              e.dataTransfer.effectAllowed = "move";
            }}
            onDragEnd={() => setDragging(null)}
            onDragOver={(e) => e.preventDefault()}
            onDrop={(e) => {
              e.preventDefault();
              if (dragging !== null) reorderTo(dragging, i);
              setDragging(null);
            }}
            aria-selected={m.itemId === selectedId}
          >
            <span className="drag-handle" aria-hidden="true">⋮⋮</span>
            <input type="checkbox" checked={picked.has(m.itemId)} onChange={() => toggle(m.itemId)} aria-label={`Select ${m.title}`} />
            <PlaceField member={m} type={g.type} onSave={(pos, date) => run(() => groupsApi.setMember(g.id, m.itemId, pos, date))} />
            <button type="button" className="member-book" onClick={() => onSelect(m.itemId)} onDoubleClick={() => onOpen(m.itemId, m.kind)}>
              <span className="member-thumb" style={m.cover ? { backgroundImage: `url("${coverUrl(dataDir, m.cover)}")` } : undefined} />
              <span className="member-text">
                <span className="member-title" lang={isTamil(m.title) ? "ta" : undefined}>
                  {m.title}
                </span>
                <span className="member-sub">{[m.authors, m.format.toUpperCase()].filter(Boolean).join(" · ")}</span>
              </span>
            </button>
            <span className="member-actions">
              <button type="button" className="btn btn-ghost btn-sm" aria-label={`Move ${m.title} up`} disabled={i === 0} onClick={() => reorderTo(i, i - 1)}>
                ↑
              </button>
              <button
                type="button"
                className="btn btn-ghost btn-sm"
                aria-label={`Move ${m.title} down`}
                disabled={i === g.members.length - 1}
                onClick={() => reorderTo(i, i + 1)}
              >
                ↓
              </button>
            </span>
          </li>
        ))}
      </ol>
    </div>
  );
}

function PlaceField({ member, type, onSave }: { member: Member; type: GroupType; onSave: (pos: number | null, date: string | null) => void }) {
  const [edit, setEdit] = useState(false);
  const [v, setV] = useState("");
  const label = memberLabel(member, type) || "—";
  if (!edit) {
    return (
      <button
        type="button"
        className="place"
        title={type === "magazine" ? "Set the issue date" : "Set the book number"}
        onClick={() => {
          setV(type === "magazine" ? (member.issueDate ?? "") : member.position != null ? String(member.position) : "");
          setEdit(true);
        }}
      >
        {label}
      </button>
    );
  }
  const save = () => {
    setEdit(false);
    if (type === "magazine") {
      const ok = /^\d{4}(-\d{2}(-\d{2})?)?$/.test(v.trim());
      onSave(member.position, ok ? v.trim() : null);
    } else {
      const n = parseFloat(v);
      onSave(Number.isFinite(n) ? n : null, null);
    }
  };
  return (
    <input
      className="input place-input"
      autoFocus
      value={v}
      placeholder={type === "magazine" ? "2024-05" : "3"}
      aria-label={type === "magazine" ? "Issue date, as YYYY-MM" : "Book number"}
      onChange={(e) => setV(e.target.value)}
      onBlur={save}
      onKeyDown={(e) => {
        if (e.key === "Enter") save();
        if (e.key === "Escape") setEdit(false);
      }}
    />
  );
}

function SelectionBar({ count, onRemove, onSplit, onClear }: { count: number; onRemove: () => void; onSplit: (name: string) => void; onClear: () => void }) {
  const [naming, setNaming] = useState(false);
  const [name, setName] = useState("");
  return (
    <div className="banner">
      <span>{count} selected</span>
      {naming ? (
        <form
          className="group-edit"
          onSubmit={(e) => {
            e.preventDefault();
            if (name.trim()) onSplit(name.trim());
          }}
        >
          <input className="input" autoFocus value={name} onChange={(e) => setName(e.target.value)} placeholder="New group name" aria-label="New group name" />
          <button type="submit" className="btn btn-primary btn-sm">
            Move
          </button>
        </form>
      ) : (
        <>
          <button type="button" className="btn btn-sm" onClick={() => setNaming(true)}>
            Move to a new group
          </button>
          <button type="button" className="btn btn-sm" onClick={onRemove}>
            Remove from group
          </button>
        </>
      )}
      <button type="button" className="btn btn-ghost btn-sm" onClick={onClear}>
        Clear
      </button>
    </div>
  );
}
