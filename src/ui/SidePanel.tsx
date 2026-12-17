import { matchesSheet } from "@ui-sdk/core";
import {
  Drawer,
  DrawerBackdrop,
  DrawerClose,
  DrawerContent,
  DrawerDescription,
  DrawerTitle,
  DrawerTrigger,
} from "@ui-sdk/react/drawer";
import { type ReactNode, type Ref, useState } from "react";
import { CrossIcon } from "./icons";
import "./SidePanel.css";

interface SidePanelProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  trigger: ReactNode;
  triggerLabel: string;
  triggerClassName?: string;
  triggerRef?: Ref<HTMLButtonElement>;
  /** Keeps the panel mounted, so it can finish closing, while there is nothing to open. */
  triggerHidden?: boolean;
  className?: string;
  title: ReactNode;
  description?: ReactNode;
  closeLabel: string;
  children: ReactNode;
  /** Where focus goes on close; defaults to the trigger. */
  finalFocus?: () => HTMLElement | null;
}

/** Narrow windows and small touch screens get a bottom sheet; wider windows a right panel. */
const sheetSide = () =>
  matchesSheet() || window.matchMedia("(max-width: 720px)").matches ? "bottom" : "right";

/** A panel beside the page for a list that shouldn't crowd it. Escape, an outside press or a
 * swipe toward its edge closes it; the UI SDK Drawer fades instead of sliding with reduced motion. */
export function SidePanel({
  open,
  onOpenChange,
  trigger,
  triggerLabel,
  triggerClassName,
  triggerRef,
  triggerHidden,
  className,
  title,
  description,
  closeLabel,
  children,
  finalFocus,
}: SidePanelProps) {
  const [side, setSide] = useState<"bottom" | "right">("right");
  return (
    <Drawer
      open={open}
      side={side}
      onOpenChange={(next) => {
        if (next) setSide(sheetSide());
        onOpenChange(next);
      }}
    >
      <DrawerTrigger
        ref={triggerRef}
        className={triggerClassName}
        aria-label={triggerLabel}
        hidden={triggerHidden}
      >
        {trigger}
      </DrawerTrigger>
      <DrawerBackdrop className="side-panel-backdrop" />
      <DrawerContent
        className={className ? `side-panel ${className}` : "side-panel"}
        finalFocus={finalFocus}
      >
        <div className="side-panel-head">
          <div className="side-panel-grip" aria-hidden="true" />
          <DrawerTitle>{title}</DrawerTitle>
          <DrawerClose className="x side-panel-close" aria-label={closeLabel}>
            <CrossIcon />
          </DrawerClose>
          {description ? <DrawerDescription>{description}</DrawerDescription> : null}
        </div>
        <div className="side-panel-body">{children}</div>
      </DrawerContent>
    </Drawer>
  );
}
