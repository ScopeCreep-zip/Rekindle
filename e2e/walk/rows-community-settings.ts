// Plan E7.13: the single-identity Community Settings rows (CS*) of
// .claude/plans/standards-remediation/evidence/app-journeys-2026-11-17.md,
// split from rows-community.ts by topic. They run in the community window
// rows-community.ts's rows leave open; selectors come from
// components/community/*.

import {
  byText,
  NET_WAIT_MS,
  present,
  resolveIntent,
  Skip,
  shown,
  typeInto,
  waitUntil,
} from "./helpers.ts";
import type { Row } from "./rows.ts";
import { closeCommunityModal, openCommunitySettings } from "./rows-community.ts";

/** The Community Settings rows (CS*), walked after the community window's own. */
export const COMMUNITY_SETTINGS_ROWS: Row[] = [
  {
    id: "CS1",
    title: "Community settings: Overview save description",
    async run({ b, s, shot }) {
      await openCommunitySettings(b, "Overview");
      await typeInto(
        await shown(b, 'textarea[placeholder="Community description..."]'),
        "walk description"
      );
      await (await byText(b, ".modal-container .form-btn-primary", "Save")).click();
      await resolveIntent(b, { passphrase: s.passphrase, appearMs: 3000 });
      await closeCommunityModal(b);
      await openCommunitySettings(b, "Overview");
      // An admin edits the description in place: the reopened tab fills the
      // textarea from the stored community (OverviewTab.tsx:19-22,68-75);
      // `.settings-value` is the read-only fallback for non-admins.
      const desc = 'textarea[placeholder="Community description..."]';
      await waitUntil(
        async () => (await (await shown(b, desc)).getValue()) === "walk description",
        NET_WAIT_MS,
        "reopened Overview does not show the saved description"
      );
      await shot();
    },
  },
  {
    id: "CS28",
    title: "Roles: create",
    async run({ b, s, shot }) {
      await openCommunitySettings(b, "Roles");
      await (await byText(b, ".modal-container .form-btn-secondary", "Create Role")).click();
      await typeInto(await shown(b, 'input[placeholder="Role name..."]'), "walk-role");
      await (await byText(b, ".modal-container .form-btn-primary", "Create")).click();
      await resolveIntent(b, { passphrase: s.passphrase, appearMs: 3000 });
      await byText(b, ".settings-role-row", "walk-role", NET_WAIT_MS);
      await shot();
    },
  },
  {
    id: "CS25",
    title: "Invites: create",
    async run({ b, s, shot }) {
      await openCommunitySettings(b, "Invites");
      await (await shown(b, ".modal-container .settings-content .form-btn-primary")).click();
      const create = await byText(b, ".modal-container .form-btn-primary", "Create");
      await create.click();
      await resolveIntent(b, { passphrase: s.passphrase, appearMs: 3000 });
      await shown(b, ".invite-link-display", NET_WAIT_MS);
      await shot();
    },
  },
  {
    id: "CS32",
    title: "AutoMod: save rule, CS33 delete",
    async run({ b, s, shot }) {
      await openCommunitySettings(b, "AutoMod");
      await typeInto(await shown(b, 'input[placeholder="Blocked words"]'), "walk-rule");
      await typeInto(await shown(b, 'textarea[placeholder="One keyword per line"]'), "badword");
      // A new rule's button reads "Create Rule" ("Save Rule" only while editing; AutoModTab.tsx:140-141).
      await (await byText(b, ".modal-container .form-btn-primary", "Create Rule")).click();
      await resolveIntent(b, { passphrase: s.passphrase, appearMs: 3000 });
      await byText(b, ".automod-rule-list", "walk-rule", NET_WAIT_MS);
      await shot();
      await (await shown(b, ".automod-rule-delete-btn")).click();
      await resolveIntent(b, { passphrase: s.passphrase, appearMs: 3000 });
      await waitUntil(
        async () => !(await present(b, ".automod-rule-delete-btn")),
        NET_WAIT_MS,
        "rule still listed after Delete"
      );
      return "rule listed, then deleted";
    },
  },
  {
    id: "CS36",
    title: "Audit log: view",
    async run({ b, shot }) {
      // An admin finds the log folded into Security (CommunitySettingsModal.tsx:89-90,166-172).
      await openCommunitySettings(b, "Security");
      await (await shown(b, ".settings-audit-collapsible summary")).click();
      // One row per entry (AuditLogTab.tsx:50): webdriverio's strict `$`
      // refuses a selector with several matches, so the rows are counted.
      let n = 0;
      await waitUntil(
        async () => {
          const rows = await b.$$(".audit-log-entry");
          n = rows.length;
          return n > 0 && (await rows[0].isDisplayed());
        },
        NET_WAIT_MS,
        "no audit log entry shown"
      );
      await shot();
      await closeCommunityModal(b);
      if (n === 0) throw new Skip("no entries");
      return `${n} entries`;
    },
  },
];
