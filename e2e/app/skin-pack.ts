// Plan E7.14 S5: what each built-in skin declares, read from its package
// (crates/rekindle-skin/builtin/<id>.rkskin), so the skins spec can check the
// real app shows it. A package is a ZIP archive (rekindle-skin `package`)
// holding manifest.json and one DTCG tokens file per variant; this reads
// only those JSON members, through the central directory (PKWARE
// APPNOTE.TXT 6.3.10 §4.3.12, §4.3.16, §4.3.7), stored or deflated (§4.4.5
// methods 0 and 8).

import { readdirSync, readFileSync } from "node:fs";
import path from "node:path";
import { crc32, inflateRawSync } from "node:zlib";

export const BUILTIN_DIR = path.join(
  import.meta.dirname,
  "..",
  "..",
  "crates",
  "rekindle-skin",
  "builtin"
);

const EOCD = 0x06054b50;
const CENTRAL = 0x02014b50;
const LOCAL = 0x04034b50;

/** Every member of the archive `zip`, by name, uncompressed. */
export function members(zip: Buffer, file: string): Map<string, Buffer> {
  let eocd = -1;
  for (let i = zip.length - 22; i >= 0; i--) {
    if (zip.readUInt32LE(i) === EOCD) {
      eocd = i;
      break;
    }
  }
  if (eocd < 0) throw new Error(`${file}: no end of central directory record`);
  const count = zip.readUInt16LE(eocd + 10);
  let at = zip.readUInt32LE(eocd + 16);
  const out = new Map<string, Buffer>();
  for (let n = 0; n < count; n++) {
    if (zip.readUInt32LE(at) !== CENTRAL)
      throw new Error(`${file}: bad central directory entry ${n}`);
    const method = zip.readUInt16LE(at + 10);
    const size = zip.readUInt32LE(at + 20);
    const nameLen = zip.readUInt16LE(at + 28);
    const extraLen = zip.readUInt16LE(at + 30);
    const commentLen = zip.readUInt16LE(at + 32);
    const local = zip.readUInt32LE(at + 42);
    const name = zip.toString("utf8", at + 46, at + 46 + nameLen);
    at += 46 + nameLen + extraLen + commentLen;
    if (zip.readUInt32LE(local) !== LOCAL) throw new Error(`${file}: bad local header for ${name}`);
    const data = local + 30 + zip.readUInt16LE(local + 26) + zip.readUInt16LE(local + 28);
    const raw = zip.subarray(data, data + size);
    if (method === 0) out.set(name, raw);
    else if (method === 8) out.set(name, inflateRawSync(raw));
    else throw new Error(`${file}: ${name} uses compression method ${method}`);
  }
  return out;
}

/**
 * `entries` as a ZIP archive, every member stored (APPNOTE §4.4.5 method 0):
 * a local header and data per member, then the central directory and its
 * end record (§4.3.7, §4.3.12, §4.3.16), as `members` reads them.
 */
function writeZip(entries: Map<string, Buffer>): Buffer {
  const parts: Buffer[] = [];
  const central: Buffer[] = [];
  let offset = 0;
  for (const [name, data] of entries) {
    const nameBytes = Buffer.from(name, "utf8");
    const crc = crc32(data);
    const local = Buffer.alloc(30);
    local.writeUInt32LE(LOCAL, 0);
    local.writeUInt16LE(20, 4); // version needed
    local.writeUInt32LE(crc, 14);
    local.writeUInt32LE(data.length, 18);
    local.writeUInt32LE(data.length, 22);
    local.writeUInt16LE(nameBytes.length, 26);
    parts.push(local, nameBytes, data);
    const dir = Buffer.alloc(46);
    dir.writeUInt32LE(CENTRAL, 0);
    dir.writeUInt16LE(20, 4); // version made by
    dir.writeUInt16LE(20, 6); // version needed
    dir.writeUInt32LE(crc, 16);
    dir.writeUInt32LE(data.length, 20);
    dir.writeUInt32LE(data.length, 24);
    dir.writeUInt16LE(nameBytes.length, 28);
    dir.writeUInt32LE(offset, 42);
    central.push(dir, nameBytes);
    offset += 30 + nameBytes.length + data.length;
  }
  const dirBytes = Buffer.concat(central);
  const end = Buffer.alloc(22);
  end.writeUInt32LE(EOCD, 0);
  end.writeUInt16LE(entries.size, 8);
  end.writeUInt16LE(entries.size, 10);
  end.writeUInt32LE(dirBytes.length, 12);
  end.writeUInt32LE(offset, 16);
  return Buffer.concat([...parts, dirBytes, end]);
}

type Pieces = Record<string, { image: string }>;
export interface PackNode {
  id: string;
  role?: { kind?: string };
  art?: { normal?: Pieces; states?: Record<string, Pieces> };
  children?: PackNode[];
}
type Tree = { root?: PackNode[] };
interface PackManifest {
  windows?: Record<string, { tree?: Tree; popups?: Record<string, { tree?: Tree }> }>;
}

export function packNodes(nodes: PackNode[]): PackNode[] {
  return nodes.flatMap((n) => [n, ...packNodes(n.children ?? [])]);
}

export function readPack(file: string) {
  const entry = `${file === ACCESSIBLE_VARIANT.file ? ACCESSIBLE_VARIANT.after : file}.rkskin`;
  const zip = members(readFileSync(path.join(BUILTIN_DIR, entry)), entry);
  const bytes = zip.get("manifest.json");
  if (!bytes) throw new Error(`${entry}: no manifest.json`);
  const manifest = JSON.parse(bytes.toString("utf8")) as PackManifest;
  return { zip, windows: manifest.windows ?? {} };
}

/** The popup declarations for each launcher role, including InfoView requirements. */
export function packPopups(file: string): Map<string, boolean> {
  const { windows } = readPack(file);
  const popups = new Map<string, boolean>();
  const launchers = {
    main: ["buddy-list"],
    chat: ["chat", "group-chat"],
    community: ["community"],
  };
  for (const [frame, roles] of Object.entries(launchers)) {
    for (const [name, { tree }] of Object.entries(windows[frame]?.popups ?? {})) {
      const infoView = packNodes(tree?.root ?? []).some((node) => node.role?.kind === "infoView");
      for (const role of roles) popups.set(`${role}:${name}`, infoView);
    }
  }
  return popups;
}

/**
 * A package derived from the built-in `file` for a spec to import through
 * Settings → Import (the real library path): its manifest, renamed `name`
 * under the id `id`, changed by `edit`; every other member as shipped.
 */
function derivedPack(
  file: string,
  id: string,
  name: string,
  edit: (manifest: Record<string, unknown>) => void
): Buffer {
  const entry = `${file}.rkskin`;
  const zip = members(readFileSync(path.join(BUILTIN_DIR, entry)), entry);
  const bytes = zip.get("manifest.json");
  if (!bytes) throw new Error(`${entry}: no manifest.json`);
  const manifest = JSON.parse(bytes.toString("utf8")) as Record<string, unknown>;
  manifest.id = id;
  manifest.name = name;
  edit(manifest);
  zip.set("manifest.json", Buffer.from(JSON.stringify(manifest), "utf8"));
  return writeZip(zip);
}

/**
 * Symbiosis with its Friends row's Add Friend button pressing Show Voice
 * (plan E7.2 A). No faithful pack lays a Show Voice button in its main or
 * chat window (Xfire's ShowVoiceChatWindow lives in Symbiosis's in-game
 * overlay only, which returns with G15), so the specs import this through
 * Settings → Import, the real library path, and press that node.
 */
export const SHOW_VOICE_PACK = { name: "Show Voice Test", node: "FriendAddButton" };

export function showVoicePack(): Buffer {
  return derivedPack("symbiosis", "show-voice-test", SHOW_VOICE_PACK.name, (m) => {
    const node = findNode(
      (m.windows as Record<string, { tree: unknown }>).main.tree,
      SHOW_VOICE_PACK.node
    );
    if (!node) throw new Error(`symbiosis has no ${SHOW_VOICE_PACK.node}`);
    node.triggers = [{ on: { kind: "click" }, run: { kind: "showVoiceWindow" } }];
  });
}

/**
 * Symbiosis with a Search on its Friends row (FriendAddButton) and its Servers
 * row (RefreshServer), pressing `searchFor` (plan E7.2 G11). Symbiosis lays a
 * Search only on its Files (SearchFiles, Downloads' info) and Videos rows, and
 * no built-in pack lays one on Friends or Servers, so the spec imports this
 * through Settings → Import and presses those nodes; Files uses Symbiosis's
 * own SearchFiles.
 */
export const SEARCH_PACK = {
  name: "Search Test",
  friends: "FriendAddButton",
  servers: "RefreshServer",
  files: "SearchFiles",
};

export function searchPack(): Buffer {
  return derivedPack("symbiosis", "search-test", SEARCH_PACK.name, (m) => {
    const { tree, popups } = (m.windows as Record<string, {
      tree: unknown;
      popups: Record<string, { tree: unknown }>;
    }>).main;
    for (const id of [SEARCH_PACK.friends, SEARCH_PACK.servers]) {
      const node = findNode(tree, id);
      if (!node) throw new Error(`symbiosis has no ${id}`);
      node.triggers = [{ on: { kind: "click" }, run: { kind: "searchFor" } }];
    }
    const info = findNode(popups.MainInfoViewPopup.tree, "MainInfoViewButton");
    if (!info) throw new Error("the search fixture has no InfoView control");
    info.triggers = [{ on: { kind: "click" }, run: { kind: "downloadInfo" } }];
  });
}

/** The node `id` in `tree` (a manifest window's `tree`), anywhere under it. */
function findNode(tree: unknown, id: string): Record<string, unknown> | undefined {
  if (Array.isArray(tree)) {
    for (const n of tree) {
      const found = findNode(n, id);
      if (found) return found;
    }
  } else if (tree !== null && typeof tree === "object") {
    const n = tree as Record<string, unknown>;
    if (n.id === id) return n;
    for (const v of Object.values(n)) {
      const found = findNode(v, id);
      if (found) return found;
    }
  }
  return undefined;
}

/** One variant of a skin: its base and every colour token it declares (DTCG path → `#rrggbb[aa]`). */
interface SkinVariant {
  base: "dark" | "light";
  colours: Record<string, string>;
}

export interface SkinPack {
  /** The package file's stem (`xslimfire`). */
  file: string;
  /** The manifest's name, as Settings → Appearance lists it. */
  name: string;
  variants: SkinVariant[];
}

/** The `$type: "color"` leaves of a DTCG tokens document, by dot path. */
function colourLeaves(
  node: Record<string, unknown>,
  prefix: string,
  out: Record<string, string>
): void {
  for (const [key, value] of Object.entries(node)) {
    if (value === null || typeof value !== "object") continue;
    const leaf = value as Record<string, unknown>;
    if ("$value" in leaf) {
      if (leaf.$type === "color" && typeof leaf.$value === "string")
        out[prefix + key] = leaf.$value.toLowerCase();
    } else {
      colourLeaves(leaf, `${prefix + key}.`, out);
    }
  }
}

const BUILTIN_RS = path.join(
  import.meta.dirname,
  "..",
  "..",
  "crates",
  "rekindle-skin",
  "src",
  "builtin.rs"
);

/**
 * The packages the app ships as built-in skins, in its order: the
 * `include_bytes!` of `rekindle_skin::builtin::PACKS`. The directory also
 * holds the sound banks (`classic`, `defaults`), which are not skins.
 */
function shippedFiles(): string[] {
  const src = readFileSync(BUILTIN_RS, "utf8");
  const packs = src.slice(src.indexOf("pub const PACKS"));
  const files = [...packs.matchAll(/include_bytes!\("\.\.\/builtin\/([\w-]+\.rkskin)"\)/g)].map(
    (m) => m[1]
  );
  if (files.length === 0) throw new Error("no packages found in rekindle_skin::builtin::PACKS");
  const present = new Set(readdirSync(BUILTIN_DIR));
  for (const f of files)
    if (!present.has(f)) throw new Error(`PACKS names ${f}, which is not in ${BUILTIN_DIR}`);
  return files;
}

/**
 * A pack's name as the Host serves it (plan BR, rekindle-skin
 * skin_tree/brand.rs `name`): without the word "Xfire" (or "Xfire's"), any
 * case, and "Xfire" alone is "Classic". Settings lists skins by this name.
 */
function servedName(name: string): string {
  const plain = name
    .split(/\s+/)
    .filter((w) => w !== "")
    .filter((w) => {
      const stem = w.replace(/[^A-Za-z0-9]+$/, "");
      return (stem.endsWith("'s") ? stem.slice(0, -2) : stem).toLowerCase() !== "xfire";
    })
    .join(" ");
  return plain === "" ? "Classic" : plain;
}

/** The conforming alternate the Host serves after Symbiosis (plan SK14): Symbiosis re-laid at serve time, no file of its own. */
export const ACCESSIBLE_VARIANT = {
  file: "symbiosis-access",
  name: "Symbiosis (Accessible)",
  after: "symbiosis",
};

/**
 * Whether the Host serves built-in `file` with no control under 24 px (plan
 * SK14), from the reviewed golden of every short target it serves
 * (`skin_tree/goldens/targets-short.txt`, one `<pack> <window>: …` line per
 * target): the picker's line and its pointer follow that verdict, so a
 * check expects it by pack, not by which file is the accessible variant
 * (Linux skc46t: Classic and Combat serve none and read "Meets target
 * sizes", which the check called wrong).
 */
export function conforming(file: string): boolean {
  return !shortGolden().some((line) => line.split(" ")[0] === file);
}

/** The lines of the reviewed golden of every short target the Host serves. */
function shortGolden(): string[] {
  return readFileSync(
    path.join(BUILTIN_DIR, "..", "src", "skin_tree", "goldens", "targets-short.txt"),
    "utf8"
  ).split("\n");
}

/**
 * The controls built-in `file` serves short in its buddy list and its
 * community window, from their pack's geometry (the reviewed golden's
 * `<pack> Main: <node>` and `<pack> Community: <node>` lines, grips and
 * popups aside), as `buddy-list: <node>` and `community: <node>`.
 */
export function servedShort(file: string): Set<string> {
  const windows: Record<string, string> = { Main: "buddy-list", Community: "community" };
  const out = new Set<string>();
  for (const line of shortGolden()) {
    const m = /^(\S+) (Main|Community): (\S+) /.exec(line);
    if (m?.[1] === file && !line.endsWith("(grip)")) out.add(`${windows[m[2]]}: ${m[3]}`);
  }
  return out;
}

/**
 * The inner size a skin switch asks for the window (`src-tauri`
 * `windows/shape/sizing.rs` `preferred`): on each axis the built-in `file`'s
 * own default for that window (`sizeHints.defaultWidth/defaultHeight`), else
 * the window kind's `base` size, held within the served `limits`.
 */
export function switchSize(
  file: string,
  window: "main" | "chat",
  base: { width: number; height: number },
  limits: { min: { width: number; height: number }; max: { width?: number; height?: number } }
): { width: number; height: number } {
  const entry = `${file === ACCESSIBLE_VARIANT.file ? ACCESSIBLE_VARIANT.after : file}.rkskin`;
  const zip = members(readFileSync(path.join(BUILTIN_DIR, entry)), entry);
  const bytes = zip.get("manifest.json");
  if (!bytes) throw new Error(`${entry}: no manifest.json`);
  const manifest = JSON.parse(bytes.toString("utf8")) as {
    windows?: Record<string, { sizeHints?: { defaultWidth?: number; defaultHeight?: number } }>;
  };
  const hints = manifest.windows?.[window]?.sizeHints ?? {};
  const held = (preferred: number, min: number, max: number | undefined): number =>
    Math.min(Math.max(preferred, min), max ?? Number.POSITIVE_INFINITY);
  return {
    width: held(hints.defaultWidth ?? base.width, limits.min.width, limits.max.width),
    height: held(hints.defaultHeight ?? base.height, limits.min.height, limits.max.height),
  };
}

/** Every built-in skin the app ships, in its order, as its manifest and tokens declare it, by its served name. */
export function builtinPacks(): SkinPack[] {
  const packs: SkinPack[] = [];
  for (const entry of shippedFiles()) {
    const zip = members(readFileSync(path.join(BUILTIN_DIR, entry)), entry);
    const manifestBytes = zip.get("manifest.json");
    if (!manifestBytes) throw new Error(`${entry}: no manifest.json`);
    const manifest = JSON.parse(manifestBytes.toString("utf8")) as {
      name: string;
      variants: { base: "dark" | "light"; tokens: string }[];
    };
    const variants = manifest.variants.map((v) => {
      const tokens = zip.get(v.tokens);
      if (!tokens) throw new Error(`${entry}: variant tokens ${v.tokens} missing`);
      const colours: Record<string, string> = {};
      colourLeaves(JSON.parse(tokens.toString("utf8")) as Record<string, unknown>, "", colours);
      return { base: v.base, colours };
    });
    const file = entry.replace(/\.rkskin$/, "");
    packs.push({ file, name: servedName(manifest.name), variants });
    // Its tokens are Symbiosis's; only the layout is re-laid.
    if (file === ACCESSIBLE_VARIANT.after)
      packs.push({ file: ACCESSIBLE_VARIANT.file, name: ACCESSIBLE_VARIANT.name, variants });
  }
  return packs;
}

const TOKENS_CSS = path.join(
  import.meta.dirname,
  "..",
  "..",
  "src",
  "styles",
  "generated",
  "tokens.css"
);

/**
 * The registry's default value of each custom property on `base`
 * (src/styles/generated/tokens.css, written by `cargo xtask
 * gen-skin-registry`): the `@theme` block holds the dark defaults, and
 * `:root[data-skin-base="light"]` overrides some of them.
 */
export function baseDefaults(base: "dark" | "light"): Record<string, string> {
  const css = readFileSync(TOKENS_CSS, "utf8");
  const block = (start: string): Record<string, string> => {
    const from = css.indexOf(start);
    if (from < 0) throw new Error(`tokens.css has no ${start} block`);
    const body = css.slice(css.indexOf("{", from) + 1, css.indexOf("}", from));
    const out: Record<string, string> = {};
    for (const m of body.matchAll(/(--[\w-]+):\s*([^;]+);/g)) out[m[1]] = m[2].trim().toLowerCase();
    return out;
  };
  const dark = block("@theme {");
  return base === "dark" ? dark : { ...dark, ...block(':root[data-skin-base="light"] {') };
}
