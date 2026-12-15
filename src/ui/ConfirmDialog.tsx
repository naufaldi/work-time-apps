import {
  AlertDialog,
  AlertDialogBackdrop,
  AlertDialogClose,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogTitle,
} from "@ui-sdk/react/alert-dialog";
import type { ReactNode } from "react";

export interface ConfirmAction {
  value: string;
  label: string;
  solid?: boolean;
}

interface ConfirmDialogProps {
  open: boolean;
  title: ReactNode;
  description: ReactNode;
  /** Least destructive first: it receives focus on open. */
  actions: ConfirmAction[];
  /** False for questions that must be answered (Escape does nothing). */
  dismissible?: boolean;
  onAnswer: (value: string | null) => void;
}

export function ConfirmDialog({
  open,
  title,
  description,
  actions,
  dismissible = true,
  onAnswer,
}: ConfirmDialogProps) {
  return (
    <AlertDialog
      open={open}
      dismissible={dismissible}
      onOpenChange={(next, details) => {
        if (!next) onAnswer(typeof details.returnValue === "string" ? details.returnValue : null);
      }}
    >
      <AlertDialogBackdrop />
      <AlertDialogContent className="card">
        <AlertDialogTitle>{title}</AlertDialogTitle>
        <AlertDialogDescription>{description}</AlertDialogDescription>
        <div className="row-acts">
          {actions.map((a) => (
            <AlertDialogClose
              key={a.value}
              value={a.value}
              className={a.solid ? "btn solid" : "btn quiet"}
            >
              {a.label}
            </AlertDialogClose>
          ))}
        </div>
      </AlertDialogContent>
    </AlertDialog>
  );
}
