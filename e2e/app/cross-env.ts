import path from "node:path";

export function crossEnvironment() {
  const role = process.env.REKINDLE_CROSS_ROLE;
  if (role !== "mac" && role !== "linux") {
    throw new Error("Set REKINDLE_CROSS_ROLE=mac for Alice or REKINDLE_CROSS_ROLE=linux for Bob");
  }
  const directory = process.env.REKINDLE_CROSS_BATONS;
  if (!directory) throw new Error("Set REKINDLE_CROSS_BATONS to this run's local baton directory");
  return { role, directory: path.resolve(directory), batonTimeout: crossBatonTimeout() };
}

/**
 * How long a machine waits for the other's baton. Read on its own so a
 * tool that only loads the WebdriverIO config (knip) needs no role.
 */
export function crossBatonTimeout(): number {
  const duration = process.env.REKINDLE_CROSS_BATON_TIMEOUT_MS;
  const batonTimeout = duration === undefined ? 600_000 : Number(duration);
  if (!Number.isSafeInteger(batonTimeout) || batonTimeout < 1 || batonTimeout > 3_600_000) {
    throw new Error("REKINDLE_CROSS_BATON_TIMEOUT_MS must be an integer from 1 to 3600000");
  }
  return batonTimeout;
}
