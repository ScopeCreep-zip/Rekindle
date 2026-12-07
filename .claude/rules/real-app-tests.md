---
paths:
  - "e2e/**"
---

# Real-app tests

- Specs are WebdriverIO against the real app (`rekindle-desktop` feature `webdriver-test`, debug builds
  only). No Playwright, no browser stand-ins.
- A passing spec is proof only with screenshots of what it checked, reviewed on that machine as a full
  critique against the pack's design and Xfire. If a pass saves no shot of the window under test, add
  the shot.
- Proof counts only on the head it ran on, from a real passing run: the pull request's own head when
  Delivery in `AGENTS.md` asks for one, otherwise trunk after a batch lands. Rerun timing-sensitive
  failures with no build running before classifying them.
- Derive pack and window inventories from the app (`xtask check-e2e-parity`); keep no hand-written
  lists.
- Wait for the outcome or the dialog, whichever comes; never a fixed short window for a dialog to
  appear.
- Never run GUI specs beside a cargo or Codex build on the same machine.
