---
paths:
  - "src/**"
---

# Frontend

- Keep it thin: no business rules in the webview. If a decision depends on policy, the Host sends it
  (availability, reasons, tone, text) and the window renders it.
- Styles are global, under `src/styles/`. Window roots are `display: flex; flex-direction: column;`;
  keep that contract when changing layout.
- Skins: fix and check by role across every pack, never per skin. Pack quirks are fixed in the
  importer. Every Host element takes the active skin's colours, and disabled or danger states must pass
  the contrast gate.
- A control the Host reports unavailable stays visible, disabled, with the Host's reason.
- User-facing text never contains keys, record ids or raw error strings.
