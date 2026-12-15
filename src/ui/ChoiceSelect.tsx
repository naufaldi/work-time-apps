import {
  Select,
  SelectContent,
  SelectItem,
  SelectItemIndicator,
  SelectItemText,
  SelectTrigger,
  SelectValue,
} from "@ui-sdk/react/select";

export interface Choice {
  value: string;
  label: string;
}

interface ChoiceSelectProps {
  label: string;
  value: string;
  choices: readonly Choice[];
  onValueChange: (value: string) => void;
  disabled?: boolean;
}

/** A labelled pick-one setting. Only values from `choices` reach `onValueChange`. */
export function ChoiceSelect({
  label,
  value,
  choices,
  onValueChange,
  disabled,
}: ChoiceSelectProps) {
  const current = choices.find((c) => c.value === value);
  return (
    <div className="setting">
      <span>{label}</span>
      <Select
        value={value}
        disabled={disabled}
        onValueChange={(next) => {
          const v = String(next);
          if (choices.some((c) => c.value === v)) onValueChange(v);
        }}
      >
        <SelectTrigger className="effort" aria-label={label}>
          <SelectValue>{() => current?.label ?? ""}</SelectValue>
        </SelectTrigger>
        <SelectContent className="effort-list">
          {choices.map((c) => (
            <SelectItem key={c.value} value={c.value}>
              <SelectItemText>{c.label}</SelectItemText>
              <SelectItemIndicator aria-hidden="true">●</SelectItemIndicator>
            </SelectItem>
          ))}
        </SelectContent>
      </Select>
    </div>
  );
}
