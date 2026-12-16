import { createToaster, Toast, ToastAction, ToastRegion, ToastTitle } from "@ui-sdk/react/toast";
import "./Toasts.css";

const toaster = createToaster({ duration: 2200 });

/** Short status line, announced to screen readers without taking focus. */
export function showToast(text: string) {
  toaster.dismiss();
  toaster(text);
}

export interface ToastActionOptions {
  label: string;
  onAction: () => Promise<unknown> | undefined;
}

/** Status line with one action (like Undo). Waits 6 s and pauses while hovered or focused. */
export function showActionToast(text: string, action: ToastActionOptions) {
  toaster.dismiss();
  toaster(text, { duration: 6000, action });
}

export function Toasts() {
  return (
    <ToastRegion className="toasts" toaster={toaster} aria-label="Notifications">
      {() => (
        <Toast>
          <ToastTitle />
          <ToastAction className="toast-action" data-variant="solid" />
        </Toast>
      )}
    </ToastRegion>
  );
}
