import {
  Popover,
  PopoverContent,
  PopoverDescription,
  PopoverTitle,
  PopoverTrigger,
} from "@ui-sdk/react/popover";
import type { ReactNode } from "react";

interface PanelProps {
  trigger: ReactNode;
  triggerLabel: string;
  triggerClassName?: string;
  title: ReactNode;
  description?: ReactNode;
  children: ReactNode;
  open?: boolean;
  onOpenChange?: (open: boolean) => void;
}

/** A small card beside its trigger; Escape and outside presses close it and focus returns. */
export function Panel({
  trigger,
  triggerLabel,
  triggerClassName = "acct-trigger",
  title,
  description,
  children,
  open,
  onOpenChange,
}: PanelProps) {
  return (
    <Popover open={open} onOpenChange={onOpenChange ? (next) => onOpenChange(next) : undefined}>
      <PopoverTrigger className={triggerClassName} aria-label={triggerLabel}>
        {trigger}
      </PopoverTrigger>
      <PopoverContent
        className="panel"
        side="bottom"
        align="end"
        sideOffset={8}
        collisionPadding={12}
      >
        <PopoverTitle>{title}</PopoverTitle>
        {description ? <PopoverDescription>{description}</PopoverDescription> : null}
        {children}
      </PopoverContent>
    </Popover>
  );
}
