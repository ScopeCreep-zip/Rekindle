import { browser } from "@wdio/globals";
import { rightMenu } from "../../src/components/skin-tree/nodeQueries.ts";
import type { ShellNode } from "../../src/ipc/commands/dto_skin_tree";
import { gone, present, press, shown } from "../walk/helpers.ts";
import { servedBrandShell, windowBrandFindings } from "./brand_marks.ts";
import type { PackBrand } from "./brand_pack.ts";
import { shot } from "./shots.ts";

export async function menuEvidence(
  panel: string,
  brand: PackBrand,
  evidence: string
): Promise<string[]> {
  await shown(browser, panel);
  await shot(evidence);
  const findings = await windowBrandFindings(brand, { scope: panel });
  const submenuIds = await browser.execute(
    (selector) =>
      [...document.querySelectorAll(`${selector} .menu-submenu-trigger`)].map((el) => el.id),
    panel
  );
  for (const [index, id] of submenuIds.entries()) {
    const trigger = await shown(browser, `[id=${JSON.stringify(id)}]`);
    await press(browser, trigger);
    const target = await trigger.getAttribute("aria-controls");
    if (!target) throw new Error("opened submenu has no associated panel");
    const submenu = `[id=${JSON.stringify(target)}]`;
    findings.push(...(await menuEvidence(submenu, brand, `${evidence}-submenu-${index + 1}`)));
    await browser.execute(
      (selector) => document.querySelector<HTMLElement>(selector)?.focus(),
      submenu
    );
    await browser.keys("ArrowLeft");
    await gone(browser, submenu);
  }
  return findings;
}

export async function contextMenuFindings(brand: PackBrand, evidence: string): Promise<string[]> {
  const shell = await servedBrandShell();
  if (!shell) return [];
  const contextNodes = (nodes: ShellNode[]): ShellNode[] =>
    nodes.flatMap((node) => [
      ...(rightMenu(node) ? [node] : []),
      ...contextNodes(node.children ?? []),
    ]);
  const findings: string[] = [];
  for (const node of contextNodes(shell.root)) {
    const selector = `[data-skin-node=${JSON.stringify(node.id)}]`;
    if (!(await present(browser, selector))) continue;
    await browser.execute((sel) => {
      const trigger = document.querySelector(sel);
      if (!trigger) throw new Error("context-menu trigger disappeared");
      trigger.scrollIntoView({ block: "center" });
      const bounds = trigger.getBoundingClientRect();
      trigger.dispatchEvent(
        new MouseEvent("contextmenu", {
          bubbles: true,
          cancelable: true,
          button: 2,
          clientX: bounds.left + bounds.width / 2,
          clientY: bounds.top + bounds.height / 2,
        })
      );
    }, selector);
    findings.push(
      ...(await menuEvidence(".context-menu", brand, `${evidence}-context-${node.id}`))
    );
    await browser.keys("Escape");
    await gone(browser, ".context-menu");
  }
  return findings;
}
