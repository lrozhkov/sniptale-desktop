import { createContext, useContext } from 'react';

type Modifiers = Pick<KeyboardEvent, 'ctrlKey' | 'altKey' | 'shiftKey' | 'metaKey'>;
type ResultKey = Modifiers & Pick<KeyboardEvent, 'defaultPrevented' | 'isComposing' | 'code' | 'key'>;
const metaToken = /^(win|windows|cmd|meta)$/i;

/** Global hotkeys keep literal Control and Meta independent in the existing settings format. */
export function hotkeyModifiers(event: Modifiers) {
  return [event.ctrlKey && 'Ctrl', event.altKey && 'Alt', event.shiftKey && 'Shift', event.metaKey && 'Win']
    .filter(value => value !== false);
}

/** Compare aliases for feedback. Rust owns validation and registration. */
export function hotkeyIdentity(value: string) {
  const parts = value.toLowerCase().split('+').map(token => token.trim()
    .replace(/^control$/, 'ctrl').replace(metaToken, 'win').replace(/^(prtsc|print[ -]screen)$/, 'printscreen'));
  return [...new Set(parts)].sort().join('+');
}

export function shortcutProfile(profile: string | null) {
  const meta = profile === 'cmd' ? 'Cmd' : profile === 'super' ? 'Super' : 'Win';
  const command = meta === 'Cmd';
  function shortcut(key: 'C' | 'S') {
    return { label: `${command ? 'Cmd' : 'Ctrl'}+${key}`, aria: `${command ? 'Meta' : 'Control'}+${key}` };
  }
  return {
    copy: shortcut('C'),
    save: shortcut('S'),
    hotkey(value: string) {
      return value.split('+').map(token => metaToken.test(token.trim()) ? meta : token).join('+');
    },
    resultAction(event: ResultKey, editing: boolean): 'close' | 'copy' | 'save' | null {
      if (editing || event.defaultPrevented || event.isComposing || event.altKey || event.shiftKey) return null;
      if (event.key === 'Escape') return event.ctrlKey || event.metaKey ? null : 'close';
      const primaryOnly = command ? event.metaKey && !event.ctrlKey : event.ctrlKey && !event.metaKey;
      if (!primaryOnly) return null;
      const code = event.code || `Key${event.key.toUpperCase()}`;
      return code === 'KeyC' ? 'copy' : code === 'KeyS' ? 'save' : null;
    },
  };
}

export const KeyboardProfile = createContext(shortcutProfile(null));
export function useKeyboard() { return useContext(KeyboardProfile); }
