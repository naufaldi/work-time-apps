import { Tabs, TabsList, TabsPanel, TabsTab } from "@ui-sdk/react/tabs";
import type { ReactNode } from "react";

export interface StripDay {
  value: string;
  weekday: string;
  date: number;
  total: string;
  label: string;
  isToday: boolean;
}

interface DayStripProps {
  days: StripDay[];
  value: string;
  onValueChange: (value: string) => void;
  label: string;
  children: ReactNode;
}

/** Mon–Sun day picker over one panel. Arrow keys, Home and End come from UI SDK Tabs. */
export function DayStrip({ days, value, onValueChange, label, children }: DayStripProps) {
  return (
    <Tabs
      className="wk"
      value={value}
      loop={false}
      onValueChange={(next) => {
        if (typeof next === "string") onValueChange(next);
      }}
    >
      <TabsList className="wk-days" aria-label={label}>
        {days.map((d) => (
          <TabsTab
            key={d.value}
            value={d.value}
            className="wk-day"
            data-day={d.value}
            data-today={d.isToday || undefined}
            aria-label={d.label}
          >
            <span className="wk-name">{d.weekday}</span>
            <span className="wk-date">{d.date}</span>
            <span className="wk-total">{d.total}</span>
          </TabsTab>
        ))}
      </TabsList>
      {days.map((d) => (
        <TabsPanel key={d.value} value={d.value} className="wk-panel">
          {d.value === value ? children : null}
        </TabsPanel>
      ))}
    </Tabs>
  );
}
