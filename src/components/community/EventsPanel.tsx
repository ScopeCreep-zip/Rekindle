import { type Component, createMemo, createSignal, For, onSettled, Show } from "solid-js";
import {
  handleCancelEvent,
  handleDeleteEvent,
  handleLoadEvents,
  handleRsvpEvent,
} from "../../actions/community.actions";
import type { EventRsvp, ScheduledEvent } from "../../stores/community.store";
import { communityState } from "../../stores/community.store";
import { deniedFor } from "../../utils/denied";
import { formatEventCountdown } from "../../utils/time";
import EventAttendees from "./EventAttendees";

interface EventsPanelProps {
  communityId: string;
  myPseudonymKey: string | null;
  onCreateEvent: () => void;
  onEditEvent?: (event: ScheduledEvent) => void;
}

type StatusFilter = "upcoming" | "active" | "past" | "all";

const userTimezone = Intl.DateTimeFormat().resolvedOptions().timeZone;

function formatEventTime(timestamp: number): string {
  const d = new Date(timestamp * 1000);
  return d.toLocaleString(undefined, {
    month: "short",
    day: "numeric",
    hour: "2-digit",
    minute: "2-digit",
  });
}

function myRsvpStatus(rsvps: EventRsvp[], myKey: string | null): string | null {
  if (!myKey) return null;
  const rsvp = rsvps.find((r) => r.pseudonymKey === myKey);
  return rsvp?.status ?? null;
}

function rsvpCount(rsvps: EventRsvp[], status: string): number {
  return rsvps.filter((r) => r.status === status).length;
}

function statusBadgeClass(status: string): string {
  switch (status) {
    case "active":
      return "event-status-badge event-status-active";
    case "completed":
      return "event-status-badge event-status-completed";
    case "cancelled":
      return "event-status-badge event-status-cancelled";
    default:
      return "event-status-badge event-status-scheduled";
  }
}

const EventCard: Component<{
  event: ScheduledEvent;
  communityId: string;
  myPseudonymKey: string | null;
  onEditEvent?: (event: ScheduledEvent) => void;
}> = (props) => {
  const myStatus = createMemo(() => myRsvpStatus(props.event.rsvps, props.myPseudonymKey));
  const goingCount = createMemo(() => rsvpCount(props.event.rsvps, "going"));
  const isInteractable = createMemo(
    () => props.event.status === "scheduled" || props.event.status === "active"
  );
  // Editing, cancelling and deleting an event need MANAGE_EVENTS on the
  // Host, whoever created it (plan E3.2 S9): the backend's flags decide,
  // not a creator check here.
  const manageDenied = createMemo(() =>
    deniedFor(communityState.communities[props.communityId], "manageEvents")
  );

  function handleRsvp(status: string): void {
    handleRsvpEvent(props.communityId, props.event.id, status);
  }

  function handleDelete(): void {
    handleDeleteEvent(props.communityId, props.event.id);
  }

  function handleCancel(): void {
    handleCancelEvent(props.communityId, props.event.id);
  }

  return (
    <div class={`event-card ${props.event.status === "cancelled" ? "event-card-cancelled" : ""}`}>
      <div class="event-card-header">
        <div class="event-card-title">{props.event.title}</div>
        <span class={statusBadgeClass(props.event.status)}>{props.event.status}</span>
      </div>
      <Show when={props.event.description}>
        <div class="event-card-description">{props.event.description}</div>
      </Show>
      <div class="event-card-meta">
        <span>{formatEventTime(props.event.startTime)}</span>
        <Show when={props.event.endTime}>
          <span>- {formatEventTime(props.event.endTime!)}</span>
        </Show>
        <span class="event-timezone">{userTimezone}</span>
        <Show when={props.event.status === "scheduled"}>
          <span class="event-countdown">{formatEventCountdown(props.event.startTime)}</span>
        </Show>
      </div>
      <Show when={isInteractable()}>
        <div class="event-rsvp-row">
          <button
            type="button"
            class={`event-rsvp-btn ${myStatus() === "going" ? "event-rsvp-active" : ""}`}
            onClick={() => handleRsvp("going")}
          >
            Going
          </button>
          <button
            type="button"
            class={`event-rsvp-btn ${myStatus() === "maybe" ? "event-rsvp-active" : ""}`}
            onClick={() => handleRsvp("maybe")}
          >
            Maybe
          </button>
          <button
            type="button"
            class={`event-rsvp-btn ${myStatus() === "declined" ? "event-rsvp-active" : ""}`}
            onClick={() => handleRsvp("declined")}
          >
            Decline
          </button>
          <span class="event-rsvp-count">
            {goingCount()} going
            <Show when={props.event.maxAttendees}>{` / ${props.event.maxAttendees}`}</Show>
          </span>
        </div>
      </Show>
      <Show when={!isInteractable()}>
        <div class="event-rsvp-row">
          <span class="event-rsvp-count">{goingCount()} attended</span>
        </div>
      </Show>
      <EventAttendees communityId={props.communityId} eventId={props.event.id} />
      {/* Never-hide: drawn always, disabled with the Host's reason. */}
      <fieldset
        class="event-card-actions"
        disabled={manageDenied() !== null}
        title={manageDenied() ?? undefined}
        aria-description={manageDenied() ?? undefined}
      >
        <Show when={isInteractable() && props.onEditEvent}>
          <button
            type="button"
            class="form-btn-secondary"
            onClick={() => props.onEditEvent!(props.event)}
          >
            Edit
          </button>
        </Show>
        <Show when={isInteractable()}>
          <button type="button" class="form-btn-secondary" onClick={handleCancel}>
            Cancel Event
          </button>
        </Show>
        <button type="button" class="form-btn-danger" onClick={handleDelete}>
          Delete Event
        </button>
      </fieldset>
    </div>
  );
};

const EventsPanel: Component<EventsPanelProps> = (props) => {
  // Never-hide: + New Event is drawn always, disabled with the Host's reason.
  const createDenied = createMemo(() =>
    deniedFor(communityState.communities[props.communityId], "createEvents")
  );
  const [loaded, setLoaded] = createSignal(false);
  const [filter, setFilter] = createSignal<StatusFilter>("upcoming");

  onSettled(() => {
    void (async () => {
      await handleLoadEvents(props.communityId);
      setLoaded(true);
    })();
  });

  const events = createMemo(() => {
    const community = communityState.communities[props.communityId];
    if (!community) return [];
    const all = [...(community.events ?? [])].sort((a, b) => a.startTime - b.startTime);
    const f = filter();
    if (f === "all") return all;
    if (f === "upcoming") return all.filter((e) => e.status === "scheduled");
    if (f === "active") return all.filter((e) => e.status === "active");
    // "past" shows completed + cancelled
    return all.filter((e) => e.status === "completed" || e.status === "cancelled");
  });

  return (
    <div class="event-list">
      <div class="form-row">
        <span class="form-label">Community Events</span>
        <button
          type="button"
          class="form-btn-primary"
          onClick={props.onCreateEvent}
          disabled={createDenied() !== null}
          title={createDenied() ?? undefined}
          aria-description={createDenied() ?? undefined}
        >
          + New Event
        </button>
      </div>
      <div class="event-filter-row">
        <button
          type="button"
          class={`event-filter-btn ${filter() === "upcoming" ? "event-filter-active" : ""}`}
          onClick={() => setFilter("upcoming")}
        >
          Upcoming
        </button>
        <button
          type="button"
          class={`event-filter-btn ${filter() === "active" ? "event-filter-active" : ""}`}
          onClick={() => setFilter("active")}
        >
          Active
        </button>
        <button
          type="button"
          class={`event-filter-btn ${filter() === "past" ? "event-filter-active" : ""}`}
          onClick={() => setFilter("past")}
        >
          Past
        </button>
        <button
          type="button"
          class={`event-filter-btn ${filter() === "all" ? "event-filter-active" : ""}`}
          onClick={() => setFilter("all")}
        >
          All
        </button>
      </div>
      <Show when={loaded()} fallback={<div class="event-empty">Loading events...</div>}>
        <Show when={events().length > 0} fallback={<div class="event-empty">No events</div>}>
          <For each={events()}>
            {(event) => (
              <EventCard
                event={event}
                communityId={props.communityId}
                myPseudonymKey={props.myPseudonymKey}
                onEditEvent={props.onEditEvent}
              />
            )}
          </For>
        </Show>
      </Show>
    </div>
  );
};

export default EventsPanel;
