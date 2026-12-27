// Public data contract shared with src/silune/lab.rs.
export type LabPoint = [
  elapsedMs: number,
  xPermille: number,
  yPermille: number,
];
export type ButtonSample = [
  presses: number,
  rapidPairs: number,
  heldMs: number,
  longestMs: number,
];
export type LabFormat = "csv" | "json" | "pdf" | "png";
export type LabInterval = number | null;
export interface LabConditions {
  slot: number;
  target: 10000 | 15000 | 30000 | 60000;
  screen: [number, number];
  viewport: [number, number];
  scale: number;
  zoom: number;
  full: boolean;
  ended: "timeout" | "stopped" | "focus" | "switch" | "changed";
  activeMs: number;
  repeats: [number, number, number, number, number];
}
export interface LabReport {
  created: number;
  duration: number;
  moves: number;
  tied: number;
  gaps: number;
  hz: number | null;
  intervals: [LabInterval, LabInterval, LabInterval, LabInterval];
  bins: [number, number, number, number, number, number, number];
  buttons: [
    ButtonSample,
    ButtonSample,
    ButtonSample,
    ButtonSample,
    ButtonSample,
  ];
  wheel: [up: number, down: number, left: number, right: number];
  trace: LabPoint[];
  conditions?: LabConditions;
}
export interface LabUI {
  lang: string;
  animate: boolean;
  prefs: { pauseWave?: boolean };
  consumeLabQuick?: () => boolean;
  startLabQuick?: boolean;
  labReport?: number;
  consumeLabReport?: () => void;
  data: { monitors: import("./bridge").Monitor[] };
  notify: (message: string) => void;
  confirm: (dialog: {
    title: string;
    body: string;
    buttons: [string, boolean][];
  }) => Promise<boolean | undefined>;
  call: typeof import("./bridge").call;
}
export function Lab(props: { ui: LabUI }): {
  type: "div";
  props: { className: string };
  key: null;
};
