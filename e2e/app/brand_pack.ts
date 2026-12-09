// The nodes that show Xfire's mark, and whether a window draws the Rekindle
// mark on each (owner ruling 2026-11-23, plan BR; CLAUDE.md "1:1 Xfire look,
// Rekindle brand"). A pack reuses its mark under other names: Xfire
// Classic's chat and community title bars lay `TheChatX` and
// `TheChatXCover` from the buddy list's `TheX` and `TheXCover`
// (`xfirechatwindow.xml:12-17`), each node's art in a file of its own. So a
// node shows the mark when it is a logo or one of Xfire's mark decor (as
// rekindle-skin's `brand::branded`), or when it paints an image whose bytes
// are one of those nodes' images, read from the built-in's own package.

import { readFileSync } from "node:fs";
import path from "node:path";
import { imageDigest } from "./brand_digest.ts";
import { ACCESSIBLE_VARIANT, BUILTIN_DIR, members } from "./skin-pack.ts";

/** Xfire's mark decor by name (rekindle-skin `brand.rs` `XFIRE_DECOR`). */
const XFIRE_DECOR = ["thex", "thexcover", "infologo", "logo2"];

type Pieces = Record<string, { image: string }>;
interface PackNode {
  id: string;
  role?: { kind?: string };
  art?: { normal?: Pieces; states?: Record<string, Pieces> };
  children?: PackNode[];
}
type Tree = { root?: PackNode[] };
type Layout = {
  tree?: Tree;
  title?: { parts?: { role: string; image?: string }[] };
  popups?: Record<string, { tree?: Tree }>;
};
interface PackManifest {
  windows?: Record<string, Layout>;
}

function flat(nodes: PackNode[]): PackNode[] {
  return nodes.flatMap((n) => [n, ...flat(n.children ?? [])]);
}

/** The images `n`'s art paints, in every state. */
function images(n: PackNode): string[] {
  const sets = [n.art?.normal ?? {}, ...Object.values(n.art?.states ?? {})];
  return sets.flatMap((s) => Object.values(s).map((p) => p.image));
}

function readPack(file: string) {
  const entry = `${file === ACCESSIBLE_VARIANT.file ? ACCESSIBLE_VARIANT.after : file}.rkskin`;
  const zip = members(readFileSync(path.join(BUILTIN_DIR, entry)), entry);
  const bytes = zip.get("manifest.json");
  if (!bytes) throw new Error(`${entry}: no manifest.json`);
  const manifest = JSON.parse(bytes.toString("utf8")) as PackManifest;
  return { zip, layouts: manifest.windows ?? {}, windows: Object.values(manifest.windows ?? {}) };
}

export function packPopupNames(file: string): string[] {
  const { windows } = readPack(file);
  return [...new Set(windows.flatMap((w) => Object.keys(w.popups ?? {})))];
}

/** The pack's original logo images, including byte-identical art under other paths. */
export function packBrand(file: string) {
  const { zip, windows, layouts } = readPack(file);
  const roots = (tree?: Tree) => flat(tree?.root ?? []);
  const all = windows.flatMap((w) =>
    [w.tree, ...Object.values(w.popups ?? {}).map((p) => p.tree)].flatMap(roots)
  );
  const named = (n: PackNode): boolean =>
    n.role?.kind === "logo" || XFIRE_DECOR.includes(n.id.toLowerCase());
  const marks = all
    .filter(named)
    .flatMap(images)
    .flatMap((p) => zip.get(p) ?? []);
  const paintsMark = (n: PackNode): boolean =>
    images(n).some((p) => {
      const b = zip.get(p);
      return b !== undefined && marks.some((m) => m.equals(b));
    });
  const ids = (tree?: Tree) =>
    roots(tree)
      .filter((n) => named(n) || paintsMark(n))
      .map((n) => n.id);
  const strip = windows.flatMap((w) =>
    (w.title?.parts ?? []).flatMap((p) => (p.role === "logo" && p.image ? [p.image] : []))
  );
  const digest = (name: string): string => {
    const bytes = zip.get(name);
    if (!bytes) throw new Error(`${file}: missing original brand image ${name}`);
    return imageDigest(bytes);
  };
  const forbidden = [...new Set([...marks.map(imageDigest), ...strip.map(digest)])];
  const nodes = [...new Set(all.filter((n) => named(n) || paintsMark(n)).map((n) => n.id))];
  const layoutFor = (frame: string) => {
    // compose::source takes the chat frame first, then the buddy list.
    return layouts[frame] ?? (frame === "community" ? (layouts.chat ?? layouts.main) : undefined);
  };
  return {
    nodes,
    expected: (frame: string, popup?: string) => {
      const layout = layoutFor(frame);
      return ids(popup ? layout?.popups?.[popup]?.tree : layout?.tree);
    },
    titleStrip: (frame: string) =>
      layoutFor(frame)?.title?.parts?.some((p) => p.role === "logo") === true,
    // Baked marks are checked against decoded pixels in the importer's
    // no_builtin_paints_the_xfire_mark_under_a_branded_box test.
    forbidden,
  };
}

export function markNodes(file: string): string[] {
  return packBrand(file).nodes;
}

export type PackBrand = ReturnType<typeof packBrand>;
