import {
  SegmentedControl,
  SegmentedControlIndicator,
  SegmentedControlItem,
} from "@ui-sdk/react/segmented-control";
import type { ReactNode } from "react";

export type Surface = "today" | "scene" | "history";

interface ViewSwitchProps {
  value: Surface;
  onValueChange: (value: Surface) => void;
  sceneExtra?: ReactNode;
}

/** Today ↔ Scene ↔ History switch. Radio-group keyboard behavior comes from UI SDK. */
export function ViewSwitch({ value, onValueChange, sceneExtra }: ViewSwitchProps) {
  return (
    <SegmentedControl
      className="seg"
      aria-label="Surface"
      value={value}
      onValueChange={(next) => {
        if (next === "today" || next === "scene" || next === "history") onValueChange(next);
      }}
    >
      <SegmentedControlIndicator />
      <SegmentedControlItem value="today" data-name="today">
        Today{" "}
        <span aria-hidden="true">
          <kbd>T</kbd>
        </span>
      </SegmentedControlItem>
      <SegmentedControlItem value="scene" data-name="scene">
        Scene {sceneExtra}
      </SegmentedControlItem>
      <SegmentedControlItem value="history" data-name="history">
        History
      </SegmentedControlItem>
    </SegmentedControl>
  );
}
