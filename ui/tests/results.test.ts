import assert from 'node:assert/strict';
import test from 'node:test';
import { parseResultSnapshot } from '../src/client/results.ts';

const target = {id:'a'.repeat(64), label:'Edge · Work'};
const screenshot = {id:'review-a', width:1024, height:768, rejected:false, saving:false, destination:null};
const video = {
  id:'asset-1', kind:'recording', saved:true, rejected:false, targetId:target.id,
  totalBytes:50672, durationMs:124567, createdMs:1798360330123, canRecover:true,
};
const image = {
  ...video, id:'asset-2', kind:'screenshot', saved:false, durationMs:null,
  rejected:true, canRecover:false, targetId:null,
};
const snapshot = {
  sets:[], screenshots:[screenshot], targets:[target], defaultTarget:target.id,
  pending:[video, image], more:true, unavailable:true,
};

await test('independent review and recovery lists keep valid rows on partial failure', () => {
  const raw = structuredClone(snapshot);
  const parsed = parseResultSnapshot(raw);
  assert.deepEqual(parsed, snapshot);
  raw.pending[0].canRecover = false;
  raw.targets[0].label = 'Changed';
  assert.equal(parsed.pending[0].canRecover, true);
  assert.equal(parsed.targets[0].label, target.label);
  const assigned = {...screenshot, destination:{targetId:target.id, openEditor:true}};
  const missingTarget = parseResultSnapshot({...snapshot, screenshots:[assigned], targets:[]});
  assert.equal(missingTarget.screenshots[0].destination?.targetId, target.id);
  assert.equal(missingTarget.pending[0].targetId, target.id);
});

await test('result lists reject duplicate identities, extra fields and oversized snapshots', () => {
  const makeList = (length:number) => Array.from({length}, (_,i) => ({...video, id:'asset-' + i}));
  assert.equal(parseResultSnapshot({...snapshot, pending:makeList(32)}).pending.length, 32);
  for (const raw of [
    {...snapshot, pending:makeList(33)}, {...snapshot, pending:[video, video]},
    {...snapshot, screenshots:[screenshot, screenshot]}, {...snapshot, targets:[target, target]},
    {...snapshot, targets:[{...target, label:'\ninvalid'}]}, {...snapshot, unavailable:0},
    {...snapshot, more:null}, {...snapshot, pending:undefined}, {...snapshot, media:'unexpected'},
    {...snapshot, screenshots:[{...screenshot, destination:{targetId:'x', openEditor:true}}]},
  ]) assert.throws(() => parseResultSnapshot(raw));
});

await test('only validated asset jobs and format-specific recovery metadata reach the result window', () => {
  for (const row of [
    {...video, id:'../asset'}, {...video, id:'not_an_asset'}, {...video, id:'x'.repeat(97)},
    {...video, id:''}, {...video, kind:'export'}, {...video, targetId:'browser'},
    {...video, durationMs:null}, {...video, durationMs:0}, {...image, durationMs:1},
    {...video, createdMs:-1}, {...video, createdMs:Number.MAX_SAFE_INTEGER},
    {...video, totalBytes:0}, {...video, totalBytes:1.5}, {...video, totalBytes:Infinity},
    {...video, saved:1}, {...video, rejected:'false'}, {...video, canRecover:'true'},
    {...video, canRecover:undefined}, {...video, path:'unexpected'},
  ]) assert.throws(() => parseResultSnapshot({...snapshot, pending:[row]}));
});

await test('recording sets describe every source and keep the original recipient', () => {
  const row = {id:'1'.repeat(64), windows:2, cameras:1, display:false, createdMs:1234,
    targetId:target.id, ready:true, stage:'rejected', openEditor:true};
  assert.deepEqual(parseResultSnapshot({...snapshot, sets:[row], targets:[]}).sets, [row]);
  for (const invalid of [{...row, windows:0}, {...row, display:true}, {...row, cameras:3},
    {...row, targetId:null}, {...row, stage:'history', ready:false}, {...row, stage:'waiting'}, {...row, stage:1}, {...row, id:'1'}, {...row, path:'x'}]) {
    assert.throws(() => parseResultSnapshot({...snapshot, sets:[invalid]}));
  }
});

await test('bulk send binds only undecided screenshot rows and validates the complete set', () => {
  const batch = {token:'b'.repeat(64),count:2};
  const screenshots = [screenshot, {...screenshot,id:'next'}];
  const raw = {...snapshot, more:false, unavailable:false, screenshots, batch};
  assert.deepEqual(parseResultSnapshot(raw).batch, batch);
  for (const invalid of [null, {...batch,token:'../file'}, {...batch,count:1}, {...batch,count:3}, {...batch,extra:true}]) {
    assert.throws(() => parseResultSnapshot({...raw, batch:invalid}));
  }
  for (const patch of [{saving:true}, {rejected:true}, {destination:{targetId:target.id,openEditor:false}}]) {
    assert.throws(() => parseResultSnapshot({...raw, screenshots:[screenshot,{...screenshots[1],...patch}]}));
  }
  const full = Array.from({length:32}, (_,i) => ({...screenshot,id:'frame-' + i}));
  assert.equal(parseResultSnapshot({...raw, more:true, screenshots:full, batch:{...batch,count:42}}).batch?.count, 42);
});
