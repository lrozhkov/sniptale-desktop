import type { AdditionalSource, CameraChoice, CameraFormat, Availability, CaptureCapability, CaptureCommand, CaptureKind, CaptureQuality, CapturePhase, CaptureSetup, CaptureSnapshot, RecordWindow, SelectedWindow, ToolbarOverrides, ToolbarSession, WindowSelection } from './types.ts';

export function object(value: unknown): Record<string, unknown> {
  if (value === null || typeof value !== 'object' || Array.isArray(value)) throw new Error('Invalid desktop response');
  return value as Record<string, unknown>;
}
export function keys(value: Record<string, unknown>, expected: string[]) {
  if (Object.keys(value).length !== expected.length || expected.some((key) => !Object.hasOwn(value, key))) throw new Error('Unexpected desktop response fields');
}
export function choice<const T extends string>(value: unknown, values: readonly T[]): T {
  if (typeof value !== 'string' || !values.includes(value as T)) throw new Error('Invalid desktop response value');
  return value as T;
}
export function count(value: unknown): number {
  if (typeof value !== 'number' || !Number.isSafeInteger(value) || value < 0) throw new Error('Invalid desktop response number');
  return value;
}
const availabilityFields = ['supported', 'permission', 'sourceAvailable'];
function availability(item: Record<string, unknown>): Availability {
  if (typeof item.supported !== 'boolean' || typeof item.sourceAvailable !== 'boolean') throw new Error('Invalid desktop capability');
  return { supported: item.supported, sourceAvailable: item.sourceAvailable,
    permission: choice(item.permission, ['granted', 'prompt', 'denied', 'not-required']) };
}
function targetAvailability(value: unknown): Availability {
  const item = object(value);
  keys(item, availabilityFields);
  return availability(item);
}
function capability<const T extends WindowSelection>(value: unknown, selections: readonly T[]): CaptureCapability<T> {
  const item = object(value);
  keys(item, [...availabilityFields, 'targets', 'windowSelection']);
  const targets = object(item.targets);
  keys(targets, ['region', 'display', 'window']);
  return {
    ...availability(item), windowSelection: choice(item.windowSelection, selections),
    targets: {
      region: targetAvailability(targets.region),
      display: targetAvailability(targets.display),
      window: targetAvailability(targets.window),
    },
  };
}
/** 65 is the over-limit marker for the bounded results list. */
export function parsePendingCount(value: unknown): number | null {
  if (value === null) return null;
  const total = count(value);
  if (total > 65) throw new Error('Invalid result count');
  return total;
}

function deviceKey(value:unknown): number[] {
  if (!Array.isArray(value) || value.length !== 32) throw new Error('Invalid input key');
  return Array.from(value, (part:unknown) => {
    const byte = count(part);
    if (byte > 255) throw new Error('Invalid input key');
    return byte;
  });
}

function microphone(value:unknown): CaptureSetup['microphone'] {
  if (value === 'default') return value;
  const item = object(value);
  keys(item, ['device']);
  return {device:deviceKey(item.device)};
}

export function parseRecordWindows(value:unknown):RecordWindow[] {
  if (!Array.isArray(value) || value.length > 64) throw new Error('Invalid window list');
  const seen = new Set<string>();
  return Array.from(value, (entry:unknown) => {
    const item = object(entry);
    keys(item, ['key','label','width','height','resizable','maximizable']);
    const key = deviceKey(item.key);
    const {label,resizable,maximizable} = item;
    const width = count(item.width), height = count(item.height);
    if (seen.has(key.join()) || typeof label !== 'string' || !label.trim() || label.length > 256 ||
      /[\p{Cc}\p{Cf}\p{Zl}\p{Zp}]/u.test(label) || typeof resizable !== 'boolean' || typeof maximizable !== 'boolean' ||
      !width || !height || width > 0x7fffffff || height > 0x7fffffff) throw new Error('Invalid recording window');
    seen.add(key.join());
    return {key,label,width,height,resizable,maximizable};
  });
}

function selectedWindow(value:unknown):SelectedWindow {
  const item = object(value);
  keys(item, ['key','size']);
  const key = deviceKey(item.key);
  if (item.size === 'current' || item.size === 'maximized') return {key, size:item.size};
  const size = object(item.size);
  keys(size, ['width','height']);
  const width = count(size.width), height = count(size.height);
  if (!width || !height || width > 7680 || height > 4320 || width % 2 || height % 2) throw new Error('Invalid frame size');
  return {key, size:{width,height}};
}

function cameraFormat(value:unknown):CameraFormat {
  const item = object(value);
  keys(item, ['width', 'height', 'fps']);
  const width = count(item.width), height = count(item.height), fps = count(item.fps);
  if (!width || !height || width > 1920 || height > 1080 || width % 2 || height % 2 ||
      ![24,30,60].includes(fps)) throw new Error('Invalid camera format');
  return {width,height,fps};
}

function cameraChoices(value:unknown):CameraChoice[] {
  if (!Array.isArray(value) || value.length > 64) throw new Error('Invalid camera list');
  const seen = new Set<string>();
  return Array.from(value, (entry:unknown) => {
    const item = object(entry);
    keys(item, ['key','label','formats']);
    const key = deviceKey(item.key);
    const {label,formats} = item;
    if (seen.has(key.join()) || typeof label !== 'string' || label.length > 200 ||
      /[\p{Cc}\p{Cf}\p{Zl}\p{Zp}]/u.test(label) ||
      (formats !== null && (!Array.isArray(formats) || formats.length > 256))) throw new Error('Invalid camera choice');
    seen.add(key.join());
    return {key,label,formats:formats === null ? null : Array.from(formats,cameraFormat)};
  });
}

function additionalSources(value:unknown, primary?:SelectedWindow):AdditionalSource[] {
  if (!Array.isArray(value) || !value.length || value.length > 3) throw new Error('Invalid source count');
  const windows = new Set([primary?.key.join()]);
  const cameras = new Set<string>();
  let previewing = false;
  return Array.from(value,(entry:unknown):AdditionalSource => {
    const item = object(entry);
    if (item.kind === 'window') {
      keys(item, ['kind','selection']);
      const selection = selectedWindow(item.selection);
      if (!primary || cameras.size || windows.has(selection.key.join())) throw new Error('Invalid window order or identity');
      windows.add(selection.key.join());
      return {kind:'window', selection};
    }
    keys(item, ['kind','key','preview',...('mode' in item ? ['mode'] : [])]);
    const key = deviceKey(item.key);
    if (item.kind !== 'camera' || cameras.has(key.join()) || typeof item.preview !== 'boolean' || (item.preview && previewing)) throw new Error('Invalid camera');
    cameras.add(key.join());
    previewing ||= item.preview;
    return {kind:'camera', key, preview:item.preview,...('mode' in item ? {mode:cameraFormat(item.mode)} : {})};
  });
}

function files(value:unknown) {
  const item = object(value);
  keys(item, ['saved','total','interrupted']);
  const total = count(item.total), saved = count(item.saved), interrupted = count(item.interrupted);
  if (total < 2 || total > 4 || interrupted > saved || saved > total) throw new Error('Invalid publication');
  return {total,saved,interrupted};
}

function panelInputs(value:unknown): CaptureSetup['inputs'] {
  if (value === null) return null;
  const item = object(value);
  keys(item, ['system','microphones']);
  if (typeof item.system !== 'boolean' || !Array.isArray(item.microphones) || item.microphones.length > 64) throw new Error('Invalid inputs');
  const seen = new Set<string>();
  const microphones = Array.from(item.microphones, (value:unknown) => {
    const mic = object(value);
    keys(mic, ['key','label','default']);
    const key = deviceKey(mic.key);
    if (seen.has(key.join()) || typeof mic.default !== 'boolean' || typeof mic.label !== 'string' || mic.label.length > 256 ||
      /[\p{Cc}]/u.test(mic.label)) throw new Error('Invalid microphone');
    seen.add(key.join());
    return {key, label:mic.label, default:mic.default};
  });
  return {system:item.system, microphones};
}

function captureSetup(value: unknown): CaptureSetup | null {
  if (value === null) return null;
  const item = object(value);
  keys(item, ['audio', 'microphone', 'inputs', 'fps', 'videoCursor', 'screenshotCursor', 'collectPointerEvents', 'maxDurationSeconds', 'ask', 'targetLabel', ...('cameras' in item ? ['cameras'] : [])]);
  const { fps, videoCursor, screenshotCursor, collectPointerEvents, ask, targetLabel } = item;
  const maxDurationSeconds = count(item.maxDurationSeconds);
  if ((fps !== 24 && fps !== 30 && fps !== 60) || maxDurationSeconds < 1 || maxDurationSeconds > 43_200 ||
      typeof videoCursor !== 'boolean' || typeof screenshotCursor !== 'boolean' ||
      typeof collectPointerEvents !== 'boolean' || typeof ask !== 'boolean') {
    throw new Error('Invalid capture profile');
  }
  if (targetLabel !== null && (typeof targetLabel !== 'string' || targetLabel.length > 128 ||
      !targetLabel.trim() || /[\p{Cc}\p{Cf}\p{Zl}\p{Zp}]/u.test(targetLabel))) {
    throw new Error('Invalid capture profile label');
  }
  return {
    ...('cameras' in item ? {cameras:cameraChoices(item.cameras)} : {}),
    audio: choice(item.audio, ['system', 'microphone', 'mixed']), fps, videoCursor, screenshotCursor,
    microphone: microphone(item.microphone), inputs: panelInputs(item.inputs),
    collectPointerEvents, maxDurationSeconds, ask, targetLabel,
  };
}

function toolbarSession(value:unknown): ToolbarSession {
  const session = object(value);
  keys(session, ['revision', 'overrides']);
  const item = object(session.overrides);
  const raw = object(item.video);
  const overrides: ToolbarOverrides = {video:{}};
  const {video} = overrides;
  if ('window' in raw) video.window = selectedWindow(raw.window);
  if ('additional' in raw) video.additional = additionalSources(raw.additional,video.window);
  if ('quality' in item) overrides.quality = choice(item.quality, ['low','balanced','high','ultra']);
  if ('screenshotDelivery' in item) overrides.screenshotDelivery = choice(item.screenshotDelivery, ['ask','local']);
  if (typeof item.screenshotCursor === 'boolean') overrides.screenshotCursor = item.screenshotCursor;
  if (typeof raw.cursor === 'boolean') video.cursor = raw.cursor;
  if (typeof raw.collectPointerEvents === 'boolean') video.collectPointerEvents = raw.collectPointerEvents;
  if ('fps' in raw) video.fps = choice(raw.fps, ['fps24','fps30','fps60']);
  if ('audio' in raw) video.audio = choice(raw.audio, ['system','microphone','mixed','silent']);
  if ('microphone' in raw) video.microphone = microphone(raw.microphone);
  for (const name of ['microphoneLevel','systemLevel'] as const) {
    if (!(name in raw)) continue;
    const level = count(raw[name]);
    if (level < 1 || level > 100) throw new Error('Invalid audio level');
    video[name] = level;
  }
  if ('delivery' in raw) video.delivery = choice(raw.delivery, ['ask','local']);
  if ('maxDurationSeconds' in raw) {
    const seconds = count(raw.maxDurationSeconds);
    if (seconds < 1 || seconds > 43_200) throw new Error('Invalid toolbar duration');
    video.maxDurationSeconds = seconds;
  }
  keys(raw, Object.keys(video));
  keys(item, Object.keys(overrides));
  return {revision:count(session.revision), overrides};
}

export function parseCaptureSnapshot(value: unknown): CaptureSnapshot {
  const item = object(value);
  keys(item, ['revision', 'operationEpoch', 'defaultQuality', 'setupRequired', 'setup', 'toolbar', 'phase', 'kind', 'elapsedMs', 'commands', 'capabilities', 'outcome', ...('files' in item ? ['files'] : [])]);
  if (!Array.isArray(item.commands) || item.commands.length > 5 || new Set(item.commands).size !== item.commands.length) throw new Error('Invalid desktop commands');
  if (typeof item.setupRequired !== 'boolean') throw new Error('Invalid capture setup state');
  const commands = item.commands.map((command) => choice<CaptureCommand>(command, ['start', 'pause', 'resume', 'stop', 'discard']));
  const capabilities = object(item.capabilities);
  keys(capabilities, ['screenshot', 'video']);
  const summary = 'files' in item ? files(item.files) : undefined;
  if (summary) {
    const complete = summary.saved === summary.total && !summary.interrupted;
    const outcome = !summary.saved ? 'set-failed' : complete ? 'saved' : 'partial';
    if (item.kind !== 'video' || item.phase !== (summary.saved ? 'complete' : 'failed') || item.outcome !== outcome) {
      throw new Error('Inconsistent set receipt');
    }
  } else if (item.outcome === 'partial' || (item.outcome === 'set-failed' && (item.kind !== 'video' || item.phase !== 'failed'))) {
    throw new Error('Invalid set outcome');
  }
  return {
    setupRequired: item.setupRequired,
    setup: captureSetup(item.setup),
    toolbar: toolbarSession(item.toolbar),
    revision: count(item.revision), operationEpoch: count(item.operationEpoch), defaultQuality: choice<CaptureQuality>(item.defaultQuality, ['low', 'balanced', 'high', 'ultra']), elapsedMs: count(item.elapsedMs), commands,
    kind: choice<CaptureKind>(item.kind, ['screenshot', 'video']),
    phase: choice<CapturePhase>(item.phase, ['idle', 'selecting', 'starting', 'recording', 'paused', 'saving', 'complete', 'failed']),
    ...(summary ? {files:summary} : {}),
    outcome: item.outcome === null ? null : choice(item.outcome, ['saved','partial','set-failed', 'discarded', 'permission-denied', 'save-failed', 'capture-failed', 'cancelled']),
    capabilities: {
      screenshot: capability(capabilities.screenshot, ['active', 'system']),
      video: capability(capabilities.video, ['active', 'list', 'system']),
    },
  };
}
