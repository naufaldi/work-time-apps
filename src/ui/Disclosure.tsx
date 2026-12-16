import { Collapsible, CollapsiblePanel, CollapsibleTrigger } from "@ui-sdk/react/collapsible";
import type { ReactNode } from "react";

interface DisclosureProps {
  open?: boolean;
  defaultOpen?: boolean;
  onOpenChange?: (open: boolean) => void;
  className?: string;
  triggerClassName?: string;
  panelClassName?: string;
  trigger: ReactNode;
  triggerLabel?: string;
  children: ReactNode;
}

/** One show/hide panel; the behavior and ARIA wiring come from UI SDK Collapsible. */
export function Disclosure({
  open,
  defaultOpen,
  onOpenChange,
  className,
  triggerClassName,
  panelClassName,
  trigger,
  triggerLabel,
  children,
}: DisclosureProps) {
  return (
    <Collapsible
      open={open}
      defaultOpen={defaultOpen}
      onOpenChange={onOpenChange}
      className={className}
    >
      <CollapsibleTrigger className={triggerClassName} aria-label={triggerLabel}>
        {trigger}
      </CollapsibleTrigger>
      <CollapsiblePanel className={panelClassName}>{children}</CollapsiblePanel>
    </Collapsible>
  );
}
