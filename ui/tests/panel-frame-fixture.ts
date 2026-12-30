// The real desktop shell runs against explicit presentation and capture responses.
import { mockIPC, mockWindows } from '@tauri-apps/api/mocks';
import { emit } from '@tauri-apps/api/event';
import { FixtureCaptureClient } from '../src/sandbox/fixture-client';
import type { PanelFrameRequest, PanelGrip } from '../src/client/panel-frame';
import type { CaptureRequest } from '../src/client/types';
const capture = new FixtureCaptureClient();
const controls = {dragCalls:0, grips:[] as PanelGrip[], rejectDrag:false, above:false, frames:[] as PanelFrameRequest[], settingsOpened:false, closed:false,
  capabilities:capture.capabilities, cancelSelection:capture.cancelSelection, windowRequests:0,
  requests:[] as CaptureRequest[], rejectNext:false as boolean | 'microphone-unavailable' | 'window-lost', noInputs:false,
  delayMenu:false, delayClose:false, releaseMenu:undefined as undefined | (() => void),
  holdWindows:false, releaseWindows:undefined as undefined | (() => void), failWindows:false, missingPlayer:false,
  resultsChanged: (value:unknown) => emit('desktop-pending-count', value),
  delayCommand:false, releaseCommand:undefined as undefined | (() => void)};
Object.assign(window, {isTauri:true, panelFixture:controls});
history.replaceState(null, '', '/');
await capture.subscribe((next) => {
  emit('desktop-capture-state', next).catch(() => { document.body.textContent = 'Panel fixture event failed'; });
}, () => {});
mockIPC(async (command, args) => {
  const payload = args as Record<string,unknown>;
  if (command === 'desktop_pending_count') return 2;
  if (command === 'desktop_capture_snapshot') {
    const snapshot = await capture.snapshot();
    if (controls.noInputs && snapshot.setup?.inputs) snapshot.setup.inputs.microphones = [];
    return snapshot;
  }
  if (command === 'desktop_capture_command') {
    if ((payload.request as {command:string}).command === 'windows') {
      controls.windowRequests++;
      if (controls.holdWindows) await new Promise<void>(resolve => { controls.releaseWindows = resolve; });
      if (controls.failWindows) throw 'busy';
      const windows = await capture.windows();
      return controls.missingPlayer ? windows.filter(item => item.label !== 'Player') : windows;
    }
    controls.requests.push(structuredClone(payload.request as CaptureRequest));
    if (controls.rejectNext) {
      const failure = controls.rejectNext;
      controls.rejectNext = false;
      throw failure === true ? 'busy' : failure;
    }
    if (controls.delayCommand) await new Promise<void>((resolve) => { controls.releaseCommand = resolve; });
    return capture.command(payload.request as Parameters<typeof capture.command>[0]);
  }
  if (command === 'desktop_preferences_snapshot') return {theme:'dark', locale:'en-US'};
  if (command === 'desktop_panel_frame' || command === 'desktop_drag_panel') {
    if (command === 'desktop_drag_panel') {
      controls.dragCalls++;
      controls.grips.push(structuredClone(payload.grip as PanelGrip));
      if (controls.rejectDrag) throw new Error('Rejected drag');
    }
    const request = payload.request as PanelFrameRequest;
    controls.frames.push(structuredClone(request));
    if ((controls.delayMenu && request.overlayHeight) || (controls.delayClose && !request.overlayHeight)) {
      await new Promise<void>((resolve) => { controls.releaseMenu = resolve; });
    }
    const top = controls.above ? (request.feedbackHeight > 0 ? request.feedbackHeight+24 : 332) : 12;
    return {left:12, top, aboveRoom:Math.min(520,top), belowRoom:Math.min(520,Math.max(0,innerHeight-top-request.height)),
      feedbackAbove:controls.above && request.feedbackHeight > 0, overlayAbove:controls.above};
  }
  if (command === 'desktop_open_settings') {
    controls.settingsOpened = true;
    document.body.dataset.settingsSection = String(payload.section ?? 'default');
    return;
  }
  if (command === 'desktop_close_panel') { controls.closed = true; return; }
  throw new Error('Unexpected panel fixture command');
}, {shouldMockEvents:true});
mockWindows('capture-panel');
await import('../src/main');
