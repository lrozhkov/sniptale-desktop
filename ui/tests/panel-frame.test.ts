import assert from 'node:assert/strict';
import test from 'node:test';
import { parsePanelInsets } from '../src/client/panel-frame.ts';
await test('panel frame responses accept bounded insets and reject malformed layout data', () => {
  const valid = {left:12, top:332, aboveRoom:332, belowRoom:122, feedbackAbove:true, overlayAbove:true};
  assert.deepEqual(parsePanelInsets(valid), valid);
  assert.equal(parsePanelInsets({...valid, top:1028}).top, 1028);
  for (const raw of [null, {}, {...valid, top:Infinity}, {...valid, left:-1}, {...valid, top:1041},
    {...valid, aboveRoom:521}, {...valid, belowRoom:NaN}, {...valid, aboveRoom:-1}, {...valid, belowRoom:'12'},
    {...valid, feedbackAbove:'yes'}, {...valid, overlayAbove:1}, {...valid, extra:true}]) assert.throws(() => parsePanelInsets(raw));
});
