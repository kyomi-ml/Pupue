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
}
export interface LabUI {
  lang: string;
  animate: boolean;
  prefs: { pauseWave?: boolean };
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
