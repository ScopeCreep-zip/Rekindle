import { browser, expect } from "@wdio/globals";

export async function expectPostingDisabled(reason: string, noticeId?: string): Promise<void> {
  const selectors = [
    "textarea.message-input-field",
    "button.message-input-send-btn",
    "button.message-input-attach-btn",
    "button.message-input-mic-btn",
    "button.message-input-emoji-btn",
  ];
  for (const selector of selectors) {
    const control = await browser.$(selector);
    await expect(control).toBeDisplayed();
    await expect(control).toBeDisabled();
    await expect(control).toHaveAttribute("disabled");
    await expect(control).toHaveAttribute("aria-disabled", "true");
    if (noticeId) {
      await expect(control).toHaveAttribute("aria-describedby", noticeId);
      await expect(control).toHaveAttribute("data-disabled-by", "shell");
      expect(Number((await control.getCSSProperty("opacity")).value)).toBeLessThan(1);
    } else {
      await expect(control).toHaveAttribute("aria-description", reason);
    }
  }
  const input = await browser.$(selectors[0]);
  if (noticeId) {
    await expect(input).not.toHaveAttribute("placeholder");
    await expect(await browser.$(`#${noticeId}`)).toHaveText(reason);
    expect((await browser.execute(() => document.body.innerText)).split(reason)).toHaveLength(2);
    const sendSlot = await browser.$('[data-skin-role="slot:chatSend"]');
    if (await sendSlot.isExisting())
      expect(Number((await sendSlot.getCSSProperty("opacity")).value)).toBeLessThan(1);
  } else {
    await expect(input).toHaveAttribute("placeholder", reason);
  }

  const appearance = await browser.execute((controls: string[]) => {
    const buttons = document.querySelectorAll<HTMLButtonElement>("button.message-input-send-btn");
    const button = buttons[0];
    const slot = button.closest('[data-skin-role="slot:chatSend"]');
    const appLabels = [...document.querySelectorAll(".message-input-send-label")].filter(
      (label) =>
        label.getBoundingClientRect().width > 1 && getComputedStyle(label).visibility === "visible"
    ).length;
    const swatch = document.createElement("span");
    swatch.style.color = "var(--color-xfire-text-disabled)";
    document.body.append(swatch);
    const disabledText = getComputedStyle(swatch).color;
    swatch.remove();
    const disabledColors = controls.every((selector) => {
      const element = document.querySelector(selector);
      return element && getComputedStyle(element).color === disabledText;
    });
    if (!slot)
      return {
        sendControls: buttons.length,
        visibleSendLabels: appLabels,
        disabledColors,
        disabledArt: true,
      };

    const paint = () => [
      getComputedStyle(slot).backgroundImage,
      getComputedStyle(slot, "::after").backgroundImage,
      getComputedStyle(slot).opacity,
    ];
    const disabled = paint();
    button.disabled = false;
    const enabled = paint();
    button.disabled = true;
    const packLabelVisible =
      getComputedStyle(slot).visibility === "visible" &&
      (disabled[0] !== "none" || disabled[1] !== "none");
    const disabledArt =
      slot.getAttribute("data-disabled-by") === "pack"
        ? disabled[0] !== enabled[0] || disabled[1] !== enabled[1]
        : Number(disabled[2]) < Number(enabled[2]);
    return {
      sendControls: buttons.length,
      visibleSendLabels: appLabels + Number(packLabelVisible),
      disabledColors,
      disabledArt,
    };
  }, selectors);
  expect(appearance).toEqual({
    sendControls: 1,
    visibleSendLabels: 1,
    disabledColors: true,
    disabledArt: true,
  });
}
