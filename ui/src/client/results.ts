import { choice, count, keys, object } from './validation.ts';

export type SetAction = {action:'keep-set'} | {action:'withdraw-set'} | {action:'send-set';targetId:string;openEditor:boolean};
export type ResultAction = SetAction | {action:'send-all'; targetId:string} | {action: 'save'} | {action: 'browser'; targetId: string; openEditor: boolean} | {action: 'recover'};
export type ResultSnapshot = ReturnType<typeof parseResultSnapshot>;

export interface ResultClient {
  snapshot(): Promise<ResultSnapshot>;
  preview(id: string): Promise<ArrayBuffer>;
  subscribe(listener: () => void): Promise<() => void>;
  action(id: string, action: ResultAction): Promise<void>;
  copy(id: string): Promise<void>;
  close(ifEmpty?:boolean): Promise<'closed' | 'busy' | 'refresh'>;
  expand(expanded: boolean): Promise<void>;
}

function id(value: unknown, pattern: RegExp): string {
  if (typeof value !== 'string' || !pattern.test(value)) throw new Error('Invalid result identity');
  return value;
}

function flag(value: unknown): boolean {
  if (typeof value !== 'boolean') throw new Error('Invalid result flag');
  return value;
}

function positive(value: unknown): number {
  const size = count(value);
  if (!size) throw new Error('Invalid result size');
  return size;
}

function rows<T extends {id:string}>(values: unknown, limit: number, parse: (raw: unknown) => T): T[] {
  if (!Array.isArray(values) || values.length > limit) throw new Error('Invalid result list');
  const parsed = Array.from(values, parse);
  if (new Set(parsed.map((row) => row.id)).size !== parsed.length) throw new Error('Duplicate result identity');
  return parsed;
}

const targetId = (value: unknown) => id(value, /^[0-9a-f]{64}$/);

function screenshot(raw: unknown) {
  const row = object(raw);
  keys(row, ['id', 'width', 'height', 'saving', 'rejected', 'destination']);
  const route = row.destination === null ? null : object(row.destination);
  if (route) keys(route, ['targetId', 'openEditor']);
  return {
    id: id(row.id, /^[A-Za-z0-9_-]{1,128}$/), width: positive(row.width), height: positive(row.height),
    saving: flag(row.saving), rejected: flag(row.rejected),
    destination: route && {targetId: targetId(route.targetId), openEditor: flag(route.openEditor)},
  };
}

function pendingResult(raw: unknown) {
  const row = object(raw);
  keys(row, ['id', 'kind', 'saved', 'rejected', 'targetId', 'totalBytes', 'durationMs', 'createdMs', 'canRecover']);
  const kind = choice(row.kind, ['screenshot', 'recording']);
  const createdMs = count(row.createdMs);
  if (Number.isNaN(new Date(createdMs).valueOf())) throw new Error('Invalid result time');
  if (kind === 'screenshot' && row.durationMs !== null) throw new Error('Invalid screenshot duration');
  return {
    // Recovery addresses the frozen asset job, never the ID used to operate on an image.
    id: id(row.id, /^[A-Za-z0-9-]{1,96}$/), kind, createdMs,
    durationMs: kind === 'recording' ? positive(row.durationMs) : null,
    totalBytes: positive(row.totalBytes), saved: flag(row.saved), rejected: flag(row.rejected),
    targetId: row.targetId === null ? null : targetId(row.targetId), canRecover: flag(row.canRecover),
  };
}

function recordingSet(raw: unknown) {
  const row = object(raw);
  keys(row, ['id', 'createdMs', 'windows', 'cameras', 'display', 'targetId', 'stage', 'ready', 'openEditor']);
  const windows = count(row.windows);
  const cameras = count(row.cameras);
  const display = flag(row.display);
  const size = Number(display) + windows + cameras;
  const createdMs = count(row.createdMs);
  const target = row.targetId === null ? null : targetId(row.targetId);
  const stage = row.stage;
  if (stage !== 'waiting' && stage !== 'assigned' && stage !== 'rejected' && stage !== 'history') {
    throw new Error('Invalid recording set state');
  }
  const openEditor = flag(row.openEditor);
  const ready = flag(row.ready);
  if (size < 2 || size > 4 || display === (windows > 0) || Number.isNaN(new Date(createdMs).valueOf()) ||
      (target === null) !== (stage === 'waiting') || (!target && openEditor) || (stage === 'history' && !ready)) throw new Error('Invalid recording set');
  return {id:targetId(row.id), createdMs, windows, cameras, display, targetId:target, stage, openEditor, ready} as const;
}

function target(raw: unknown) {
  const row = object(raw);
  keys(row, ['id', 'label']);
  if (typeof row.label !== 'string' || !row.label.trim() || row.label.length > 256 || /[\u0000-\u001f\u007f]/.test(row.label)) {
    throw new Error('Invalid result label');
  }
  return {id: targetId(row.id), label: row.label};
}

export function parseResultSnapshot(raw: unknown) {
  const snapshot = object(raw);
  const batch = 'batch' in snapshot ? object(snapshot.batch) : undefined;
  keys(snapshot, ['screenshots', 'targets', 'defaultTarget', 'pending', 'sets', 'more', 'unavailable', ...(batch ? ['batch'] : [])]);
  const screenshots = rows(snapshot.screenshots, 32, screenshot);
  const eligible = screenshots.filter(row => !row.destination && !row.saving && !row.rejected);
  if (batch) {
    keys(batch, ['count','token']);
    const size = count(batch.count);
    if (size < 2 || size < eligible.length || (screenshots.length < 32 && size !== eligible.length)) throw new Error('Invalid screenshot batch');
  }
  return {
    screenshots,
    ...(batch && {batch:{count:count(batch.count), token:targetId(batch.token)}}),
    pending: rows(snapshot.pending, 32, pendingResult),
    sets: rows(snapshot.sets, 32, recordingSet),
    targets: rows(snapshot.targets, 16, target),
    defaultTarget: snapshot.defaultTarget === null ? null : targetId(snapshot.defaultTarget),
    more: flag(snapshot.more),
    unavailable: flag(snapshot.unavailable),
  };
}
