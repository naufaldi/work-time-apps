import { createToaster, Toast, ToastRegion, ToastTitle } from "@ui-sdk/react/toast";

const toaster = createToaster({ duration: 2200 });

/** Short status line, announced to screen readers without taking focus. */
export function showToast(text: string) {
  toaster.dismiss();
  toaster(text);
}

export function Toasts() {
  return (
    <ToastRegion className="toasts" toaster={toaster} aria-label="Notifications">
      {() => (
        <Toast>
          <ToastTitle />
        </Toast>
      )}
    </ToastRegion>
  );
}
