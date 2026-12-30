import assert from 'node:assert/strict';
import test from 'node:test';
import { parseCaptureSnapshot, parsePendingCount, parseRecordWindows } from '../src/client/validation.ts';

const supported = { supported: true, permission: 'prompt', sourceAvailable: true };
const mode = (windowSelection:string) => ({...supported, windowSelection, targets:{
  region:{...supported}, display:{...supported}, window:{...supported},
}});
const snapshot = () => ({ revision: 1, operationEpoch: 0, defaultQuality: 'balanced', setupRequired:false, phase: 'idle', kind: 'screenshot', elapsedMs: 0, commands: ['start'], outcome: null,
  setup: null, toolbar:{revision:0, overrides:{video:{}}},
  capabilities: { screenshot: mode('active'), video: mode('list') } });

await test('window choices do not accept system handles, duplicate keys, unsafe labels or invalid dimensions', () => {
  const key = Array(32).fill(4);
  const item = {key, label:'Test', width:810, height:610, resizable:true, maximizable:false};
  assert.deepEqual(parseRecordWindows([item]), [item]);
  for (const bad of [null, [item,item], [{...item,key:[1]}], [{...item,id:1}], [{...item,width:-1}], [{...item,label:'A\u202eB'}]]) {
    assert.throws(() => parseRecordWindows(bad));
  }
  const parse = (size:unknown) => parseCaptureSnapshot({...snapshot(),toolbar:{revision:1,overrides:{video:{window:{key,size}}}}}).toolbar.overrides.video.window;
  for (const size of ['current','maximized',{width:1920,height:1080}]) assert.deepEqual(parse(size), {key,size});
  for (const size of ['auto',null,{}, {width:1901,height:1080}, {width:2,height:0}, {width:2,height:5000}, {width:22,height:20,x:0}]) assert.throws(() => parse(size));
});

await test('a local set has distinct windows, distinct cameras and at most one preview', () => {
  const key = (n:number) => Array<number>(32).fill(n);
  const primary = {key:key(1),size:'current'};
  const second = {kind:'window', selection:{key:key(2),size:'current'}};
  const camera = {kind:'camera', key:key(3), preview:true, mode:{width:1280,height:720,fps:30}};
  const other = {kind:'camera', key:key(4), preview:false};
  const parse = (additional:unknown, window:unknown = primary) => parseCaptureSnapshot({...snapshot(),
    toolbar:{revision:1,overrides:{video:{...(window ? {window} : {}),additional}}}}).toolbar.overrides.video.additional;
  assert.deepEqual(parse([second,camera,other]), [second,camera,other]);
  assert.deepEqual(parse([camera],null), [camera]);
  assert.throws(() => parse([second],null));
  for (const list of [[],[second,second],[camera,camera],[camera,second],[{...second,selection:primary}],
    [camera,{...other,preview:true}],[second,camera,other,{...other,key:key(5)}],[{...camera,preview:0}],
    [{...camera,mode:{...camera.mode,width:641}}],[{...other,token:'a'}]]) assert.throws(() => parse(list));
});

await test('set publication counts cannot imply extra or missing receipts', () => {
  const result = { ...snapshot(), kind:'video', phase:'complete',outcome:'partial' };
  const files = {total:3,saved:2,interrupted:1};
  assert.deepEqual(parseCaptureSnapshot({...result,files}).files,files);
  assert.deepEqual(parseCaptureSnapshot({...result,files:{...files,saved:3}}).outcome,'partial');
  assert.equal(parseCaptureSnapshot({...result,phase:'failed',outcome:'set-failed',files:{...files,saved:0,interrupted:0}}).files?.saved,0);
  for (const malformed of [result, {...result,files,kind:'screenshot'}, {...result,files,phase:'failed'}, {...result,files,outcome:'saved'},
    {...result,files:{...files,saved:3,interrupted:0}}, {...result,files:{...files,saved:0,interrupted:0}}]) {
    assert.throws(() => parseCaptureSnapshot(malformed));
  }
  for (const bad of [null,{...files,saved:4},{...files,interrupted:3},{...files,total:5},{...files,total:1}]) {
    assert.throws(() => parseCaptureSnapshot({...result,files:bad}));
  }
});

await test('toolbar memory accepts only bounded choices and a valid revision', () => {
  const overrides = {screenshotCursor:false, quality:'low', video:{cursor:true, audio:'silent', microphone:{device:Array(32).fill(3)}, systemLevel:70, microphoneLevel:50, collectPointerEvents:false, delivery:'ask', fps:'fps24', maxDurationSeconds:43200}};
  const parse = (input:unknown, revision=3) => parseCaptureSnapshot({...snapshot(), toolbar:{revision, overrides:input}}).toolbar;
  assert.deepEqual(parse(overrides), {revision:3, overrides});
  assert.throws(() => parse(overrides, -1));
  for (const bad of [{}, {...overrides, screenshotCursor:null}, {...overrides, quality:'unknown'}, {...overrides, path:'x'}]) {
    assert.throws(() => parse(bad));
  }
  for (const video of [{microphone:{device:[1]}}, {microphone:1}, {microphone:{device:Array(32).fill(257)}}, {systemLevel:0}, {microphoneLevel:101}, null, {cursor:1}, {delivery:'browser'}, {targetId:'x'}, {audio:'auto'}, {fps:24}, {maxDurationSeconds:0}, {maxDurationSeconds:43201}]) {
    assert.throws(() => parse({video}));
  }
});

await test('capability support, permission, and source availability remain independent', () => {
  const raw = snapshot(); raw.capabilities.video.supported = false;
  raw.capabilities.video.targets.window.sourceAvailable = false;
  raw.capabilities.screenshot.targets.region.permission = 'denied';
  const parsed = parseCaptureSnapshot(raw);
  assert.equal(parsed.capabilities.screenshot.permission, 'prompt');
  assert.equal(parsed.capabilities.screenshot.targets.region.permission, 'denied');
  assert.equal(parsed.capabilities.screenshot.targets.window.sourceAvailable, true);
  assert.equal(parsed.capabilities.video.supported, false);
  assert.equal(parsed.capabilities.video.targets.window.sourceAvailable, false);
  assert.equal(parsed.capabilities.video.targets.region.permission, 'prompt');
  raw.capabilities.video.supported = true;
  raw.capabilities.video.targets.window.sourceAvailable = true;
  assert.equal(parsed.capabilities.video.supported, false);
  assert.equal(parsed.capabilities.video.targets.window.sourceAvailable, false);
});

await test('each mode requires its own targets and permits only its own window selection methods', () => {
  const {screenshot, video} = snapshot().capabilities;
  const parse = (capabilities:unknown) => parseCaptureSnapshot({...snapshot(), capabilities}).capabilities;
  for (const shot of ['active','system']) {
    for (const recording of ['list','active','system']) {
      const input = {screenshot:mode(shot), video:mode(recording)};
      assert.deepEqual(parse(input), input);
    }
  }
  const {targets, ...incomplete} = video;
  for (const invalid of [
    {screenshot:mode('list'), video}, {screenshot, video:mode('native')},
    {screenshot, video, targets}, {screenshot, video:incomplete},
    {screenshot, video:{...video, permission:'assumed'}},
    {screenshot, video:{...video, extra:true}},
    {screenshot:{...screenshot, targets:{...targets, other:supported}}, video},
    {screenshot:{...screenshot, targets:{...targets, window:{...supported, permission:'invalid'}}}, video},
    {screenshot, video:{...video, targets:{...targets, region:{...supported, handle:1}}}},
    {screenshot, video:{...video, targets:{...targets, display:{...supported, sourceAvailable:1}}}},
  ]) assert.throws(() => parse(invalid));
});

await test('rejects foreign payloads, invalid numbers, unknown commands, and incomplete capabilities', () => {
  const bad = [null, [], {}, {...snapshot(), setupRequired:'no'}, { ...snapshot(), operationEpoch: -1 }, { ...snapshot(), operationEpoch: Number.MAX_SAFE_INTEGER + 1 }, { ...snapshot(), revision: -1 }, { ...snapshot(), elapsedMs: Infinity },
    { ...snapshot(), revision: Number.MAX_SAFE_INTEGER + 1 }, { ...snapshot(), phase: 'publishing-secret-file' },
    { ...snapshot(), commands: ['start', 'start'] }, { ...snapshot(), commands: ['shell-execute'] },
    { ...snapshot(), media: 'unrequested bytes' }, { ...snapshot(), capabilities: {} },
    { ...snapshot(), capabilities: { ...snapshot().capabilities, screenshot: { supported: true } } }];
  for (const value of bad) assert.throws(() => parseCaptureSnapshot(value));
});

await test('capture setup projects selected values and rejects malformed or unrelated data', () => {
  const profile = {
    audio:'mixed', microphone:'default', inputs:null, fps:30, videoCursor:true, screenshotCursor:false, collectPointerEvents:false,
    maxDurationSeconds:3600, ask:false, targetLabel:'Browser · #2',
  };
  assert.equal(parseCaptureSnapshot(snapshot()).setup, null);
  const { setup: initial, ...missing } = snapshot();
  assert.equal(initial, null);
  assert.throws(() => parseCaptureSnapshot(missing));
  for (const setup of [profile, {...profile, audio:'microphone', fps:24, ask:true, maxDurationSeconds:1, targetLabel:null},
    {...profile, audio:'system', fps:60, maxDurationSeconds:43_200}]) {
    const parsed = parseCaptureSnapshot({...snapshot(), setup});
    assert.deepEqual(parsed.setup, setup);
    assert.notEqual(parsed.setup, setup);
  }
  for (const setup of [false, {}, [], {...profile, device:'extra'}, {...profile, audio:'unknown'}, {...profile, fps:'24'},
    {...profile, fps:25}, {...profile, videoCursor:null}, {...profile, screenshotCursor:0}, {...profile, ask:1},
    {...profile, collectPointerEvents:'false'}, ...[0, 0.1, 43_201, NaN].map(maxDurationSeconds => ({...profile, maxDurationSeconds})),
    ...[4, ' ', 'a\nb', 'a\u202eb', 'a'.repeat(129)].map(targetLabel => ({...profile, targetLabel}))]) {
    assert.throws(() => parseCaptureSnapshot({...snapshot(), setup}));
  }
});

await test('pending count distinguishes an unavailable count from zero, the page limit and overflow', () => {
  for (const value of [null, 0, 1, 64, 65]) assert.equal(parsePendingCount(value), value);
  for (const value of [false, undefined, '1', 1.5, -1, 66, Infinity]) assert.throws(() => parsePendingCount(value));
});
