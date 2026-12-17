import { Field, FieldLabel } from "@ui-sdk/react/field";
import { Input } from "@ui-sdk/react/input";
import {
  NumberInput,
  NumberInputControl,
  NumberInputDecrement,
  NumberInputGroup,
  NumberInputIncrement,
} from "@ui-sdk/react/number-input";
import { Progress, ProgressIndicator, ProgressTrack } from "@ui-sdk/react/progress";
import { Radio, RadioGroup, RadioIndicator } from "@ui-sdk/react/radio";
import {
  SegmentedControl,
  SegmentedControlIndicator,
  SegmentedControlItem,
} from "@ui-sdk/react/segmented-control";
import {
  Slider,
  SliderControl,
  SliderIndicator,
  SliderThumb,
  SliderTrack,
} from "@ui-sdk/react/slider";
import { TimeInput } from "@ui-sdk/react/time-input";
import { type ReactNode, useEffect, useState } from "react";

interface NumberFieldProps {
  label: string;
  /** Hide the label visually; it still names the field. */
  hiddenLabel?: boolean;
  value: number;
  min: number;
  max: number;
  step?: number;
  unit?: string;
  className?: string;
  onCommit: (value: number) => void;
}

/** A number typed or stepped, saved once the edit is committed (Enter, blur or a step). */
export function NumberField({
  label,
  hiddenLabel,
  value,
  min,
  max,
  step = 1,
  unit,
  className,
  onCommit,
}: NumberFieldProps) {
  const [draft, setDraft] = useState<number | null>(value);
  useEffect(() => setDraft(value), [value]);
  return (
    <Field className={className ? `num-field ${className}` : "num-field"}>
      <FieldLabel className={hiddenLabel ? "sr-only" : undefined}>{label}</FieldLabel>
      <NumberInput
        value={draft}
        min={min}
        max={max}
        step={step}
        format={{ useGrouping: false, maximumFractionDigits: 0 }}
        onValueChange={(v) => setDraft(v)}
        onValueCommit={(v) => {
          if (v === null) {
            setDraft(value);
            return;
          }
          if (v !== value) onCommit(v);
        }}
      >
        <NumberInputGroup className="num-group">
          <NumberInputDecrement className="num-step" aria-label={`Less ${label.toLowerCase()}`}>
            −
          </NumberInputDecrement>
          <NumberInputControl className="num" />
          <NumberInputIncrement className="num-step" aria-label={`More ${label.toLowerCase()}`}>
            +
          </NumberInputIncrement>
        </NumberInputGroup>
      </NumberInput>
      {unit ? <span className="unit">{unit}</span> : null}
    </Field>
  );
}

interface TextFieldProps {
  label: string;
  value: string;
  maxLength?: number;
  onCommit: (value: string) => void;
}

/** One line of text, saved on Enter or blur; an emptied field goes back to what it was. */
export function TextField({ label, value, maxLength, onCommit }: TextFieldProps) {
  const [draft, setDraft] = useState(value);
  useEffect(() => setDraft(value), [value]);
  const commit = () => {
    const t = draft.trim();
    if (!t) setDraft(value);
    else if (t !== value) onCommit(t);
  };
  return (
    <Field className="text-field">
      <FieldLabel className="sr-only">{label}</FieldLabel>
      <Input
        className="txt"
        value={draft}
        maxLength={maxLength}
        onValueChange={(v) => setDraft(v)}
        onBlur={commit}
        onKeyDown={(e) => {
          if (e.key === "Enter") commit();
        }}
      />
    </Field>
  );
}

interface TimeFieldProps {
  label: string;
  value: string;
  onCommit: (value: string) => void;
}

/** A 24-hour time of day, saved once every part holds a valid time. */
export function TimeField({ label, value, onCommit }: TimeFieldProps) {
  return (
    <Field className="time-field">
      <FieldLabel className="sr-only">{label}</FieldLabel>
      <TimeInput
        className="time-in"
        hourCycle={24}
        value={value}
        onValueChange={(v) => {
          if (v && v !== value) onCommit(v);
        }}
      />
    </Field>
  );
}

interface AmountSliderProps {
  label: string;
  value: number;
  min: number;
  max: number;
  step: number;
  format: (value: number) => string;
  onValueChange: (value: number) => void;
}

/** Pick an amount by dragging or with the arrow keys. */
export function AmountSlider({
  label,
  value,
  min,
  max,
  step,
  format,
  onValueChange,
}: AmountSliderProps) {
  return (
    <Slider
      className="amount-slider"
      value={value}
      min={min}
      max={max}
      step={step}
      largeStep={step * 5}
      format={(v: number) => format(v)}
      onValueChange={(v) => onValueChange(Array.isArray(v) ? (v[0] ?? value) : v)}
    >
      <SliderControl className="amount-control">
        <SliderTrack className="amount-track">
          <SliderIndicator className="amount-fill" />
          <SliderThumb className="amount-thumb" aria-label={label} />
        </SliderTrack>
      </SliderControl>
    </Slider>
  );
}

/** A bar toward a goal; the role and value come from UI SDK Progress. */
export function ProgressBar({ label, value }: { label: string; value: number }) {
  return (
    <Progress className="bar-progress" value={value} min={0} max={100} aria-label={label}>
      <ProgressTrack className="bar-track">
        <ProgressIndicator className="bar-fill" />
      </ProgressTrack>
    </Progress>
  );
}

export interface Option<T extends string> {
  value: T;
  label: ReactNode;
  description?: ReactNode;
}

interface OptionGroupProps<T extends string> {
  label: string;
  value: T;
  options: readonly Option<T>[];
  className?: string;
  onValueChange: (value: T) => void;
}

/** Pick one of a few options shown side by side; arrow keys move between them. */
export function OptionGroup<T extends string>({
  label,
  value,
  options,
  className,
  onValueChange,
}: OptionGroupProps<T>) {
  return (
    <SegmentedControl
      className={className ?? "segs"}
      aria-label={label}
      value={value}
      onValueChange={(next) => {
        const hit = options.find((o) => o.value === next);
        if (hit && hit.value !== value) onValueChange(hit.value);
      }}
    >
      <SegmentedControlIndicator className="segs-indicator" />
      {options.map((o) => (
        <SegmentedControlItem key={o.value} value={o.value} data-name={o.value}>
          {o.description ? (
            <>
              <b>{o.label}</b>
              <span>{o.description}</span>
            </>
          ) : (
            o.label
          )}
        </SegmentedControlItem>
      ))}
    </SegmentedControl>
  );
}

interface RadioPickProps {
  label: string;
  value: string;
  onValueChange: (value: string) => void;
  children: ReactNode;
}

/** A group of radios spread over rows; each row places its own `RadioDot`. */
export function RadioPick({ label, value, onValueChange, children }: RadioPickProps) {
  return (
    <RadioGroup
      className="radio-pick"
      aria-label={label}
      value={value}
      onValueChange={(v) => {
        if (typeof v === "string" && v !== value) onValueChange(v);
      }}
    >
      {children}
    </RadioGroup>
  );
}

export function RadioDot({ value, label }: { value: string; label: string }) {
  return (
    <Radio className="radio-dot" value={value} aria-label={label}>
      <RadioIndicator className="radio-mark" />
    </Radio>
  );
}
