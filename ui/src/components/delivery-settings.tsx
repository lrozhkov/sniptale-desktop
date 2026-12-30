import { FolderOpen, RefreshCw } from 'lucide-react';
import type { BrowserDelivery, DeliverySelection } from '../client/settings';
import { useText } from '../localization/context';
import { SettingsChoice, SettingsGroup, SettingsRow, SettingsSaveBar } from './settings-controls';

export type DeliverySettingsPresentation = {
  delivery: BrowserDelivery; draft: DeliverySelection; change: (value: DeliverySelection) => void;
  dirty: boolean; pending: boolean; unavailable: boolean; failure: string | null;
  apply: () => void; cancel: () => void; refresh: () => void;
};
export function DeliverySettings({ model, onShowFolder }: { model: DeliverySettingsPresentation; onShowFolder: () => void }) {
  const { t } = useText();
  const disabled = model.pending || model.unavailable;
  const choices: {value:string; label:string; disabled?:boolean}[] = [{value:'', label:t('settings-local-folder')}, ...model.delivery.targets.map((target) => ({value:target.id, label:target.label}))];
  const { targetId, askAfterCapture } = model.draft;
  const missing = targetId !== null && !choices.some((choice) => choice.value === targetId);
  if (missing) choices.push({value:targetId, label:t('web-delivery-missing'), disabled:true});
  const automatic = targetId ? 'web-delivery-auto-browser' : 'web-delivery-auto-folder';
  return <form onSubmit={(event) => { event.preventDefault(); if (model.dirty && !disabled && !missing) model.apply(); }}>
    <fieldset className="delivery-settings-fields" disabled={disabled}>
      <SettingsGroup>
        <SettingsRow label={t('settings-delivery')}><div className="settings-inline-actions">
          <SettingsChoice label={t('settings-delivery')} value={model.draft.targetId ?? ''} choices={choices}
            onChange={(value) => model.change({...model.draft, targetId:value || null})} />
          <button type="button" className="tool-button" title={t('settings-refresh-browsers')} aria-label={t('settings-refresh-browsers')} onClick={model.refresh}><RefreshCw /></button>
        </div></SettingsRow>
        {!model.delivery.targets.length && <p className="parameter-hint">{t('web-delivery-empty')}</p>}
        <div role="radiogroup" aria-label={t('web-after-capture')} className="delivery-modes">
          {[false, true].map(ask => <label key={String(ask)}>
            <input type="radio" name="delivery-mode" checked={askAfterCapture === ask}
              onChange={() => model.change({...model.draft, askAfterCapture:ask})} />
            {t(ask ? 'settings-ask-destination' : targetId ? 'web-library-auto' : 'web-folder-auto')}
          </label>)}
        </div>
      </SettingsGroup>
      <div className="delivery-summary" aria-live="polite">
        {missing ? <p className="error">{t('web-delivery-reselect')}</p> : askAfterCapture ?
          <dl>
            <div><dt>PNG</dt><dd>{t('web-delivery-ask-screenshot')}</dd></div>
            <div><dt>MP4</dt><dd>{t('web-delivery-ask-recording')}</dd></div>
          </dl> : <p>{t(automatic)}</p>}
        <button type="button" className="tool-button" onClick={onShowFolder}>
          <FolderOpen aria-hidden="true" />{t('web-delivery-open-folder-settings')}
        </button>
      </div>
    </fieldset>
    <SettingsSaveBar {...model} scope="delivery" invalid={missing} />
  </form>;
}
