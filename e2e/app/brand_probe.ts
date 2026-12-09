interface BrandProbe {
  findings: string[];
  glyphs: number[];
}

/** Runs in the webview. The glyph indices also identify the screenshot probes. */
export function inspectFrameBrand(
  ids: string[],
  forbidden: string[],
  scope = "body",
  required = { nodes: [] as string[], titleStrip: false }
): BrandProbe {
  const findings: string[] = [];
  const mark = ".skin-node-glyph-brand";
  const root = document.querySelector<HTMLElement>(scope);
  if (!root) throw new Error(`branding scope ${scope} never mounted`);
  const visible = (el: Element) =>
    el.checkVisibility({
      checkOpacity: true,
      checkVisibilityCSS: true,
    });
  const laid = (el: Element) => {
    const box = el.getBoundingClientRect();
    return box.width > 0 && box.height > 0;
  };
  const checkMark = (owner: Element, glyph: Element | null, name: string) => {
    if (!glyph || !visible(glyph) || !laid(glyph)) {
      findings.push(`${name} draws no visible Rekindle mark`);
      return;
    }
    const n = owner.getBoundingClientRect();
    const g = glyph.getBoundingClientRect();
    if (
      g.left < n.left - 0.5 ||
      g.top < n.top - 0.5 ||
      g.right > n.right + 0.5 ||
      g.bottom > n.bottom + 0.5
    )
      findings.push(`${name}'s mark lies outside its box`);
  };
  const nodes = Array.from(root.querySelectorAll<HTMLElement>("[data-skin-node]"));
  for (const id of required.nodes) {
    if (!nodes.some((node) => node.dataset.skinNode === id && visible(node) && laid(node)))
      findings.push(`authored mark node ${id} is missing or hidden`);
  }
  if (required.titleStrip) {
    const box = root.querySelector(".xfire-titlebar-logo");
    if (!box || !visible(box) || !laid(box))
      findings.push("title strip draws no visible Rekindle mark");
  }
  const ownMark = `:scope > .skin-node-label ${mark}`;
  const authored = new Set(ids);
  const rejected = new Set(forbidden);
  const brandNode = `[data-skin-node]:has(> .skin-node-label ${mark})`;
  const bitmap =
    /(?:skin:\/\/localhost|https?:\/\/skin\.localhost)\/[^/]+\/([a-f0-9]{64})\.[a-z]+/g;
  const legacy = /xfire/i;
  const words = (text: string | null | undefined, where: string) => {
    if (text && legacy.test(text)) findings.push(`${where} contains the legacy product name`);
  };
  const art = (value: string, where: string) => {
    for (const match of value.matchAll(bitmap)) {
      if (rejected.has(match[1]))
        findings.push(`${where} paints original pack branding (${match[1]})`);
    }
  };
  const checkOwner = (el: HTMLElement, isLogo: boolean, strip: boolean, name: string) => {
    if (strip) checkMark(el, el.querySelector(mark), "title strip");
    if (!isLogo) return;
    if (!el.parentElement?.closest(brandNode)) {
      checkMark(el, el.querySelector(ownMark), name);
    } else if (el.querySelector(ownMark)) {
      findings.push(`${name} draws a second mark inside a branded node`);
    }
  };
  const checkWords = (el: Element, name: string) => {
    for (const attr of [
      "alt",
      "title",
      "aria-label",
      "aria-description",
      "aria-valuetext",
      "placeholder",
      "href",
      "xlink:href",
      "formaction",
      "action",
    ])
      words(el.getAttribute(attr), `${name} ${attr}`);
    for (const attr of ["aria-labelledby", "aria-describedby"]) {
      const references = el.getAttribute(attr)?.trim().split(/\s+/) ?? [];
      words(
        references.map((ref) => document.getElementById(ref)?.textContent).join(" "),
        `${name} ${attr}`
      );
    }
    if (el instanceof SVGElement)
      words(el.querySelector(":scope > title")?.textContent, "SVG name");
    if (el instanceof HTMLInputElement) {
      for (const label of el.labels ?? []) words(label.textContent, `${name} label`);
    }
    if (el instanceof HTMLInputElement && /^(button|submit|reset)$/.test(el.type))
      words(el.value, `${name} value`);
  };
  const checkArt = (el: Element, logo: boolean, name: string) => {
    if (el instanceof HTMLImageElement) art(el.currentSrc || el.src, name);
    if (el instanceof SVGElement)
      art(el.getAttribute("href") ?? el.getAttribute("xlink:href") ?? "", name);
    const styles = [getComputedStyle(el)];
    for (const pseudo of ["::before", "::after"]) {
      const style = getComputedStyle(el, pseudo);
      if (
        style.display === "none" ||
        style.visibility === "hidden" ||
        style.content === "none" ||
        style.content === "normal"
      )
        continue;
      words(style.content, `${name}${pseudo} text`);
      styles.push(style);
    }
    for (const style of styles) {
      art(
        [
          style.backgroundImage,
          style.borderImageSource,
          style.listStyleImage,
          style.maskImage,
          style.content,
        ].join(" "),
        name
      );
      if (
        logo &&
        /skin:\/\/|skin\.localhost/.test(style.backgroundImage + style.borderImageSource)
      ) {
        findings.push(`${name} paints pack art in its logo box`);
      }
    }
  };
  if (scope === "body") words(document.title, "window caption");
  // innerText joins adjacent text runs, including names split across spans.
  words(root.innerText, "visible text");
  for (const el of [root, ...root.querySelectorAll<HTMLElement>("*")]) {
    if (!visible(el)) continue;
    const id = el.dataset.skinNode;
    const name = id || el.tagName.toLowerCase();
    const strip = el.matches(".xfire-titlebar-logo");
    const isLogo = !!id && (authored.has(id) || el.dataset.skinRole === "logo");
    checkOwner(el, isLogo, strip, name);
    checkWords(el, name);
    if (laid(el)) checkArt(el, strip || isLogo, name);
  }
  const glyphs = Array.from(document.querySelectorAll(mark)).flatMap((el, index) =>
    root.contains(el) && visible(el) && laid(el) ? [index] : []
  );
  return { findings, glyphs };
}

/** Check what the Host serves, including actions whose menus are closed. */
export function skinActionFindings(
  shell: import("../../src/ipc/commands/dto_skin_tree").SkinShell
): string[] {
  type Action = import("../../src/ipc/commands/dto_skin_tree").SkinAction;
  type MenuEntry = import("../../src/ipc/commands/dto_skin_tree").MenuEntry;
  type ShellNode = import("../../src/ipc/commands/dto_skin_tree").ShellNode;
  const findings: string[] = [];
  const checkLabel = (label: string) => {
    if (/xfire/i.test(label)) findings.push("skin menu label contains the legacy product name");
  };
  const checkAction = (run: Action) => {
    if (run.kind === "launchUrl" && /xfire/i.test(run.arg.url))
      findings.push("skin link points to the legacy site");
  };
  const checkNodes = (nodes: ShellNode[]) => {
    for (const node of nodes) {
      for (const name of Object.values(node.menuNames ?? {})) checkLabel(name);
      for (const { run } of node.triggers ?? []) checkAction(run);
      checkNodes(node.children ?? []);
    }
  };
  const checkMenu = (items: MenuEntry[]) => {
    for (const item of items) {
      checkLabel(item.label);
      if ("items" in item) checkMenu(item.items);
      else checkAction(item.run);
    }
  };
  checkNodes(shell.root);
  for (const menu of shell.menus.menus) checkMenu(menu.items);
  return findings;
}
