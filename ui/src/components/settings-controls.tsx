import { Check, Keyboard } from 'lucide-react';
import { useId, useState } from 'react';
import type { ReactNode } from 'react';
import { hotkeyModifiers, useKeyboard } from '../client/shortcuts';
import { useText } from '../localization/context';
import { ChoiceMenu } from './menu';

export function SettingsGroup({ title, children }: { title?: string; children: ReactNode }) {
  return <div className="settings-group">
    {title && <h3>{title}</h3>}
    <div className="settings-group-fields">{children}</div>
  </div>;
}

export function SettingsRow({ label, detail, children }: { label: string; detail?: string; children: ReactNode }) {
  return <div className="settings-row"><div className="settings-row-copy"><span>{label}</span>{detail && <small>{detail}</small>}</div><div className="settings-row-control">{children}</div></div>;
}
export function DraftCheckbox({ label, detail, checked, disabled, onChange }: {
  label: string; detail?: string; checked: boolean; disabled?: boolean; onChange: (value: boolean) => void;
}) {
  const description = useId();
  return <label className="draft-checkbox"><input aria-label={label} aria-describedby={detail ? description : undefined} type="checkbox" checked={checked} disabled={disabled} onChange={(event) => onChange(event.target.checked)} />
    <span className="checkbox-mark" aria-hidden="true"><Check /></span><span>{label}{detail && <small id={description}>{detail}</small>}</span></label>;
}
export function SettingsChoice<T extends string>({ label, value, choices, onChange, disabled }: {
  label: string; value: T; choices: {value: T; label: string; disabled?: boolean; detail?: string}[];
  onChange: (value: T) => void; disabled?: boolean;
}) {
  return <ChoiceMenu appearance="field" label={label} value={value} choices={choices} disabled={disabled}
    onChange={(next) => { const selected = choices.find((choice) => choice.value === next); if (selected) onChange(selected.value); }}>
    <span title={choices.find((choice) => choice.value === value)?.label}>{choices.find((choice) => choice.value === value)?.label ?? value}</span>
  </ChoiceMenu>;
}
export function SettingsNumber({ label, value, onChange, unit, disabled, optional = false }: {
  label: string; value: number | null; onChange: (value: number | null) => void; unit: string; disabled?: boolean; optional?: boolean;
}) {
  const { t } = useText();
  return <label className="settings-number"><input aria-label={label} type="number" min="1" step="1" required={!optional}
    value={value ?? ''} disabled={disabled} placeholder={optional ? t('option-automatic') : undefined}
    onChange={(event) => onChange(Number.isFinite(event.target.valueAsNumber) ? event.target.valueAsNumber : null)} /><span>{unit}</span></label>;
}
export function ShortcutField({ label, value, disabled, duplicate, onChange }: {
  label: string; value: string; disabled?: boolean; duplicate: boolean; onChange: (value: string) => void;
}) {
  const keyboard = useKeyboard();
  const { t } = useText();
  const id = useId();
  const [editing, setEditing] = useState(false);
  const [invalidKey, setInvalidKey] = useState(false);
  const error = invalidKey ? 'web-settings-shortcut-invalid' : duplicate ? 'web-settings-shortcut-conflict' : null;
  function finishEditing() { setEditing(false); setInvalidKey(false); }
  return <div className="shortcut-control">
    <button type="button" className="shortcut-field" aria-label={label} aria-describedby={id}
    aria-invalid={!!error} aria-errormessage={error ? id + '-error' : undefined}
    disabled={disabled} data-editing={editing} onClick={event => {
      event.currentTarget.focus({preventScroll:true});
      setEditing(true);
    }} onBlur={finishEditing}
    onKeyDown={(event) => {
      if (!editing) return;
      if (event.key === 'Tab') { finishEditing(); return; }
      event.preventDefault(); event.stopPropagation();
      if (event.key === 'Escape') { finishEditing(); return; }
      if (['Control', 'Alt', 'Shift', 'Meta'].includes(event.key)) return;
      const modifiers = hotkeyModifiers(event);
      if ((event.key === 'Delete' || event.key === 'Backspace') && !modifiers.length) {
        onChange(''); finishEditing(); return;
      }
      if (event.code !== 'PrintScreen' && (!modifiers.length || !/^(Key[A-Z]|Digit[0-9]|F([1-9]|1\d|2[0-4]))$/.test(event.code))) {
        setInvalidKey(true); return;
      }
      onChange([...modifiers, event.code.replace(/^(Key|Digit)/, '')].join('+'));
      finishEditing();
    }}><Keyboard aria-hidden="true" /><span id={id}>{editing ? t('shortcut-capturing') : keyboard.hotkey(value) || t('shortcut-not-set')}</span></button>
    {error && <small id={id + '-error'} className="error" role="alert">{t(error)}</small>}
  </div>;
}

/** One action/status row for independently persisted settings forms. */
export function SettingsSaveBar({dirty, pending, unavailable, failure, cancel, scope, invalid = false}: {
  dirty:boolean; pending:boolean; unavailable:boolean; failure:string | null; cancel:() => void; scope: 'profile' | 'delivery';
  invalid?: boolean;
}) {
  const { t } = useText();
  const scopeId = useId();
  return <div className="settings-save-bar" data-dirty={dirty}><div>
    <p className="settings-scope" id={scopeId}>{t(scope === 'profile' ? 'web-profile-scope' : 'web-delivery-scope')}</p>
    <p role={failure ? 'alert' : 'status'}>{failure ? t(failure) : unavailable ? t('web-settings-unavailable') : pending ? t('web-settings-saving') : dirty ? t('web-settings-unsaved') : t('web-settings-up-to-date')}</p>
    </div>
    <div className="settings-inline-actions"><button type="button" className="tool-button" aria-describedby={scopeId} disabled={!dirty || pending} onClick={cancel}>{t('web-settings-revert')}</button>
      <button type="submit" className="primary-button" aria-describedby={scopeId} disabled={!dirty || pending || unavailable || invalid}>{t('settings-apply')}</button></div></div>;
}
