import { run } from "./run";

export { run, execute, createModel } from "./run";
export { makePlan, PlanError } from "./plan";
export { mapUsage } from "./usage";
export type * from "./types";

/** Engines that load a plain script find the entry point here. */
(globalThis as Record<string, unknown>).deluAiHarness = { run, version: "1" };
