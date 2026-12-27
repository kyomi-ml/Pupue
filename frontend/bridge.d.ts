import type { LabReport } from "./lab";

export type PreferenceLanguage =
  | "auto"
  | "ru"
  | "en"
  | "de"
  | "fr"
  | "es"
  | "pt"
  | "tr"
  | "zh"
  | "ja"
  | "ko"
  | "it";
export interface Preferences {
  still: boolean;
  opaque: boolean;
  highContrast?: boolean;
  transparency?: number;
  recentCommands?: string[];
  pauseWave?: boolean;
  scale?: 90 | 100 | 110;
  onboarded?: boolean;
  compactSize?: "nano" | "mini" | "compact";
  lang?: PreferenceLanguage;
  uiSounds?: boolean;
  soundVolume?: number;
}
export interface Monitor {
  index: number;
  name: string;
  width: number;
  height: number;
  model?: string | null;
  hz?: number | null;
}
export interface Probe {
  ok: boolean;
  atMs: number;
  firmware: number | null;
  protocol: number | null;
  mouse: boolean | null;
  error: "not_found" | "no_reply" | null;
}
export type FieldValue = string | boolean | number | number[] | string[];
export type Values = Record<string, FieldValue>;
export interface Field {
  key: string;
  label: string;
  hint: string;
  kind:
    | "int"
    | "float"
    | "bool"
    | "choice"
    | "int_choice"
    | "rgb"
    | "hsv"
    | "text";
  choices: (number | string)[];
  min: number | null;
  max: number | null;
  default: FieldValue;
  unit: string;
  portable: boolean;
}
interface StateBase {
  sound?: boolean;
  autostart?: boolean;
  checked: boolean;
  connected: boolean;
  // During the firmware wizard the host omits the trigger flag.
  trigger?: boolean;
  paused: boolean;
  page?: number;
}
export interface OfflineState extends StateBase {
  standalone: true;
  connected: false;
  trigger: false;
  paused: true;
  lastProbe: Probe | null;
}
interface PixelConditions {
  width: number;
  height: number;
  x: number;
  y: number;
  monitor: number;
  rgb: string;
  tolerance: number;
  captureFps: number;
}
type Six = [number, number, number, number, number, number];
type PixelResult = { conditions: PixelConditions } & (
  | { outcome: "geometry" | "contrast" }
  | {
    outcome: "pass" | "missed" | "unverified" | "falseClicks" | "early"
      | "expired" | "interrupted" | "cancelled";
    clicks: Six;
    falseClicks: number;
    firstMs: [number | null, number | null];
    interval: { count: number; meanMs: number; minMs: number; maxMs: number } | null;
    frames: Six;
    invalid: Six;
  }
);
export interface LiveState extends StateBase {
  standalone?: false;
  revision?: number;
  connection?: number;
  firmware?: number | null;
  protocol?: number | null;
  stop?: boolean | null;
  armed?: boolean;
  boardAgeMs?: number | null;
  observation?: "waiting" | "timeout" | "mouse" | "display" | "stopped" | null;
  canResume?: boolean;
  pixel?: {
    active: number | null;
    blocked: "offline" | "inactive" | "gate" | "interrupted" | "release" | null;
    conditions: PixelConditions;
    last: PixelResult | null;
  };
  blocked?: boolean;
  capable?: boolean;
  canFlash?: boolean;
  values?: Values;
  fps?: number;
  frames?: number;
  errors?: number;
  wizard?: {
    stage: string;
    message: string;
    backup: string | null;
    canCancel: boolean;
    canConfirm: boolean;
    finished: boolean;
    cancelled: boolean;
  } | null;
}
export type State = OfflineState | LiveState;
export interface Init {
  desktopOnly?: boolean;
  profileName?: string | null;
  version: string;
  schema: Field[];
  values: Values;
  state: State;
  monitors: Monitor[];
  pictures: { logo: string; mouse: string; monitor: string };
  prefs?: Preferences;
  firstRun?: boolean;
  sound?: boolean;
  autostart?: boolean;
}
type Toggle = { enabled: boolean };
type Confirmation = { confirmed: true };
type Named = { name: string };
type Renamed = Named & { newName: string };
type PickId = { id: string };
interface Resolution {
  key: string;
  disk: FieldValue;
  use_draft: boolean;
}
interface Conflict {
  key: string;
  base: FieldValue;
  disk: FieldValue;
  draft: FieldValue;
}
type SaveResponse =
  | { conflicts: Conflict[] }
  | {
      profileName?: string | null;
      values: Values;
      applied: { state?: State; status?: string; error?: string };
    };
type ProfileList = {
  profileName?: string | null;
  presets: string[];
  limit: number;
  revisions: (PickId & { stamp: string })[];
};
type ProfilePreview = {
  edits: Values;
  changes: { key: string; before: FieldValue; after: FieldValue }[];
  skipped: string[];
};
interface PresetLabel {
  name: string;
  folder?: string;
  usedAt?: number;
  uses?: number;
  note?: string;
  tags?: string;
  icon?: number;
  starred?: boolean;
  archived?: boolean;
}
interface Draft {
  base: Values;
  edits: Values;
}
type WorkspaceRequest =
  | { key: "library"; record: PresetLabel[] | null }
  | { key: "draft"; record: Draft | null };
interface Diagnosis {
  issues: {
    code: string;
    title?: string;
    action?: string;
    action_label?: string;
    count?: number;
  }[];
  quality: unknown;
  frame_health: unknown;
  rows: { label: string; value: string; tone?: string | null }[];
  last_reply_age_s?: number | null;
}
export type VaultRequest =
  | { operation: "list" | "export" }
  | { operation: "create"; confirmed: true }
  | { operation: "restore"; id: string; confirmed: true }
  | { operation: "preview"; content: string }
  | { operation: "import"; content: string; names: string[]; confirmed: true };
export interface VaultCopy {
  id: string;
  time: string | null;
  files: string[];
  bytes: number;
  presets: number | null;
  status: "legacy" | "verified" | "invalid";
}
export type VaultResponse =
  | { copies: VaultCopy[] }
  | { content: string; names: string[] }
  | { folder: string; edits: Values }
  | { names: string[]; conflicts: string[]; room: number; fields: Record<string, Values> }
  | { imported: number };
type SessionList = {
  offset: number;
  total: number;
  skipped: number;
  sessions: (PickId & {
    pinned: boolean;
    fps_history?: number[];
    [k: string]: unknown;
  })[];
};
type Details = Record<string, unknown>;
export interface ProcessSample {
  atMs: number;
  cpuMs: number | null;
  processors: number | null;
  workingMiB: number;
  privateMiB: number;
}
export type DistributionRequest =
  | { channel: "stable" | "preview" | "offline"; op: "check" }
  | {
      channel: "offline";
      op: "stage";
      version: string;
      token: string;
      confirmed: true;
    }
  | { channel: "offline"; op: "rollback"; version: string; confirmed: true };
export type DistributionReply =
  | { status: "newer" | "current"; version: string }
  | {
      status: "old" | "verified";
      version: string;
      token: string;
      archives: string[];
    }
  | { status: "ready"; version: string; rollback: boolean; msi: boolean }
  | {
      status:
        | "missing"
        | "network"
        | "invalid"
        | "none"
        | "storage"
        | "exists"
        | "changed";
      archives?: string[];
    };

// Tuples are [payload, reply]. The bridge, never the caller, owns sequence
// numbers and attaches the current connection epoch to requests.
export interface BridgeActions {
  init: [void, Init];
  state: [void, State];
  probe: [void, Probe & { state: OfflineState }];
  monitors: [void, { monitors: Monitor[] }];
  devices: [
    void,
    { mice: { index: number; name: string }[]; monitors: Monitor[] },
  ];
  labLoad: [void, LabReport[]];
  performanceSample: [void, ProcessSample | null];
  labSave: [{ reports: LabReport[]; expected: LabReport[] }, { saved: number }];
  labDisplay: [{ index: number; width: number; height: number }, { active: boolean }];
  labRestore: [void, { active: boolean }];
  preferences: [{ prefs: Preferences }, Preferences];
  autostart: [Toggle, Toggle];
  sound: [Toggle, Toggle];
  pause: [Toggle, LiveState];
  resumeSession: [Confirmation, LiveState];
  pixelStart: [Confirmation & { lang: PreferenceLanguage }, LiveState];
  pixelCancel: [{ run: number }, LiveState];
  trigger: [Toggle, LiveState];
  reconnect: [void, LiveState];
  firmwareInfo: [void, { verified: boolean; summary: string }];
  confirmWrite: [Confirmation, LiveState];
  cancelWrite: [void, LiveState];
  endWizard: [void, LiveState];
  flash: [Confirmation, LiveState];
  save: [
    { original: Values; edits: Values; resolutions?: Resolution[] },
    SaveResponse,
  ];
  reload: [void, { values: Values; profileName?: string | null }];
  profiles: [void, ProfileList];
  vault: [VaultRequest, VaultResponse];
  presetSave: [Named, ProfileList];
  presetRename: [Renamed, ProfileList];
  presetDuplicate: [Renamed, ProfileList];
  presetDelete: [Named, ProfileList];
  presetRead: [Named, ProfilePreview];
  revisionRead: [PickId, ProfilePreview];
  presetExport: [Named | undefined, { filename: string; content: string }];
  presetImport: [
    { name?: string; content: string },
    ProfileList | ProfilePreview,
  ];
  workspaceLoad: [{ key: "library" | "draft" }, PresetLabel[] | Draft | null];
  workspaceSave: [WorkspaceRequest, { saved: true }];
  doctor: [void, Diagnosis];
  sessions: [{ offset?: number } | undefined, SessionList];
  sessionCompare: [
    PickId & { other: string },
    { before: Details; after: Details },
  ];
  sessionPin: [PickId & { pinned: boolean; offset?: number }, SessionList];
  bundlePreview: [
    void,
    PickId & { contents: Record<string, string>; files: unknown[] },
  ];
  bundleSave: [
    PickId,
    { saved: true; folder: string | null; files: unknown[] },
  ];
  retentionPreview: [{ max_bytes: number }, PickId & { files: unknown[] }];
  retentionApply: [PickId, { removed: number }];
  restorePoint: [Confirmation, PickId];
  checkLocal: [void, { version: string }];
  updates: [void, { version: string | null }];
  distribution: [DistributionRequest, DistributionReply];
}
export type Action = keyof BridgeActions;
export type Reply<A extends Action> = BridgeActions[A][1];
export type Payload<A extends Action> = BridgeActions[A][0];
export type RequestArgs<A extends Action> = [Payload<A>] extends [void]
  ? []
  : undefined extends Payload<A>
    ? [args?: Payload<A>]
    : [args: Payload<A>];

export function call<A extends Action>(
  action: A,
  ...args: RequestArgs<A>
): Promise<Reply<A>>;
export function frame(
  action: "full" | "close" | "minimize" | "pin" | "unpin" | "escape",
): void;
export function frame(action: "mini", edge?: Preferences["compactSize"]): void;
export function frame(
  action: "compactSize",
  edge: NonNullable<Preferences["compactSize"]>,
): void;
export function frame(
  action: "resize",
  edge: 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8,
): void;
export function equal(a: unknown, b: unknown): boolean;
export function text(value: unknown): string;
export const names: string[];
export const triggerGroups: string[][];
export const aimGroups: string[][];
export const recoil: string[];
export function route(key: string): [page: number, tab: number];
