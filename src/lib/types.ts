export type PhaseName = "idle" | "focus" | "focusOver" | "break" | "breakOver" | "gapPending";

export interface TaskView {
  id: string;
  title: string;
  estimate: number | null;
  doneAt: number | null;
  createdAt: number;
  pomodoros: number;
  focusMs: number;
  partialMs: number;
}

export interface GapEdit {
  gapId: string;
  maxMinutes: number;
  extraMin: number;
  taskTitle: string | null;
}

export interface DayStats {
  pomodoros: number;
  focusMs: number;
  partialMs: number;
}

export interface Snapshot {
  phase: PhaseName;
  nowMs: number;
  sessionId: string | null;
  taskId: string | null;
  taskTitle: string | null;
  paused: boolean;
  deadlineMs: number | null;
  remainingMs: number | null;
  gapStartMs: number | null;
  badge: boolean;
  breakDeadlineMs: number | null;
  awayMs: number | null;
  gapEdit: GapEdit | null;
  today: DayStats;
  tasks: TaskView[];
}

export type CommandError =
  | { code: "invalid"; message: string }
  | { code: "notAllowed"; message: string }
  | { code: "notFound"; message: string }
  | { code: "storage"; message: string };

export type GapAnswer = "keep" | "discard";

export type AuthMode = "signIn" | "register";

export interface Account {
  id: string;
  email: string | null;
  name: string | null;
}

export interface AuthView {
  status: "unconfigured" | "signedOut" | "pending" | "signedIn" | "needsSignIn" | "preview";
  mode: AuthMode | null;
  account: Account | null;
  message: string | null;
}
