import { browser, expect } from "@wdio/globals";

export async function expectPostingDisabled(reason: string): Promise<void> {
  const composer = await browser.$("textarea.message-input-field");
  const send = await browser.$("button.message-input-send-btn");
  for (const control of [composer, send]) {
    await expect(control).toBeDisplayed();
    await expect(control).toBeDisabled();
    await expect(control).toHaveAttribute("disabled");
    await expect(control).toHaveAttribute("aria-disabled", "true");
    await expect(control).toHaveAttribute("aria-description", reason);
  }
  await expect(composer).toHaveAttribute("placeholder", reason);
  const colors = await browser.execute(() => {
    const field = document.querySelector("textarea.message-input-field");
    const button = document.querySelector("button.message-input-send-btn");
    const label = button?.querySelector(".message-input-send-label");
    const swatch = document.createElement("span");
    swatch.style.color = "var(--color-xfire-text-disabled)";
    document.body.append(swatch);
    const expected = getComputedStyle(swatch).color;
    swatch.remove();
    return {
      composer: field && getComputedStyle(field).color === expected,
      send: button && getComputedStyle(button).color === expected,
      labelShown: label && label.getBoundingClientRect().width > 1,
    };
  });
  expect(colors).toEqual({ composer: true, send: true, labelShown: true });
}
