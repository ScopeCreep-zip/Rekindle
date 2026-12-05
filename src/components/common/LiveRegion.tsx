import type { JSX } from "@solidjs/web";
import type { Component } from "solid-js";
import { createScrollFocus } from "../../utils/scroll_focus";

interface LiveRegionProps {
  /**
   * Optional aria-label so screen readers announce a name when the
   * region first appears. Default is "messages" since the most common
   * consumer is the chat / thread message list.
   */
  label?: string;
  /**
   * `polite` (default) waits for the user to pause; `assertive`
   * interrupts. Chat / activity feeds should always stay polite to
   * avoid drowning out other announcements.
   */
  priority?: "polite" | "assertive";
  /**
   * Class for the scroll container. The region has to BE the scroller
   * (see below), so it carries the layout class rather than sitting
   * inside a separate one.
   */
  class?: string;
  /**
   * Element ref, for the scroll-to-bottom and infinite-scroll logic
   * that both consumers run against this exact node.
   */
  ref?: (el: HTMLDivElement) => void;
  /**
   * False when a separate announcer reads new content (the chat window's
   * `ChatAnnouncer`): the region keeps its `log` role and name but is not
   * live, so loading history is not read out. Defaults to true.
   */
  announces?: boolean;
  children: JSX.Element;
}

/**
 * Architecture §32 a11y — `role="log"` wrapper for streaming chat /
 * thread message lists. The container MUST exist in the DOM before the
 * first message is injected; many screen readers ignore late-mounted
 * live regions. Render as a normal flow container (not visually
 * hidden) so the chat scroller IS the live region.
 *
 * `aria-relevant="additions"` keeps deletions silent. `aria-atomic`
 * stays false (default) so only the new message is read, not the
 * entire history on every update.
 *
 * `MessageList` and `ThreadPanel` both hand-rolled these five
 * attributes inline instead of using this component — which is how the
 * two drifted apart on `aria-label` wording and how this file ended up
 * reported as an orphan despite being the intended home for the
 * pattern. `class` and `ref` exist so the component can be the
 * scroller both of them need it to be.
 */
const LiveRegion: Component<LiveRegionProps> = (props) => {
  const scrollFocus = createScrollFocus<HTMLDivElement>();
  return (
    <div
      class={props.class}
      ref={(el) => {
        scrollFocus.setElement(el);
        props.ref?.(el);
      }}
      role="log"
      aria-live={props.announces === false ? "off" : (props.priority ?? "polite")}
      aria-relevant="additions"
      aria-atomic="false"
      aria-label={props.label ?? "messages"}
      // The region is the scroller: keyboard users scroll it from the tab
      // order (axe `scrollable-region-focusable`, SC 2.1.1; plan E7.3).
      tabindex={scrollFocus.tabIndex()}
    >
      {props.children}
    </div>
  );
};

export default LiveRegion;
