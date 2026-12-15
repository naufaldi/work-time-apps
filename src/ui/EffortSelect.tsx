import {
  Select,
  SelectContent,
  SelectItem,
  SelectItemIndicator,
  SelectItemText,
  SelectTrigger,
  SelectValue,
} from "@ui-sdk/react/select";

const OPTIONS = ["1", "2", "3", "4"] as const;

interface EffortSelectProps {
  value: number;
  onValueChange: (value: number) => void;
}

/** Optional estimate, 1-4 Pomodoros (P3). */
export function EffortSelect({ value, onValueChange }: EffortSelectProps) {
  return (
    <Select
      value={String(value)}
      onValueChange={(next) => {
        const n = Number(next);
        if (n >= 1 && n <= 4) onValueChange(n);
      }}
    >
      <SelectTrigger className="effort" aria-label="Estimate">
        <SelectValue>{() => `est ${value} 🍅`}</SelectValue>
      </SelectTrigger>
      <SelectContent className="effort-list">
        {OPTIONS.map((n) => (
          <SelectItem key={n} value={n}>
            <SelectItemText>
              {n} {n === "1" ? "Pomodoro" : "Pomodoros"}
            </SelectItemText>
            <SelectItemIndicator aria-hidden="true">●</SelectItemIndicator>
          </SelectItem>
        ))}
      </SelectContent>
    </Select>
  );
}
