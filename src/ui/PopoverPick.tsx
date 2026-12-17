import { Popover, PopoverContent, PopoverTitle, PopoverTrigger } from "@ui-sdk/react/popover";
import { Radio, RadioGroup } from "@ui-sdk/react/radio";
import type { ReactNode } from "react";

export interface PickOption<T extends string> {
  value: T;
  label: string;
  /** A decorative picture of the option; the label names it. */
  preview: ReactNode;
}

interface PopoverPickProps<T extends string> {
  /** Names the trigger, the popover and the group of choices. */
  title: string;
  value: T;
  options: readonly PickOption<T>[];
  onValueChange: (value: T) => void;
  open: boolean;
  onOpenChange: (open: boolean) => void;
  trigger: ReactNode;
  /** Which edge of the trigger the choices open beside. A row beside it, a column below it. */
  side?: "bottom" | "right";
  className?: string;
}

/** A quiet button that opens a few picture choices; a choice applies as soon as it is picked
 * and the popover stays open, so the result can be seen behind it. */
export function PopoverPick<T extends string>({
  title,
  value,
  options,
  onValueChange,
  open,
  onOpenChange,
  trigger,
  side = "bottom",
  className,
}: PopoverPickProps<T>) {
  const current = options.find((o) => o.value === value);
  return (
    <Popover open={open} onOpenChange={(next) => onOpenChange(next)}>
      <PopoverTrigger
        className={className ? `pick-trigger ${className}` : "pick-trigger"}
        aria-label={current ? `${title}: ${current.label}` : title}
        title={title}
      >
        {trigger}
      </PopoverTrigger>
      <PopoverContent className="pick-pop" side={side} align="start" sideOffset={8}>
        <PopoverTitle className="sr-only">{title}</PopoverTitle>
        <RadioGroup
          className="pick-options"
          aria-label={title}
          value={value}
          onValueChange={(next) => {
            const hit = options.find((o) => o.value === next);
            if (hit && hit.value !== value) onValueChange(hit.value);
          }}
        >
          {options.map((o) => (
            <Radio key={o.value} value={o.value} className="pick-card" data-name={o.value}>
              <span className="pick-preview" aria-hidden="true">
                {o.preview}
              </span>
              <span className="pick-label">{o.label}</span>
            </Radio>
          ))}
        </RadioGroup>
      </PopoverContent>
    </Popover>
  );
}
