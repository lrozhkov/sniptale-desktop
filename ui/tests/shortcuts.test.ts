import assert from 'node:assert/strict';
import test from 'node:test';
import { hotkeyIdentity, hotkeyModifiers, shortcutProfile } from '../src/client/shortcuts.ts';

const plain = {
  key:'c', code:'KeyC', ctrlKey:false, metaKey:false, shiftKey:false, altKey:false,
  isComposing:false, defaultPrevented:false,
};

await test('result commands use the same primary modifier as their visible and accessible hints', () => {
  for (const profile of ['win', 'super', 'cmd', null, 'unknown']) {
    const keyboard = shortcutProfile(profile);
    const command = profile === 'cmd';
    const primary = {...plain, ctrlKey:!command, metaKey:command};
    assert.deepEqual(keyboard.copy, command ? {label:'Cmd+C', aria:'Meta+C'} : {label:'Ctrl+C', aria:'Control+C'});
    assert.deepEqual(keyboard.save, command ? {label:'Cmd+S', aria:'Meta+S'} : {label:'Ctrl+S', aria:'Control+S'});
    assert.equal(keyboard.resultAction({...primary, key:'с'}, false), 'copy');
    assert.equal(keyboard.resultAction({...primary, key:'ы', code:'KeyS'}, false), 'save');
    assert.equal(keyboard.resultAction({...primary, key:'s', code:''}, false), 'save');
    assert.equal(keyboard.resultAction({...primary, key:'s', code:'KeyX'}, false), null);
    assert.equal(keyboard.resultAction({...plain, key:'Escape', code:'Escape'}, false), 'close');
    assert.equal(keyboard.resultAction({...primary, key:'Escape', code:'Escape'}, false), null);
    assert.equal(keyboard.resultAction(primary, true), null);
    for (const event of [plain, {...plain, ctrlKey:command, metaKey:!command}, {...primary, ctrlKey:true, metaKey:true},
      {...primary, shiftKey:true}, {...primary, altKey:true}, {...primary, isComposing:true}, {...primary, defaultPrevented:true}]) {
      assert.equal(keyboard.resultAction(event, false), null);
    }
  }
});

await test('shortcut capture preserves literal Control and Meta across keyboard conventions', () => {
  const chord = [...hotkeyModifiers({...plain, ctrlKey:true, metaKey:true}), 'K'].join('+');
  assert.equal(chord, 'Ctrl+Win+K');
  assert.equal(shortcutProfile('cmd').hotkey(chord), 'Ctrl+Cmd+K');
  assert.equal(shortcutProfile('super').hotkey(chord), 'Ctrl+Super+K');
  assert.equal(shortcutProfile('win').hotkey(chord), 'Ctrl+Win+K');
  assert.equal(shortcutProfile('cmd').hotkey('Ctrl+Shift+S'), 'Ctrl+Shift+S');
  for (const token of ['Meta', 'cmd', 'WINDOWS', 'Win']) {
    assert.equal(shortcutProfile('super').hotkey(`${token}+K`), 'Super+K');
    assert.equal(hotkeyIdentity(`${token}+Control+k`), hotkeyIdentity(chord));
  }
  assert.notEqual(hotkeyIdentity('Ctrl+K'), hotkeyIdentity('Cmd+K'));
  assert.equal(hotkeyIdentity('Alt+PrtSc'), hotkeyIdentity('alt+Print Screen'));
});
