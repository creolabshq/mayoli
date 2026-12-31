import { act } from "@testing-library/react-native";

import type { Command, RobotView, Sheet, State, Status } from "../src/native/core";

type Listener = (event: { state: string }) => void;

let state: State | null = null;
const listeners = new Set<Listener>();
export const sent: Command[] = [];

export const nativeModule = {
  open: () => {
    if (!state) throw new Error("keychain");
    return JSON.stringify(state);
  },
  send: (command: string) => {
    sent.push(JSON.parse(command));
  },
  addListener: (_: "state", listener: Listener) => {
    listeners.add(listener);
    return { remove: () => listeners.delete(listener) };
  },
};

export const store = (next: State | null) => {
  state = next;
  sent.length = 0;
};

export const publish = (next: State) =>
  act(async () => {
    state = next;
    for (const listener of listeners) listener({ state: JSON.stringify(next) });
  });

export const sheet = {
  id: "bebes-animaux",
  title: "Les bébés animaux",
  author: "Mayoli",
  authorKey: "cd".repeat(32),
  version: 2,
  changes: "Quatre nouvelles annonces",
  minimumAge: 5,
  language: "fr",
  readingRequired: false,
  hardware: "Micro et haut-parleur",
  reportUrl: "https://example.org/signaler",
  fingerprint: "5f".repeat(32),
  size: 2_980_000,
  computes: false,
  motion: false,
  bundled: true,
  blocked: null,
} satisfies Sheet;

export const status = {
  devices: [
    { id: 1, name: "Téléphone de Camille", key: "01".repeat(32), controller: true },
    { id: 2, name: "Ordinateur du salon", key: "02".repeat(32), controller: false },
  ],
  host: 2,
  routes: { lan: false, tailscale: false },
  revision: 7,
  hostReady: false,
  hostTrouble: null,
  voiceGame: null,
  listening: false,
  playing: false,
  alert: false,
  address: "192.168.1.20",
  candidate: null,
  invitation: null,
  games: [],
  next: null,
  calm: false,
  notices: 0,
  limits: { file: 3_000_000, free: 6_000_000, computes: false, motion: true },
} satisfies Status;

export const robot = {
  key: "ab12".repeat(16),
  address: "192.168.1.20",
  reach: "online",
  me: 1,
  status,
  changes: [],
  offers: [{ fingerprint: sheet.fingerprint, installed: false, trouble: null }],
  recallPending: false,
  rehearsed: false,
} satisfies RobotView;

export const empty = {
  robots: [],
  library: [sheet],
  pairing: null,
  trouble: null,
  busy: false,
  levels: { easy: 10, medium: 6, hard: 6 },
  voice: { stage: "missing", received: 0, size: 1_762_885_037 },
  awake: false,
} satisfies State;

export const withRobot = (view: Partial<RobotView>, change: Partial<Status> = {}): State => ({
  ...empty,
  robots: [{ ...robot, status: { ...status, ...change }, ...view }],
});
