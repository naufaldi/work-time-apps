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
  /** When Start fresh archived it; null while it is in Today. */
  archivedAt: number | null;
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

export interface WaterNudge {
  id: string;
  at: number;
  /** True for a timed reminder, false for a card raised at break start. */
  timed: boolean;
}

/** A saved preset: what a chip, the header drop or a "Drank" answer logs. */
export interface Serving {
  id: string;
  name: string;
  ml: number;
}

/** One of today's drinks. `ml` is null for a drink logged before amounts existed. */
export interface DrinkView {
  id: string;
  at: number;
  ml: number | null;
  name: string | null;
}

export interface WaterView {
  enabled: boolean;
  intervalMin: number;
  /** Personal target in drinks; exclusive with `targetMl`. */
  target: number | null;
  drinksToday: number;
  nudge: WaterNudge | null;
  timedMin: number | null;
  nextReminderAt: number | null;
  lastDrinkId: string | null;
  /** Millilitres logged today, from drinks whose amount is known. */
  mlToday: number;
  /** Today's drinks with no recorded amount. Never given a guessed volume. */
  unknownToday: number;
  targetMl: number | null;
  /** Work hours, minutes after local midnight; null when reminders may come any time. */
  hoursFrom: number | null;
  hoursTo: number | null;
  /** While break reminders are on: the earliest moment a break brings one. */
  nextBreakAfter: number | null;
  servings: Serving[];
  defaultServingId: string;
  /** Today's drinks, newest first. */
  drinks: DrinkView[];
}

/** What to log: a saved serving, a typed amount, or (neither) the header's serving. */
export interface DrinkInput {
  servingId?: string;
  ml?: number;
  name?: string;
}

export type WaterKind = "drank" | "skip";

export interface WaterSettings {
  enabled: boolean;
  intervalMin: number;
  target: number | null;
  timedMin: number | null;
}

export interface Snapshot {
  profile: string;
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
  /** Categories already used in this profile, most used first (P15 suggestions). */
  categories: string[];
  /** Category of the session the timer is on; null when nothing is running. */
  sessionCategory: string | null;
  today: DayStats;
  /** Today's to-dos; archived ones are left out. */
  tasks: TaskView[];
  /** To-dos from before today that Start fresh would archive now (NAU-353). */
  olderTaskIds: string[];
  /** Archived to-dos, most recently archived first, with their kept effort. */
  archived: TaskView[];
  water: WaterView;
  /** The landscape Scene draws behind the timer (NAU-386); a view choice only. */
  scenery: Scenery;
}

export type Scenery = "hills" | "coast" | "pines";

/** The mini window's one action, as the button showed it (Rust re-checks it). */
export type MiniAction = "startFocus" | "pause" | "resume" | "startBreak" | "showMain";

export interface MiniView {
  alwaysOnTop: boolean;
}

/** What the operating system says about Work Time's notifications. */
export type OsPermission = "granted" | "denied" | "notDetermined" | "unknown";

/** The per-computer notification switch and the OS state behind it. */
export interface NotifyView {
  enabled: boolean;
  platform: "macos" | "windows" | "other" | "preview";
  permission: OsPermission;
  canRequest: boolean;
  canOpenSettings: boolean;
  detail: string | null;
}

export interface HistoryDay {
  day: string;
  focusMs: number;
}

export interface HistoryEntry {
  id: string;
  kind: "focus" | "break";
  startMs: number;
  endMs: number;
  countedMs: number;
  category: string;
  outcome: "completed" | "partial" | null;
  taskId: string | null;
  taskTitle: string | null;
  extraMin: number;
  /** The session's Outside-cycle gap when it starts on this day; null otherwise. */
  gapId: string | null;
  /** Whole minutes that gap allows, once it has ended; null while it is still open. */
  maxExtraMin: number | null;
  thisDevice: boolean;
}

export interface CategoryTotal {
  name: string;
  kind: "focus" | "break";
  ms: number;
}

export interface DayHistory {
  day: string;
  focusMs: number;
  breakMs: number;
  partialMs: number;
  pomodoros: number;
  tasksCompleted: number;
  drinksLogged: number;
  categories: CategoryTotal[];
  entries: HistoryEntry[];
}

export interface HistoryWeek {
  profile: string;
  weekStart: string;
  today: string;
  days: HistoryDay[];
  selected: DayHistory;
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

export interface SyncView {
  state:
    | "off"
    | "unconfigured"
    | "syncing"
    | "synced"
    | "offline"
    | "needsSignIn"
    | "error"
    | "deleted"
    | "preview";
  pending: number;
  lastSyncedAt: number | null;
  message: string | null;
  mergeOffer: { tasks: number; sessions: number; drinks: number } | null;
}

export interface AuthView {
  status: "unconfigured" | "signedOut" | "pending" | "signedIn" | "needsSignIn" | "preview";
  mode: AuthMode | null;
  account: Account | null;
  message: string | null;
}

export interface Meeting {
  id: string;
  title: string;
  startMs: number;
  endMs: number;
  color: string | null;
}

export interface CalendarView {
  status: "unavailable" | "signedOut" | "notConnected" | "pending" | "connected";
  epoch: number;
  email: string | null;
  meetings: Meeting[];
  fetchedAtMs: number | null;
  stale: boolean;
  message: string | null;
}

export type ExportFormat = "csv" | "json";

/** Where an export was saved. */
export interface SavedExport {
  fileName: string;
  folder: string;
}
