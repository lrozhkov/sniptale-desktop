import type { SettingsSection } from './types';
import { parseResultSnapshot } from './results';
import { parsePanelInsets } from './panel-frame';
import type { PanelFrameClient } from './panel-frame';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { encodeSettingsRequest, parseSettingsSnapshot } from './settings';
import type { SettingsClient } from './settings';
import { invoke, isTauri } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { parsePreferences } from './preferences';
import type { PreferencesClient } from './preferences';
import { choice, parseCaptureSnapshot, parsePendingCount, parseRecordWindows } from './validation';
import type { CaptureClient, CaptureRequest } from './types';

// Source discovery and edits use the same non-blocking admission in Desktop.
// Order them within this panel. A refusal still reaches its caller, without a retry.
let setupReady = Promise.resolve();
function captureCommand<T>(request: CaptureRequest | {command:'windows'}) {
  const send = () => invoke<T>('desktop_capture_command', {request});
  switch (request.command) {
    case 'stop': case 'discard': case 'pause': case 'resume': return send();
  }
  const result = setupReady.then(send);
  setupReady = result.then(() => undefined, () => undefined);
  return result;
}

// Components use typed clients. Only this adapter imports the Tauri transport.
export const tauriCaptureClient: CaptureClient = {
  windows: async () => parseRecordWindows(await captureCommand<unknown>({command:'windows'})),
  pendingCount: async () => parsePendingCount(await invoke<unknown>('desktop_pending_count')),
  subscribePendingCount: (listener) => listen<unknown>('desktop-pending-count', ({payload}) => {
    let count: number | null;
    try { count = parsePendingCount(payload); } catch { count = null; }
    listener(count);
  }),
  snapshot: async () => parseCaptureSnapshot(await invoke<unknown>('desktop_capture_snapshot')),
  subscribe: async (listener, onFailure) => {
    return listen<unknown>('desktop-capture-state', (event) => {
      try { listener(parseCaptureSnapshot(event.payload)); } catch { onFailure(); }
    });
  },
  command: (request) => captureCommand<void>(request),
};

export const isDesktopRuntime = () => isTauri();
export const openDesktopSettings = (section?: SettingsSection) => invoke<void>('desktop_open_settings', {section});
export const onSettingsSection = (accept: (section: SettingsSection) => void) =>
  listen<unknown>('desktop-settings-section', ({payload}) => {
    if (payload === 'capture' || payload === 'audio' || payload === 'delivery') accept(payload);
  });
export const closeDesktopPanel = () => invoke<void>('desktop_close_panel');
export const tauriPreferencesClient: PreferencesClient = {
  snapshot: async () => parsePreferences(await invoke<unknown>('desktop_preferences_snapshot')),
  save: (patch) => invoke('desktop_preferences_save', { patch }),
  subscribe: (listener, onFailure) => listen<unknown>('desktop-preferences', (event) => {
    try { listener(parsePreferences(event.payload)); } catch { onFailure(); }
  }),
};

export const tauriSettingsClient: SettingsClient = {
  request: async (request) => parseSettingsSnapshot(await invoke<unknown>('desktop_settings_command', { request: encodeSettingsRequest(request) })),
  onCloseRequested: (listener) => getCurrentWindow().onCloseRequested((event) => { event.preventDefault(); listener(); }),
  close: () => invoke<void>('desktop_close_settings'),
};

export const tauriPanelFrameClient: PanelFrameClient = {
  layout: async (request) => parsePanelInsets(await invoke<unknown>('desktop_panel_frame', {request})),
  drag: async (request, grip) => parsePanelInsets(await invoke<unknown>('desktop_drag_panel', {request, grip})),
};

export const tauriPromptClient: import('./prompts').PromptClient = {
  snapshot: async () => (await import('./prompts')).parsePromptView(await invoke<unknown>('desktop_prompt_snapshot')),
  reply: (generation, choice) => invoke<void>('desktop_prompt_reply', {reply:{generation, choice}}),
  dismiss: () => invoke<void>('desktop_prompt_dismiss'),
};

export const openDesktopResults = () => invoke<void>('desktop_open_results');
export const tauriResultClient: import('./results').ResultClient = {
  snapshot: () => invoke('desktop_result_snapshot').then(parseResultSnapshot),
  preview: (id) => invoke<ArrayBuffer>('desktop_result_preview', {id}).then((buffer) => {
    if (!(buffer instanceof ArrayBuffer) || !buffer.byteLength || buffer.byteLength > 2 * 1024 * 1024) {
      throw new Error('Invalid preview');
    }
    return buffer;
  }),
  subscribe: (listener) => listen('desktop-result-ready', listener),
  action: (id, action) => invoke('desktop_result_action', {id, action}),
  copy: (id) => invoke('desktop_result_copy', {id}),
  close: (ifEmpty = false) => invoke('desktop_result_close', {ifEmpty}).then(value => choice(value, ['closed','busy','refresh'] as const)),
  expand: (expanded) => invoke('desktop_result_expand', {expanded}),
};
