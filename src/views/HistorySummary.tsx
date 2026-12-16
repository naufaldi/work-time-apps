import type { DayHistory } from "../lib/types";
import "./HistorySummary.css";

/** The selected day's combined work and hydration counts, above the detailed totals. */
export function HistorySummary({ d }: { d: DayHistory }) {
  return (
    <section className="hist-summary" aria-label="Daily summary">
      <h3 className="hist-summary-title">Daily summary</h3>
      <dl className="hist-summary-list">
        <div className="hist-summary-item" data-metric="pomodoros">
          <dt>Pomodoros</dt>
          <dd>{d.pomodoros}</dd>
        </div>
        <div className="hist-summary-item" data-metric="tasks">
          <dt>Tasks completed</dt>
          <dd>{d.tasksCompleted}</dd>
        </div>
        <div className="hist-summary-item" data-metric="water">
          <dt>Drinks logged</dt>
          <dd>{d.drinksLogged}</dd>
        </div>
      </dl>
    </section>
  );
}
