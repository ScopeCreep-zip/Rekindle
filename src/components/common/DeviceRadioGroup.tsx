import { type Component, Index, type JSX } from "solid-js";

interface DeviceOption {
  value: string;
  label: string;
}

interface Props {
  id: string;
  label: string;
  /** Empty string denotes the system default. */
  selected: string;
  selectedLabel?: string;
  devices: DeviceOption[];
  busy: boolean;
  choose: (device: string) => void;
}

const DeviceRadioGroup: Component<Props> = (props) => {
  let group: HTMLDivElement | undefined;
  const options = () => [
    { value: "", label: "System Default", unavailable: false },
    ...props.devices.map((option) => ({ ...option, unavailable: false })),
    ...(props.selected !== "" && !props.devices.some((d) => d.value === props.selected)
      ? [
          {
            value: props.selected,
            label: `${props.selectedLabel ?? props.selected} (unavailable)`,
            unavailable: true,
          },
        ]
      : []),
  ];

  const select: JSX.EventHandler<HTMLInputElement, Event> = (event) => {
    // Native radio activation changes the mark before the asynchronous Host
    // reply. Restore the served mark until the reply updates the property.
    const value = event.currentTarget.value;
    const checked = Array.from(group?.querySelectorAll("input") ?? []).find(
      (radio) => radio.value === props.selected
    );
    if (checked) checked.checked = true;
    if (value !== props.selected && !props.busy) props.choose(value);
  };

  return (
    <div class="form-field" role="radiogroup" aria-labelledby={props.id} ref={group}>
      <span class="form-field-label" id={props.id}>
        {props.label}
      </span>
      <Index each={options()}>
        {(option) => (
          <label class="settings-option">
            <input
              type="radio"
              name={props.id}
              value={option().value}
              checked={props.selected === option().value}
              disabled={option().unavailable}
              aria-disabled={props.busy || option().unavailable}
              onChange={select}
            />
            {option().label}
          </label>
        )}
      </Index>
    </div>
  );
};

export default DeviceRadioGroup;
