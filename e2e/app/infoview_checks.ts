// What an open pack popup's Infoview gets wrong, checked in every window
// that opens it, for every pack (plan E7.15 IV5; Linux #83 probe D): where
// its content starts, whether its links and words fit the panel, and
// whether a group chat's popup shows the group rather than our own page.

import { browser } from "@wdio/globals";
import { WAIT_MS, waitUntil } from "../walk/helpers.ts";
import { painted } from "./painted.ts";

/**
 * What the open popup's Infoview, where it holds one, gets wrong: sections
 * that paint nothing, blocks drawn over one another, content pushed below
 * the panel's top, links cut off, words cropped at the panel's width, and,
 * in the group chat's popup (`window` "group-chat"), anything but the
 * group's own page; in the 1:1 chat's (`window` "chat"), a Send Message
 * that would open the chat it is shown in.
 */
export async function infoviewFindings(why: string, window: string): Promise<string[]> {
  const section = "[data-skin-role=infoView] .infoview-section";
  if (!(await browser.execute(() => document.querySelector("[data-skin-role=infoView]") !== null)))
    return [];
  await waitUntil(
    async () => browser.execute((selector) => document.querySelector(selector) !== null, section),
    WAIT_MS,
    `${why}: no Infoview sections`
  );
  const found = [...(await infoviewOverlaps()), ...(await infoviewCrop(window))];
  if (window === "group-chat") found.push(...(await groupPageFindings()));
  if (window === "chat") found.push(...(await ownChatFindings()));
  if ((await painted(browser, section)).changed === 0)
    found.push("the Infoview section paints no pixels");
  return found;
}

/**
 * Where the open Infoview's blocks (its sections and Activity feed) draw
 * over one another: each keeps its height and the Infoview scrolls (Linux
 * skc37: Combat's 173 x 184 info skin drew Activity over "Your
 * Communities"). Its first block starts at the panel's content top (Linux
 * skc48t: Symbiosis's info popups drew their content at the panel's foot,
 * 90-185 px below its top), and a section's heading never stands alone: it
 * carries its rows or the empty-state words (skc48t: the community popup's
 * bare "Game Servers").
 */
async function infoviewOverlaps(): Promise<string[]> {
  return (await browser.execute(() => {
    const view = document.querySelector("[data-skin-role=infoView] .infoview");
    const pane = document.querySelector("[data-skin-role=infoView] > .skin-tree-view-content");
    if (!view || !pane) return [];
    const blocks = Array.from(view.children).map((el) => ({
      name: (el as HTMLElement).getAttribute("aria-label") ?? el.className,
      r: el.getBoundingClientRect(),
      over: el.scrollHeight > el.clientHeight + 1,
    }));
    const out: string[] = [];
    const first = blocks[0];
    const top =
      pane.getBoundingClientRect().top + Number.parseFloat(getComputedStyle(pane).paddingTop);
    if (first && first.r.top > top + 1)
      out.push(
        `the Infoview's first block (${first.name}) starts ${Math.round(first.r.top - top)} px below the panel's content top`
      );
    for (const s of Array.from(view.querySelectorAll(".infoview-section"))) {
      const title = s.querySelector(":scope > .infoview-section-title");
      if (title && s.children.length < 2)
        out.push(
          `the Infoview's "${title.textContent ?? ""}" heading has no rows and no empty-state words`
        );
    }
    for (const [i, b] of blocks.entries()) {
      if (b.over) out.push(`the Infoview's ${b.name} is shorter than its content`);
      const next = blocks[i + 1];
      if (next && next.r.top < b.r.bottom - 1)
        out.push(`the Infoview's ${b.name} overlaps ${next.name}`);
    }
    return out;
  })) as string[];
}

/** Profile is visible on opening, and the bottom of the view is reachable. */
async function infoviewCrop(launcher: string): Promise<string[]> {
  return browser.execute((kind) => {
    const view = document.querySelector<HTMLElement>("[data-skin-role=infoView] .infoview");
    if (!view) return [];
    const out: string[] = [];
    view.scrollTop = 0;
    const v = view.getBoundingClientRect();
    if (kind === "chat") {
      const profile = Array.from(
        view.querySelectorAll<HTMLElement>(".infoview-section:first-child .infoview-link")
      ).find((link) => link.textContent?.trim() === "View Profile");
      const r = profile?.getBoundingClientRect();
      if (!r || r.top < v.top - 1 || r.bottom > Math.min(v.bottom, window.innerHeight) + 1)
        out.push("View Profile is cut off on opening");
    }
    if (view.scrollWidth > view.clientWidth + 1) {
      // The elements that reach past the box, outermost first, so the
      // finding names what is too wide.
      const edge = v.left + view.clientLeft + view.clientWidth;
      const past = Array.from(view.querySelectorAll<HTMLElement>("*"))
        .filter((el) => el.getBoundingClientRect().right > edge + 1)
        .slice(0, 4)
        .map((el) => {
          const r = el.getBoundingClientRect();
          return `${el.tagName.toLowerCase()}.${el.className} ${Math.round(r.width)} px`;
        });
      out.push(
        `the Infoview's content is ${view.scrollWidth} px wide in its ${view.clientWidth} px box (past it: ${past.join(", ") || "no element"})`
      );
    }

    const last = view.lastElementChild;
    if (kind === "community" && last?.getAttribute("aria-label") !== "Game servers")
      out.push("the community's Infoview is missing Game Servers");
    if (last) {
      view.scrollTop = view.scrollHeight;
      const bottom = last.getBoundingClientRect().bottom;
      if (bottom > Math.min(v.bottom, window.innerHeight) + 1)
        out.push("the Infoview's final section is cut off after scrolling to the bottom");
      view.scrollTop = 0;
    }
    return out;
  }, launcher);
}

/**
 * A group chat's popup shows the group (its name and members), never our
 * own page: no Activity feed, no buddy activity, no Friends Playing Now
 * (Linux #83: the group info popup showed buddy activity, which belongs
 * only to a 1:1 subject).
 */
async function groupPageFindings(): Promise<string[]> {
  return (await browser.execute(() => {
    const view = document.querySelector("[data-skin-role=infoView] .infoview");
    if (!view) return [];
    const out: string[] = [];
    if (
      view.querySelector(
        ".activity-feed, [aria-label='Your communities'], [aria-label='Friends playing now']"
      )
    )
      out.push("the group chat's Infoview shows buddy-list activity");
    if (!view.querySelector("[data-infoview-section=groupDmMembers] .infoview-list > li"))
      out.push("the group chat's Infoview is missing its member list");
    return out;
  })) as string[];
}

/**
 * The 1:1 chat's popup shows its friend without "Send Message": the chat it
 * would open is the window the popup belongs to (Linux #83).
 */
async function ownChatFindings(): Promise<string[]> {
  return (await browser.execute(() =>
    Array.from(document.querySelectorAll("[data-skin-role=infoView] .infoview-link"))
      .filter((l) => (l.textContent ?? "").trim() === "Send Message")
      .map(() => "the 1:1 chat's Infoview offers Send Message to the chat it is in")
  )) as string[];
}
