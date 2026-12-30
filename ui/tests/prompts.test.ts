import assert from 'node:assert/strict';
import test from 'node:test';
import { parsePromptView } from '../src/client/prompts.ts';
await test('prompt parsing rejects unknown actions, excess destinations and untrusted labels', () => {
  const valid = {generation:1, content:{kind:'connection', extension:'Extension', launcher:'Browser', category:'browser'}};
  assert.deepEqual(parsePromptView(valid), valid);
  assert.deepEqual(parsePromptView({generation:2, content:{kind:'quit-recording'}}), {generation:2, content:{kind:'quit-recording'}});
  const discard = {generation:3, content:{kind:'discard-recording'}};
  assert.deepEqual(parsePromptView(discard), discard);
  assert.throws(() => parsePromptView({...discard, content:{...discard.content, recordingId:'other'}}));
  for (const kind of ['export-job', 'restore-export', 'discard-export']) {
    const prompt = {generation:3, content:{kind, profile:'Chrome — Test profile'}};
    assert.deepEqual(parsePromptView(prompt), prompt);
    assert.throws(() => parsePromptView({...prompt, content:{kind}}));
    assert.throws(() => parsePromptView({...prompt, content:{...prompt.content, allow:true}}));
  }
  for (const raw of [null, {}, {...valid, generation:0}, {...valid, generation:Infinity},
    {...valid, content:{...valid.content, command:'capture'}},
    {...valid, content:{...valid.content, launcher:'raw\nvalue'}},
    {...valid, content:{kind:'destination', localSaved:false, targets:Array(17).fill('Browser')}},
    {...valid, content:{kind:'destination', localSaved:false, targets:[null]}},
    {...valid, content:{kind:'unknown'}}]) assert.throws(() => parsePromptView(raw));
});
