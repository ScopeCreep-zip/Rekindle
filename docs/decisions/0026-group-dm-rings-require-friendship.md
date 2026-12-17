# 0026 — Group DM rings and receipts require accepted friendship

- **Status:** Accepted
- **Date:** 2026-12-13
- **Related:** [0002](0002-signal-protocol-for-1to1.md), [0010](0010-single-daemon-thin-frontends.md), [0013](0013-per-window-event-router.md), [0020](0020-domain-logic-in-host-and-tier-crates.md)

## Context and problem statement

A held group DM records current membership. A group DM call also needs rules for
who can ring another member and what the caller sees when a ring goes unconfirmed.

## Decision drivers

- Accepted friendship governs automatic ringing.
- The ring follows the current held roster as membership changes.
- Every unconfirmed invitation has the same caller-local outcome.

## Considered options

- Apply accepted friendship and current held-group membership together.
- Use current held-group membership alone as the grant for automatic ringing.

## Decision outcome

Automatic group DM rings require accepted friendship and current membership in the same held group. Every judged offer receives the same empty transport receipt, and eligible visible devices acknowledge only a published ring. The acknowledgement is a reliable provisional response (RFC 3262 §3): it is a request the caller answers with that same empty receipt, resent on a backoff until the receipt arrives, the ring ends or its deadline passes, and each attempt is authorized again before it is sent. Unconfirmed legs reach one caller-local timeout state.

## Consequences

Each invitation is tracked independently at the caller. Once its deadline ends, an
unconfirmed invitation shows **Not reached** in the caller's matching call and
group-chat windows.

## More information

- [ADR 0002 — Signal Protocol for 1:1 friend messaging](0002-signal-protocol-for-1to1.md)
- [ADR 0013 — Typed webview events delivered per window](0013-per-window-event-router.md)
- [Threat model, Detectability](../security/threat-model.md#d--detectability)
