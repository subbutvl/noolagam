import { useEffect, useMemo, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { save } from "@tauri-apps/plugin-dialog";
import { nf } from "../lib/api";
import { isTamil } from "./Cover";

type Totals = { readSeconds: number; listenSeconds: number; pages: number; booksFinished: number; audiobooksFinished: number; sessions: number; daysActive: number };
type Day = { date: string; readSeconds: number; listenSeconds: number };
type Bucket = { name: string; readSeconds: number; listenSeconds: number; finished: number };
type Top = { itemId: number | null; name: string; detail: string; value: number };
type Report = {
  totals: Totals;
  streak: number;
  longestStreak: number;
  days: Day[];
  byCategory: Bucket[];
  byLanguage: Bucket[];
  byFormat: Bucket[];
  byAuthor: Bucket[];
  topAuthors: Top[];
  longestFinished: Top[];
  mostReturned: Top[];
};
type Period = "week" | "month" | "year" | "all";

const DAY = 86_400_000;
const LANG: Record<string, string> = { ta: "Tamil", en: "English", hi: "Hindi", te: "Telugu", ml: "Malayalam", kn: "Kannada" };
const iso = (d: Date) => `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;

/** Local start and end of the period, `back` periods ago. */
function rangeOf(period: Period, back: number): { from: Date; to: Date; label: string } {
  const now = new Date();
  const today = new Date(now.getFullYear(), now.getMonth(), now.getDate());
  if (period === "week") {
    const monday = new Date(today);
    monday.setDate(today.getDate() - ((today.getDay() + 6) % 7) - 7 * back);
    const end = new Date(monday);
    end.setDate(monday.getDate() + 7);
    const last = new Date(end.getTime() - DAY);
    const f = (d: Date) => d.toLocaleDateString("en-IN", { day: "numeric", month: "short" });
    return { from: monday, to: end, label: back === 0 ? "This week" : `${f(monday)} to ${f(last)}` };
  }
  if (period === "month") {
    const from = new Date(today.getFullYear(), today.getMonth() - back, 1);
    const to = new Date(from.getFullYear(), from.getMonth() + 1, 1);
    return { from, to, label: back === 0 ? "This month" : from.toLocaleDateString("en-IN", { month: "long", year: "numeric" }) };
  }
  if (period === "year") {
    const from = new Date(today.getFullYear() - back, 0, 1);
    return { from, to: new Date(from.getFullYear() + 1, 0, 1), label: back === 0 ? "This year" : String(from.getFullYear()) };
  }
  return { from: new Date(0), to: new Date(today.getTime() + DAY), label: "All time" };
}

export const hours = (secs: number) => {
  if (secs < 3600) return `${Math.round(secs / 60)} min`;
  const h = secs / 3600;
  return `${h < 10 ? h.toFixed(1) : Math.round(h)} h`;
};

function Calendar({ days, from, to }: { days: Day[]; from: Date; to: Date }) {
  const byDate = useMemo(() => new Map(days.map((d) => [d.date, d])), [days]);
  // At most the last 53 weeks; weeks start on Monday.
  const end = new Date(Math.min(to.getTime(), Date.now() + DAY) - DAY);
  let start = new Date(Math.max(from.getTime(), end.getTime() - 370 * DAY));
  start = new Date(start.getFullYear(), start.getMonth(), start.getDate() - ((start.getDay() + 6) % 7));
  const max = Math.max(1, ...days.map((d) => d.readSeconds + d.listenSeconds));
  const weeks: Date[][] = [];
  for (let d = new Date(start); d <= end; d = new Date(d.getFullYear(), d.getMonth(), d.getDate() + 1)) {
    if (weeks.length === 0 || weeks[weeks.length - 1].length === 7) weeks.push([]);
    weeks[weeks.length - 1].push(d);
  }
  return (
    <div className="cal" role="img" aria-label={`Reading and listening calendar, ${days.length} active days`}>
      {weeks.map((w, i) => (
        <div className="cal-week" key={i}>
          {w.map((d) => {
            const k = iso(d);
            const v = byDate.get(k);
            const total = v ? v.readSeconds + v.listenSeconds : 0;
            const inRange = d >= from && d < to;
            const level = total === 0 ? 0 : Math.min(4, 1 + Math.floor((total / max) * 3.999));
            const label = d.toLocaleDateString("en-IN", { weekday: "short", day: "numeric", month: "short", year: "numeric" });
            return (
              <span
                key={k}
                className={`cal-day l${level}${inRange ? "" : " out"}`}
                title={v ? `${label}: read ${hours(v.readSeconds)}, listened ${hours(v.listenSeconds)}` : `${label}: nothing`}
              />
            );
          })}
        </div>
      ))}
    </div>
  );
}

function BucketTable({ title, rows, name = (s: string) => s }: { title: string; rows: Bucket[]; name?: (s: string) => string }) {
  const max = Math.max(1, ...rows.map((r) => r.readSeconds + r.listenSeconds));
  return (
    <section className="rep-card" aria-label={title}>
      <h3>{title}</h3>
      {rows.length === 0 ? (
        <p className="muted-text">Nothing yet.</p>
      ) : (
        <table className="rep-table">
          <thead>
            <tr>
              <th scope="col">{title.replace("By ", "").replace(/^./, (c) => c.toUpperCase())}</th>
              <th scope="col">Read</th>
              <th scope="col">Listened</th>
              <th scope="col">Finished</th>
            </tr>
          </thead>
          <tbody>
            {rows.map((r) => (
              <tr key={r.name}>
                <td>
                  <span lang={isTamil(r.name) ? "ta" : undefined}>{name(r.name)}</span>
                  <span className="rep-bar" aria-hidden="true">
                    <span className="rb-read" style={{ width: `${(r.readSeconds / max) * 100}%` }} />
                    <span className="rb-listen" style={{ width: `${(r.listenSeconds / max) * 100}%` }} />
                  </span>
                </td>
                <td>{r.readSeconds ? hours(r.readSeconds) : "–"}</td>
                <td>{r.listenSeconds ? hours(r.listenSeconds) : "–"}</td>
                <td>{r.finished || "–"}</td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
    </section>
  );
}

function TopList({ title, rows, value, onOpen }: { title: string; rows: Top[]; value: (t: Top) => string; onOpen: (id: number) => void }) {
  return (
    <section className="rep-card" aria-label={title}>
      <h3>{title}</h3>
      {rows.length === 0 ? (
        <p className="muted-text">Nothing yet.</p>
      ) : (
        <ol className="rep-top">
          {rows.map((t, i) => (
            <li key={`${t.name}-${i}`}>
              {t.itemId ? (
                <button type="button" className="linkbtn" onClick={() => onOpen(t.itemId!)} lang={isTamil(t.name) ? "ta" : undefined}>
                  {t.name}
                </button>
              ) : (
                <span lang={isTamil(t.name) ? "ta" : undefined}>{t.name}</span>
              )}
              <span className="muted-text">{value(t)}</span>
            </li>
          ))}
        </ol>
      )}
    </section>
  );
}

const csvCell = (v: string | number) => {
  const s = String(v);
  return /[",\n]/.test(s) ? `"${s.replace(/"/g, '""')}"` : s;
};

function toCsv(r: Report, label: string) {
  const lines: (string | number)[][] = [["Noolagam report", label], [], ["Total", "Value"]];
  const t = r.totals;
  lines.push(
    ["Books finished", t.booksFinished],
    ["Audiobooks finished", t.audiobooksFinished],
    ["Minutes read", Math.round(t.readSeconds / 60)],
    ["Minutes listened", Math.round(t.listenSeconds / 60)],
    ["Pages read (PDF and comics)", t.pages],
    ["Days active", t.daysActive],
    ["Current streak (days)", r.streak],
    ["Longest streak (days)", r.longestStreak],
  );
  lines.push([], ["Date", "Minutes read", "Minutes listened"]);
  r.days.forEach((d) => lines.push([d.date, Math.round(d.readSeconds / 60), Math.round(d.listenSeconds / 60)]));
  const section = (title: string, rows: Bucket[]) => {
    lines.push([], [title, "Minutes read", "Minutes listened", "Finished"]);
    rows.forEach((b) => lines.push([b.name, Math.round(b.readSeconds / 60), Math.round(b.listenSeconds / 60), b.finished]));
  };
  section("Category", r.byCategory);
  section("Language", r.byLanguage);
  section("Format", r.byFormat);
  section("Author", r.byAuthor);
  lines.push([], ["Longest finished", "Kind", "Pages or seconds"]);
  r.longestFinished.forEach((x) => lines.push([x.name, x.detail, x.value]));
  lines.push([], ["Most returned to", "Kind", "Days opened"]);
  r.mostReturned.forEach((x) => lines.push([x.name, x.detail, x.value]));
  return lines.map((l) => l.map(csvCell).join(",")).join("\r\n");
}

export function ReportsView({ onOpenItem }: { onOpenItem: (id: number) => void }) {
  const [period, setPeriod] = useState<Period>("month");
  const [back, setBack] = useState(0);
  const [report, setReport] = useState<Report | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [saved, setSaved] = useState<string | null>(null);
  const range = useMemo(() => rangeOf(period, back), [period, back]);

  useEffect(() => {
    setError(null);
    invoke<Report>("get_report", {
      range: { from: Math.floor(range.from.getTime() / 1000), to: Math.floor(range.to.getTime() / 1000), tzMinutes: -new Date().getTimezoneOffset() },
    })
      .then(setReport)
      .catch((e) => setError(String(e)));
  }, [range]);

  const exportCsv = async () => {
    if (!report) return;
    const path = await save({
      title: "Export the report as CSV",
      defaultPath: `noolagam-report-${range.label.toLowerCase().replace(/[^a-z0-9]+/g, "-")}.csv`,
      filters: [{ name: "CSV", extensions: ["csv"] }],
    });
    if (!path) return;
    try {
      await invoke("save_csv", { path, contents: toCsv(report, range.label) });
      setSaved("Report saved.");
    } catch (e) {
      setError(String(e));
    }
  };

  const t = report?.totals;
  const stat = (label: string, value: string, sub?: string) => (
    <div className="rep-stat">
      <span className="rep-value">{value}</span>
      <span className="rep-label">{label}</span>
      {sub && <span className="muted-text">{sub}</span>}
    </div>
  );

  return (
    <section className="library reports" aria-label="Reports">
      <div className="library-head">
        <h1>Reports</h1>
        <div className="seg" role="group" aria-label="Period">
          {(["week", "month", "year", "all"] as Period[]).map((p) => (
            <button
              key={p}
              type="button"
              aria-pressed={period === p}
              onClick={() => {
                setPeriod(p);
                setBack(0);
              }}
            >
              {p === "all" ? "All time" : p[0].toUpperCase() + p.slice(1)}
            </button>
          ))}
        </div>
        {period !== "all" && (
          <div className="rep-nav">
            <button type="button" className="btn btn-ghost btn-sm" onClick={() => setBack(back + 1)} aria-label="Earlier">
              ‹
            </button>
            <span className="rep-range">{range.label}</span>
            <button type="button" className="btn btn-ghost btn-sm" onClick={() => setBack(Math.max(0, back - 1))} disabled={back === 0} aria-label="Later">
              ›
            </button>
          </div>
        )}
        <span className="grow" />
        <button type="button" className="btn btn-ghost btn-sm" onClick={exportCsv} disabled={!report}>
          Export CSV
        </button>
      </div>
      {error && <p className="error-text">{error}</p>}
      {saved && <p role="status" className="muted-text">{saved}</p>}
      {report && t && (
        <div className="rep-body">
          <div className="rep-stats">
            {stat("Books finished", nf.format(t.booksFinished))}
            {stat("Audiobooks finished", nf.format(t.audiobooksFinished))}
            {stat("Read", hours(t.readSeconds))}
            {stat("Listened", hours(t.listenSeconds))}
            {stat("Pages read", nf.format(t.pages), "PDF and comics")}
            {stat("Current streak", `${report.streak} ${report.streak === 1 ? "day" : "days"}`, `Longest ${report.longestStreak}`)}
          </div>
          {t.sessions === 0 && <p className="muted-text">No reading or listening in this period yet. Sessions are logged when you close a book or pause the player.</p>}
          <section className="rep-card" aria-label="Calendar">
            <h3>
              Calendar <span className="muted-text">· {report.totals.daysActive} active days</span>
            </h3>
            <Calendar days={report.days} from={range.from} to={range.to} />
            <div className="cal-legend muted-text" aria-hidden="true">
              Less <span className="cal-day l0" /> <span className="cal-day l1" /> <span className="cal-day l2" /> <span className="cal-day l3" /> <span className="cal-day l4" /> More
              <span className="rb-key rb-read" /> Read <span className="rb-key rb-listen" /> Listened
            </div>
          </section>
          <div className="rep-grid">
            <BucketTable title="By category" rows={report.byCategory} />
            <BucketTable title="By language" rows={report.byLanguage} name={(s) => LANG[s] ?? s} />
            <BucketTable title="By format" rows={report.byFormat} />
            <BucketTable title="By author" rows={report.byAuthor} />
            <TopList title="Most read authors" rows={report.topAuthors} value={(x) => `${hours(x.value)} · ${x.detail}`} onOpen={onOpenItem} />
            <TopList
              title="Longest books finished"
              rows={report.longestFinished}
              value={(x) => (x.detail === "audiobook" ? hours(x.value) : `${nf.format(x.value)} pages`)}
              onOpen={onOpenItem}
            />
            <TopList title="Most returned to" rows={report.mostReturned} value={(x) => `${x.value} days`} onOpen={onOpenItem} />
          </div>
        </div>
      )}
    </section>
  );
}
