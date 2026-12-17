import { type CSSProperties, type FormEvent, useEffect, useRef, useState } from "react";
import { api, errorMessage } from "../lib/api";
import { categoryError, extraMinutesError, taskChoices, UNTITLED } from "../lib/edits";
import {
  dayParts,
  duration,
  localDay,
  longDay,
  minutes,
  share,
  shiftDay,
  span,
  weekRange,
  weekStartOf,
} from "../lib/format";
import { shownWeek } from "../lib/history";
import type { DayHistory, HistoryEntry, HistoryWeek, Snapshot, TaskView } from "../lib/types";
import { ChoiceSelect, DayStrip, Sheet, SheetClose, type StripDay } from "../ui";
import { HistorySummary } from "./HistorySummary";
import "./History.css";

interface HistoryProps {
  hidden: boolean;
  /** Engine clock, so "today" follows the app's clock. */
  nowMs: number;
  /** The open profile, from the engine's snapshot. Data read from another profile is never drawn. */
  profile: string;
  /** Changes whenever finished work may have changed. */
  revision: string;
  /** The open profile's to-dos, for linking an entry (US-120). */
  tasks: TaskView[];
  /** Categories already used in the open profile (P15 suggestions). */
  categories: string[];
  /** Runs one edit command; resolves to the failure message, or null when it worked. */
  edit: (command: () => Promise<Snapshot>) => Promise<string | null>;
}

function Sentence({ d, isToday }: { d: DayHistory; isToday: boolean }) {
  const when = isToday ? "today" : `on ${dayParts(d.day).weekday}`;
  if (d.focusMs === 0 && d.breakMs === 0)
    return (
      <span className="soft">
        {isToday ? "Nothing counted today yet." : `Nothing counted ${when}.`}
      </span>
    );
  return (
    <>
      <span className="soft">You focused</span> <span className="mark">{duration(d.focusMs)}</span>{" "}
      <span className="soft">{when}.</span>
    </>
  );
}

/** How long a load runs before the indicator shows, so quick loads never flash. */
const LOADING_DELAY_MS = 200;
const LOADING_LOOP_MS = 1600;

/** When the pending load became slow enough to show, or null while it is quick or done. */
function useSlowSince(pending: boolean): number | null {
  const [since, setSince] = useState<number | null>(null);
  useEffect(() => {
    if (!pending) {
      setSince(null);
      return;
    }
    const t = setTimeout(() => setSince(performance.now()), LOADING_DELAY_MS);
    return () => clearTimeout(t);
  }, [pending]);
  return pending ? since : null;
}

/** A few ledger rows inking in. Each day has its own panel, so this remounts on every day
 * switch: the loop's phase comes from the page clock and only the first showing fades in. */
function LoadingArt({ slowSince }: { slowSince: number }) {
  const [phase] = useState(() => `${-(performance.now() % LOADING_LOOP_MS)}ms`);
  const [enter] = useState(() => performance.now() - slowSince < 100);
  return (
    <svg
      className="hist-loading-art"
      data-enter={enter || undefined}
      style={{ "--phase": phase } as CSSProperties}
      viewBox="0 0 96 56"
      width="96"
      height="56"
      aria-hidden="true"
    >
      <rect className="hl-mark" x="16" y="4" width="62" height="12" rx="4" />
      {[10, 28, 46].map((y, i) => (
        <g key={y} className="hl-row" data-row={i}>
          <circle cx="6" cy={y} r="3.5" />
          <line className="hl-rule" x1="16" x2="94" y1={y + 6} y2={y + 6} />
          <line className="hl-ink" x1="18" x2={[74, 60, 82][i]} y1={y} y2={y} />
        </g>
      ))}
    </svg>
  );
}

/** The day's results are on their way. The slot holds its space at once; the art and the
 * announcement wait until the load is slow. */
function Loading({ slowSince }: { slowSince: number | null }) {
  return (
    <div className="hist-loading" role="status">
      {slowSince === null ? null : (
        <>
          <LoadingArt slowSince={slowSince} />
          <span className="sr-only">Loading this day…</span>
        </>
      )}
    </div>
  );
}

function entryTitle(x: HistoryEntry): string {
  if (x.kind === "break") return "Break";
  return x.taskTitle ?? "Untitled focus";
}

function Entry({ x, onEdit }: { x: HistoryEntry; onEdit?: () => void }) {
  const meta = [x.thisDevice ? "This device" : "Other device"];
  if (x.outcome === "partial") meta.push("partial");
  if (x.extraMin > 0) meta.push(`+${x.extraMin}min edited`);
  const summary = [span(x.startMs, x.endMs), x.category, duration(x.countedMs), ...meta].join(
    " · ",
  );
  return (
    <li
      className="tl-entry"
      data-kind={x.kind}
      data-outcome={x.outcome ?? undefined}
      data-entry-id={x.id}
      aria-label={`${entryTitle(x)}: ${summary}`}
    >
      <span className="tl-bar" aria-hidden="true" />
      <div className="tl-main">
        <div className="tl-title" title={entryTitle(x)}>
          {entryTitle(x)}
        </div>
        <div className="tl-time">{span(x.startMs, x.endMs)}</div>
      </div>
      <div className="tl-side">
        <span className="chip" data-kind={x.kind}>
          <i aria-hidden="true" />
          <span className="chip-text">{x.category}</span>
        </span>
        <span className="tl-dur">{duration(x.countedMs)}</span>
        <span className="tl-meta">{meta.join(" · ")}</span>
        {onEdit ? (
          <button
            type="button"
            className="ghost-btn tl-edit"
            aria-label={`Edit ${entryTitle(x)}`}
            onClick={onEdit}
          >
            Edit
          </button>
        ) : null}
      </div>
    </li>
  );
}

function Totals({ d }: { d: DayHistory }) {
  const total = d.focusMs + d.breakMs;
  return (
    <section className="hist-card" aria-label="Totals">
      <dl className="tot">
        <div className="tot-focus">
          <dt>Total focus</dt>
          <dd>{duration(d.focusMs)}</dd>
        </div>
        <div className="tot-break">
          <dt>Total break</dt>
          <dd>{duration(d.breakMs)}</dd>
        </div>
        <div className="tot-pomodoros">
          <dt>Pomodoros</dt>
          <dd>{d.pomodoros}</dd>
        </div>
        <div className="tot-partial">
          <dt>Partial</dt>
          <dd>{duration(d.partialMs)}</dd>
        </div>
      </dl>
      <table className="cats">
        <caption>By category</caption>
        <thead>
          <tr>
            <th scope="col" className="col col-name">
              Category
            </th>
            <th scope="col" className="col">
              Share
            </th>
            <th scope="col" className="col">
              Time
            </th>
          </tr>
        </thead>
        <tbody>
          {d.categories.map((c) => {
            const pct = total > 0 ? (c.ms / total) * 100 : 0;
            return (
              <tr
                key={`${c.kind}:${c.name}`}
                className="cat-row"
                data-cat={c.name}
                data-kind={c.kind}
              >
                <th scope="row">
                  <span className="cat-name" title={c.name}>
                    {c.name}
                  </span>
                  <span className="cat-bar" aria-hidden="true">
                    <span style={{ transform: `scaleX(${pct / 100})` }} />
                  </span>
                </th>
                <td className="cat-share">{share(c.ms, total)}</td>
                <td className="cat-time">{duration(c.ms)}</td>
              </tr>
            );
          })}
        </tbody>
      </table>
    </section>
  );
}

/** The edits one finished focus allows: its to-do (US-120), its category (P15) and the extra
 * focus its Outside-cycle gap allows (US-110). Each control saves on its own. */
function EditSheet({
  entry,
  tasks,
  categories,
  edit,
  onSaved,
}: {
  entry: HistoryEntry;
  tasks: TaskView[];
  categories: string[];
  edit: (command: () => Promise<Snapshot>) => Promise<string | null>;
  onSaved: () => void;
}) {
  const [categoryDraft, setCategoryDraft] = useState(entry.category);
  const [minutesDraft, setMinutesDraft] = useState(String(entry.extraMin));
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  /** What this sheet just saved, so its own refresh never overwrites what is being typed next. */
  const saved = useRef<{ category: string; extraMin: number } | null>(null);
  const gapId = entry.gapId;
  const maxMinutes = entry.maxExtraMin;

  // A change that comes back through the loaded week moves the drafts with it, unless it is
  // the echo of this sheet's own save.
  useEffect(() => {
    const last = saved.current;
    if (last && last.category === entry.category && last.extraMin === entry.extraMin) {
      saved.current = null;
      return;
    }
    setCategoryDraft(entry.category);
    setMinutesDraft(String(entry.extraMin));
    setError(null);
  }, [entry.category, entry.extraMin]);

  const afterEdit = (message: string | null, sent?: { category: string; extraMin: number }) => {
    setBusy(false);
    setError(message);
    if (message === null) {
      if (sent) saved.current = sent;
      onSaved();
    }
  };

  const link = async (next: string) => {
    setBusy(true);
    afterEdit(await edit(() => api.linkSession(entry.id, next === UNTITLED ? null : next)));
  };

  const saveCategory = async (e: FormEvent) => {
    e.preventDefault();
    const problem = categoryError(categoryDraft);
    if (problem) {
      setError(problem);
      return;
    }
    setBusy(true);
    afterEdit(await edit(() => api.setSessionCategory(entry.id, categoryDraft)), {
      category: categoryDraft.trim(),
      extraMin: entry.extraMin,
    });
  };

  const saveMinutes = async (e: FormEvent) => {
    e.preventDefault();
    if (gapId === null || maxMinutes === null) return;
    const problem = extraMinutesError(minutesDraft, maxMinutes);
    if (problem) {
      setError(problem);
      return;
    }
    setBusy(true);
    afterEdit(await edit(() => api.setExtraFocus(gapId, Number(minutesDraft.trim()))), {
      category: entry.category,
      extraMin: Number(minutesDraft.trim()),
    });
  };

  return (
    <div className="edit-sheet">
      <ChoiceSelect
        label="To-do"
        value={entry.taskId ?? UNTITLED}
        choices={taskChoices(tasks, entry)}
        onValueChange={link}
        disabled={busy}
      />
      <p className="edit-note">
        Linking moves the whole session, with its Pomodoro and any extra focus, to that to-do. The
        day’s totals never change.
      </p>

      <form className="edit-row" onSubmit={saveCategory} noValidate>
        <label className="edit-label" htmlFor="edit-category">
          Category
        </label>
        <div className="edit-inline">
          <input
            id="edit-category"
            value={categoryDraft}
            maxLength={40}
            onChange={(e) => {
              setCategoryDraft(e.target.value);
              setError(null);
            }}
          />
          <button type="submit" className="btn solid" disabled={busy}>
            Save category
          </button>
        </div>
        {categories.length > 0 ? (
          <fieldset className="edit-suggest">
            <legend>Categories already used</legend>
            <div className="edit-suggest-row">
              {categories.map((c) => (
                <button
                  key={c}
                  type="button"
                  className="ghost-btn"
                  onClick={() => {
                    setCategoryDraft(c);
                    setError(null);
                  }}
                >
                  {c}
                </button>
              ))}
            </div>
          </fieldset>
        ) : null}
      </form>

      {gapId !== null && maxMinutes !== null ? (
        <form className="edit-row" onSubmit={saveMinutes} noValidate>
          <span className="edit-label">Extra focus</span>
          <label className="extra-field">
            <input
              type="number"
              inputMode="numeric"
              min={0}
              max={maxMinutes}
              step={1}
              value={minutesDraft}
              onChange={(e) => {
                setMinutesDraft(e.target.value);
                setError(null);
              }}
              aria-label="Extra focus minutes"
              aria-invalid={error ? true : undefined}
            />
            <span>of {maxMinutes} min</span>
          </label>
          <p className="edit-note">
            Replaces the earlier value. It adds focus minutes and never a Pomodoro.
          </p>
          <button type="submit" className="btn solid" disabled={busy}>
            Save minutes
          </button>
        </form>
      ) : gapId !== null ? (
        <p className="edit-note edit-why">
          Extra focus can be added once the time after 25:00 has ended.
        </p>
      ) : (
        <p className="edit-note edit-why">
          {entry.outcome === "partial"
            ? "This focus was stopped before 25:00, so it has no extra focus to edit."
            : "No time after 25:00 was kept for this focus, so it has no extra focus to edit."}
        </p>
      )}

      <p className="extra-error" role="alert">
        {error}
      </p>
      <div className="row-acts">
        <SheetClose className="btn quiet">Done</SheetClose>
      </div>
    </div>
  );
}

export function History({
  hidden,
  nowMs,
  profile,
  revision,
  tasks,
  categories,
  edit,
}: HistoryProps) {
  const today = localDay(nowMs);
  const [day, setDay] = useState<string | null>(null);
  const [loaded, setLoaded] = useState<HistoryWeek | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [reload, setReload] = useState(0);
  const [editingId, setEditingId] = useState<string | null>(null);
  const seq = useRef(0);
  const shownProfile = useRef(profile);

  if (shownProfile.current !== profile) {
    shownProfile.current = profile;
    setDay(null);
    setLoaded(null);
    setEditingId(null);
  }

  const selected = day ?? today;

  // biome-ignore lint/correctness/useExhaustiveDependencies: revision is the refresh signal
  useEffect(() => {
    if (hidden) return;
    const mine = ++seq.current;
    api.history(selected).then(
      (week) => {
        if (mine !== seq.current) return;
        setLoaded(week);
        setError(null);
      },
      (e) => {
        if (mine !== seq.current) return;
        setError(errorMessage(e));
      },
    );
  }, [hidden, selected, profile, revision, reload]);

  // A sheet never outlives the surface it edits.
  useEffect(() => {
    if (hidden) setEditingId(null);
  }, [hidden]);

  const week = shownWeek(loaded, profile);
  const showing = week && week.selected.day === selected ? week : null;
  const slowSince = useSlowSince(!hidden && !showing && !error);
  const thisWeek = weekStartOf(today);
  const weekStart = weekStartOf(selected);

  const days: StripDay[] = Array.from({ length: 7 }, (_, i) => {
    const value = shiftDay(weekStart, i);
    const p = dayParts(value);
    const focusMs = week?.weekStart === weekStart ? week.days[i]?.focusMs : undefined;
    const focus = focusMs === undefined ? "" : `, ${duration(focusMs)} focus`;
    return {
      value,
      weekday: p.short,
      date: p.date,
      total:
        focusMs === undefined ? "—" : focusMs > 0 && focusMs < 60_000 ? "<1m" : minutes(focusMs),
      label: `${p.weekday} ${p.date} ${p.month}${focus}${value === today ? ", today" : ""}`,
      isToday: value === today,
    };
  });

  const goWeek = (weeks: number) => setDay(shiftDay(weekStart, weeks * 7));

  // The entry being edited, read from the loaded week so the sheet follows every refresh.
  const editing = showing?.selected.entries.find((x) => x.id === editingId) ?? null;

  return (
    <section
      className="view history"
      aria-label="History"
      data-hidden={hidden || undefined}
      inert={hidden}
    >
      <div className="ledger hist">
        <h1 className="sent">History</h1>
        <p className="sub">
          Finished focus and breaks only · minutes count on the day they ran · a Pomodoro only at
          25:00
        </p>

        <nav className="wk-nav" aria-label="Week">
          <button
            type="button"
            className="ib wk-prev"
            aria-label="Previous week"
            onClick={() => goWeek(-1)}
          >
            ‹
          </button>
          <span className="wk-range">{weekRange(weekStart)}</span>
          <button
            type="button"
            className="ib wk-next"
            aria-label="Next week"
            disabled={weekStart >= thisWeek}
            onClick={() => goWeek(1)}
          >
            ›
          </button>
          <button
            type="button"
            className="ghost-btn wk-today"
            disabled={selected === today}
            onClick={() => setDay(today)}
          >
            Today
          </button>
        </nav>

        <DayStrip days={days} value={selected} onValueChange={setDay} label="Days of the week">
          <h2 className="hist-date">{longDay(selected)}</h2>
          {error ? (
            <p className="hist-error" role="alert">
              Couldn’t load this day. {error}
            </p>
          ) : null}
          {showing ? (
            <>
              <p className="sent hist-sentence">
                <Sentence d={showing.selected} isToday={selected === today} />
              </p>
              <HistorySummary d={showing.selected} />
              <div className="hist-grid">
                <Totals d={showing.selected} />
                <section className="hist-card" aria-label="Timeline">
                  {showing.selected.entries.length === 0 ? (
                    <p className="tl-empty">No finished focus or breaks on this day.</p>
                  ) : (
                    <ol className="timeline">
                      {showing.selected.entries.map((x) => (
                        <Entry
                          key={`${x.kind}:${x.id}`}
                          x={x}
                          onEdit={x.kind === "focus" ? () => setEditingId(x.id) : undefined}
                        />
                      ))}
                    </ol>
                  )}
                </section>
              </div>
            </>
          ) : error ? null : (
            <Loading slowSince={slowSince} />
          )}
        </DayStrip>
      </div>

      <Sheet
        open={editing !== null}
        onOpenChange={(next) => {
          if (!next) setEditingId(null);
        }}
        title={editing ? "Edit this focus" : "Edit"}
        description={
          editing
            ? `${entryTitle(editing)} · ${span(editing.startMs, editing.endMs)} · ${duration(
                editing.countedMs,
              )} · ${editing.thisDevice ? "This device" : "Other device"}`
            : undefined
        }
      >
        {editing ? (
          <EditSheet
            key={editing.id}
            entry={editing}
            tasks={tasks}
            categories={categories}
            edit={edit}
            onSaved={() => setReload((n) => n + 1)}
          />
        ) : null}
      </Sheet>
    </section>
  );
}
