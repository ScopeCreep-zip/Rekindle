// Plan E7.14 "Proof-run protocol", slice S-P3: which configs and spec files a
// proof run covers. Pure, so proof-run.ts and its unit tests
// (scripts/tests/proof-select.mjs) read the command line the same way.
//
//   pnpm test:app:proof                      every spec of solo, peers, native, budget
//   pnpm test:app:proof solo peers           those configs (`solo` is wdio.conf.ts)
//   pnpm test:app:proof --set network        the network proof's specs, in its order
//   pnpm test:app:proof peers --spec friend-dm --spec 'group-*'
//                                            only the specs whose name matches

/** pnpm test:app's configs, in its order. */
export const DEFAULT_CONFIGS = ["solo", "peers", "native", "budget"];

/**
 * A named set of specs: each config with the specs it runs from it, as their
 * names under that config's folder, without `.e2e.ts`.
 */
export type SpecSet = readonly (readonly [config: string, specs: readonly string[]])[];

/**
 * The network proof: the specs a change to the transport, routes or records
 * is proved on, peers first so a network fault shows early.
 */
const NETWORK: SpecSet = [
  [
    "peers",
    [
      "channel-typing",
      "community-live",
      "community-name-peer",
      "friend-dm",
      "game-lobby",
      "group-dm-departure",
      "group-invite-list",
      "group-voice",
      "own-message-ticks",
    ],
  ],
  ["devices-peers", ["call-end", "group-call-names", "video-tile-names", "voice-roster-peers"]],
  [
    "solo",
    [
      "identity",
      "identity-fingerprint",
      "group-replies",
      "device-reenrol",
      "key-status",
      "writer-credentials",
      "successor",
      "bans-live",
      "channel-denials",
      "leave-live",
      "post-admission",
      "permissions-live",
      "restricted-channel",
      "role-permissions",
      "own-posts",
      "forum-post",
      "members-panel-known",
      "mention-popup",
      "settings-recreate-execute",
      "friend-row-stable",
      "join-withdrawn",
      "local-search",
    ],
  ],
  ["devices", ["call-layout", "show-voice", "stage-request-denied", "voice-roster-beats"]],
  ["budget", ["route-paused"]],
];

export const SETS: Readonly<Record<string, SpecSet>> = { network: NETWORK };

/** What a proof run was asked to cover. */
export interface Selection {
  /** The configs to run, in order. */
  configs: string[];
  /** `--spec` patterns; empty means every spec. */
  patterns: string[];
  /** The named set, if one was asked for. */
  set: string | null;
}

/**
 * Read `pnpm test:app:proof`'s arguments.
 *
 * @throws when an option has no value, or names a set that doesn't exist.
 */
export function parseArgs(argv: readonly string[]): Selection {
  const configs: string[] = [];
  const patterns: string[] = [];
  let set: string | null = null;
  for (let i = 0; i < argv.length; i++) {
    const arg = argv[i];
    if (arg === "--spec" || arg === "--set") {
      const value = argv[++i];
      if (value === undefined || value.startsWith("--")) throw new Error(`${arg} needs a value`);
      if (arg === "--spec") patterns.push(value);
      else set = value;
    } else if (arg.startsWith("--")) {
      throw new Error(`unknown option ${arg}`);
    } else {
      configs.push(arg);
    }
  }
  if (set !== null && !(set in SETS))
    throw new Error(`no spec set named ${set} (sets: ${Object.keys(SETS).join(", ")})`);
  if (configs.length === 0)
    configs.push(...(set !== null ? SETS[set].map(([config]) => config) : DEFAULT_CONFIGS));
  return { configs, patterns, set };
}

/** The file name of a config: `solo` and `conf` are wdio.conf.ts. */
export function configFile(name: string): string {
  return name === "solo" || name === "conf" ? "wdio.conf.ts" : `wdio.${name}.conf.ts`;
}

/** A spec's short name: its file name without `.e2e.ts`. */
const short = (spec: string): string =>
  spec.slice(spec.lastIndexOf("/") + 1).replace(/\.e2e\.ts$/, "");

/**
 * Whether `pattern` (`*` stands for any text) matches the spec's short name
 * or its name under e2e/app/specs. A pattern may be written as the file is
 * (`e2e/app/specs/peers/friend-dm.e2e.ts`): the folder prefix and `.e2e.ts`
 * are dropped before it is compared.
 */
function matchesPattern(spec: string, pattern: string): boolean {
  const plain = pattern.replace(/^(\.\/)?(e2e\/app\/)?(specs\/)?/, "").replace(/\.e2e\.ts$/, "");
  const body = plain
    .split("*")
    .map((part) => part.replace(/[.+?^${}()|[\]\\]/g, "\\$&"))
    .join(".*");
  const re = new RegExp(`^${body}$`);
  return re.test(short(spec)) || re.test(spec.replace(/\.e2e\.ts$/, ""));
}

/**
 * The specs of `config` this run covers, from the ones its globs found
 * (`specs`, as names under e2e/app/specs): the named set's specs for that
 * config in the set's order, then only those a `--spec` pattern matches.
 *
 * @throws when the set doesn't list the config, or names a spec the config doesn't have.
 */
export function select(config: string, specs: readonly string[], selection: Selection): string[] {
  let chosen = [...specs];
  if (selection.set !== null) {
    const wanted = SETS[selection.set].find(([name]) => configFile(name) === configFile(config));
    if (wanted === undefined) throw new Error(`set ${selection.set} has no specs for ${config}`);
    chosen = wanted[1].map((name) => {
      const spec = specs.find((s) => short(s) === name);
      if (spec === undefined)
        throw new Error(`set ${selection.set} names ${name}, which ${config} doesn't run`);
      return spec;
    });
  }
  if (selection.patterns.length === 0) return chosen;
  return chosen.filter((spec) => selection.patterns.some((p) => matchesPattern(spec, p)));
}

/**
 * The whole run, decided before its first spec: each config with the specs
 * it runs, in order. `found` gives each config's specs as its globs found
 * them. A run that would cover nothing, or a pattern that names no spec, is
 * a mistake in the command, never a run that passes with nothing proved.
 *
 * @throws when a `--spec` pattern matches no spec, or no spec is selected.
 */
export function plan(
  selection: Selection,
  found: ReadonlyMap<string, readonly string[]>
): [config: string, specs: string[]][] {
  const run = selection.configs.map(
    (config) => [config, select(config, found.get(config) ?? [], selection)] as [string, string[]]
  );
  const all = run.flatMap(([, specs]) => specs);
  for (const pattern of selection.patterns)
    if (!all.some((spec) => matchesPattern(spec, pattern)))
      throw new Error(`--spec ${pattern} matches no spec of ${selection.configs.join(", ")}`);
  if (all.length === 0) throw new Error(`no spec is selected from ${selection.configs.join(", ")}`);
  return run;
}
