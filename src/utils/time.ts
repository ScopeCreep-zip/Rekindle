import { nodeNowMs, nodeNowSecs } from "../ipc/node_time";

export function formatRelativeTime(timestampMs: number): string {
  const now = nodeNowMs();
  const diffMs = now - timestampMs;
  const diffSec = Math.floor(diffMs / 1000);
  if (diffSec < 60) return "just now";
  const diffMin = Math.floor(diffSec / 60);
  if (diffMin < 60) return `${diffMin}m ago`;
  const diffHours = Math.floor(diffMin / 60);
  if (diffHours < 24) return `${diffHours}h ago`;
  const diffDays = Math.floor(diffHours / 24);
  if (diffDays < 30) return `${diffDays}d ago`;
  const diffMonths = Math.floor(diffDays / 30);
  return `${diffMonths}mo ago`;
}

export function formatTimeUntil(epochMs: number): string {
  const diffMs = epochMs - nodeNowMs();
  if (diffMs <= 0) return "expired";
  const minutes = Math.floor(diffMs / 60000);
  if (minutes < 60) return `${minutes}m`;
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return `${hours}h`;
  const days = Math.floor(hours / 24);
  return `${days}d`;
}

/**
 * Countdown to a scheduled event, from a Unix-**seconds** timestamp
 * (e.g. "In 20m", "Started").
 *
 * Distinct from [`formatTimeUntil`], which takes **milliseconds**,
 * returns "expired" rather than "Started", and omits the "In " prefix.
 * The events panel and the community-window sidebar each carried an
 * identical private copy of this — and neither could use
 * `formatTimeUntil`, because despite the near-identical name it speaks
 * a different unit and vocabulary.
 */
export function formatEventCountdown(epochSecs: number): string {
  const diff = epochSecs - nodeNowSecs();
  if (diff <= 0) return "Started";
  if (diff < 3600) return `In ${Math.floor(diff / 60)}m`;
  if (diff < 86400) return `In ${Math.floor(diff / 3600)}h`;
  return `In ${Math.floor(diff / 86400)}d`;
}
