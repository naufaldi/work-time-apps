import { Field, FieldLabel } from "@ui-sdk/react/field";
import { Switch, SwitchThumb } from "@ui-sdk/react/switch";

interface SettingSwitchProps {
  label: string;
  checked: boolean;
  onCheckedChange: (checked: boolean) => void;
  disabled?: boolean;
}

/** An on/off setting that applies as soon as it changes. Keyboard and ARIA come from UI SDK. */
export function SettingSwitch({ label, checked, onCheckedChange, disabled }: SettingSwitchProps) {
  return (
    <Field className="setting">
      <FieldLabel>{label}</FieldLabel>
      <Switch
        className="switch"
        checked={checked}
        disabled={disabled}
        onCheckedChange={(next) => onCheckedChange(next === true)}
      >
        <SwitchThumb />
      </Switch>
    </Field>
  );
}
