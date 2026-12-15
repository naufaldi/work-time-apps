import {
  Dialog,
  DialogBackdrop,
  DialogContent,
  DialogDescription,
  DialogTitle,
} from "@ui-sdk/react/dialog";
import type { ReactNode } from "react";

interface SheetProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  title: ReactNode;
  description?: ReactNode;
  children: ReactNode;
  /** Where focus goes on close; defaults to the control that opened the sheet. */
  finalFocus?: () => HTMLElement | null;
}

/** A dismissible card for an optional task that never blocks the timer. */
export function Sheet({
  open,
  onOpenChange,
  title,
  description,
  children,
  finalFocus,
}: SheetProps) {
  return (
    <Dialog open={open} onOpenChange={(next) => onOpenChange(next)}>
      <DialogBackdrop />
      <DialogContent className="card" finalFocus={finalFocus}>
        <DialogTitle>{title}</DialogTitle>
        {description ? <DialogDescription>{description}</DialogDescription> : null}
        {children}
      </DialogContent>
    </Dialog>
  );
}

export { DialogClose as SheetClose } from "@ui-sdk/react/dialog";
