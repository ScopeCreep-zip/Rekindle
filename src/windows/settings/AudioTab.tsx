import type { Component } from "solid-js";
import AudioDeviceChoices from "../../components/voice/AudioDeviceChoices";

const AudioTab: Component = () => (
  <>
    <div class="settings-section-title">Audio Devices</div>
    <AudioDeviceChoices showChannels />
    <div class="settings-hint">Changes take effect immediately during a call; saved otherwise.</div>
  </>
);

export default AudioTab;
