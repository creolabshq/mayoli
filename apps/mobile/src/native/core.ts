import { type NativeModule, requireNativeModule } from "expo";
import { useSyncExternalStore } from "react";

import type { Command } from "./generated/Command";
import type { State } from "./generated/State";

declare class Core extends NativeModule<{ state(event: { state: string }): void }> {
  open(): string;
  send(command: string): void;
}

const core = requireNativeModule<Core>("Mayoli");
const watchers = new Set<() => void>();
let current: State | null = null;

const publish = (state: State | null) => {
  current = state;
  for (const watcher of watchers) watcher();
};

const parse = (state: string): State => JSON.parse(state);

core.addListener("state", ({ state }) => publish(parse(state)));

export const open = () => {
  try {
    publish(parse(core.open()));
  } catch {
    publish(null);
  }
};

const watch = (watcher: () => void) => {
  watchers.add(watcher);
  return () => {
    watchers.delete(watcher);
  };
};

export const useCore = () => useSyncExternalStore(watch, () => current);

export const useMayoli = () => {
  const state = useCore();
  if (!state) throw new Error("Mayoli is closed");
  return state;
};

export const useRobot = (key: string) => useMayoli().robots.find((robot) => robot.key === key);

export const send = (command: Command) => core.send(JSON.stringify(command));

export type { Change } from "./generated/Change";
export type { HostTrouble } from "./generated/HostTrouble";
export type { Network } from "./generated/Network";
export type { Offer } from "./generated/Offer";
export type { RobotView } from "./generated/RobotView";
export type { Sheet } from "./generated/Sheet";
export type { Status } from "./generated/Status";
export type { Trouble } from "./generated/Trouble";
export type { Voice } from "./generated/Voice";
export type { Settings } from "./settings";
export type { Command, State };
