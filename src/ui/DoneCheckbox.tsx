import { Checkbox, CheckboxIndicator } from "@ui-sdk/react/checkbox";
import { TickIcon } from "./icons";

interface DoneCheckboxProps {
  title: string;
  checked: boolean;
  onCheckedChange: (checked: boolean) => void;
}

export function DoneCheckbox({ title, checked, onCheckedChange }: DoneCheckboxProps) {
  return (
    <Checkbox
      className="check"
      aria-label={`Done: ${title}`}
      checked={checked}
      onCheckedChange={(next) => onCheckedChange(next === true)}
    >
      <CheckboxIndicator>
        <TickIcon />
      </CheckboxIndicator>
    </Checkbox>
  );
}
