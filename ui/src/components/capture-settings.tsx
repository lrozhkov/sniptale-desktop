import { FolderOpen, RefreshCw } from 'lucide-react';
import { useId } from 'react';
import { hotkeyIdentity } from '../client/shortcuts';
import { useText } from '../localization/context';
import { DraftCheckbox, SettingsChoice, SettingsGroup, SettingsNumber, SettingsRow, SettingsSaveBar, ShortcutField } from './settings-controls';

export type CaptureSettingsSection = 'capture' | 'video' | 'audio' | 'shortcuts';
import type { CaptureSettingsDraft } from '../client/settings';
export type { CaptureSettingsDraft } from '../client/settings';
export type CaptureSettingsPresentation = {
  draft: CaptureSettingsDraft; change: (value: CaptureSettingsDraft) => void;
  devices: {value: string; label: string; disabled?: boolean; detail?: string}[];
  chooseFolder: () => void; refreshDevices: () => void; apply: () => void; cancel: () => void;
  audioSources?: {value: 'system' | 'microphone' | 'mixed'; disabled: boolean}[];
  dirty: boolean; pending: boolean; unavailable: boolean; failure: string | null;
};
const shortcuts = [
  ['screenshot-screen', 'shortcut-screen'], ['screenshot-active-window', 'shortcut-window'], ['screenshot-region', 'shortcut-region'],
  ['recording-start-screen', 'shortcut-record-screen'], ['recording-start-active-window', 'shortcut-record-window'],
  ['recording-start-region', 'shortcut-record-region'], ['recording-pause-resume', 'shortcut-pause-resume'], ['recording-stop', 'shortcut-stop'],
] as const;

function duplicateShortcuts(hotkeys: CaptureSettingsDraft['hotkeys']) {
  const first = new Map<string, string>();
  const duplicates = new Set<string>();
  for (const [action] of shortcuts) {
    const label = hotkeys[action];
    if (!label) continue;
    const key = hotkeyIdentity(label);
    const other = first.get(key);
    if (other) { duplicates.add(other); duplicates.add(action); }
    else first.set(key, action);
  }
  return duplicates;
}

export function CaptureSettingsForm({ section, model }: { section: CaptureSettingsSection; model: CaptureSettingsPresentation }) {
  const { t } = useText();
  const { draft, change } = model;
  const disabled = model.pending || model.unavailable;
  const duplicates = duplicateShortcuts(draft.hotkeys);
  const folderId = useId();
  const patch = (next: Partial<CaptureSettingsDraft>) => change({ ...draft, ...next });
  return <form className="capture-settings-form" onSubmit={(event) => { event.preventDefault(); if (model.dirty && !disabled && !duplicates.size) model.apply(); }}>
    <fieldset disabled={disabled} data-target={section}>
      {section === 'capture' && <>
        <SettingsGroup title={t('settings-save-location')}>
          <div className="destination-field"><FolderOpen aria-hidden="true" /><span id={folderId} title={draft.destinationPath}>
            {draft.destinationPath ? <bdi dir="ltr">{draft.destinationPath}</bdi> : t('settings-setup-description')}
          </span>
            <button type="button" className="tool-button" aria-describedby={folderId} onClick={model.chooseFolder}>
              {t(draft.destinationPath ? 'settings-change-folder' : 'settings-choose-folder')}
            </button></div>
        </SettingsGroup>
        <SettingsGroup title={t('settings-screenshots')}>
          <DraftCheckbox label={t('settings-screenshot-cursor')} checked={draft.screenshotIncludeCursor} onChange={(value) => patch({ screenshotIncludeCursor: value })} />
        </SettingsGroup>
      </>}
      {section === 'video' && <>
        <SettingsGroup title={t('web-video-encoding')}>
          <SettingsRow label={t('settings-quality')}><SettingsChoice label={t('settings-quality')} value={draft.videoQuality}
            choices={(['low', 'balanced', 'high', 'ultra'] as const).map((value) => ({value, label:t(`quality-${value}`)}))} onChange={(videoQuality) => patch({videoQuality})} /></SettingsRow>
          <SettingsRow label={t('settings-frame-rate')}><SettingsChoice label={t('settings-frame-rate')} value={draft.videoFps}
            choices={(['24', '30', '60'] as const).map((value) => ({value, label:t('value-fps', {value})}))} onChange={(videoFps) => patch({videoFps})} /></SettingsRow>
        </SettingsGroup>
        <SettingsGroup title={t('panel-recording')}>
          <DraftCheckbox label={t('field-include-cursor')} checked={draft.videoIncludeCursor} onChange={(videoIncludeCursor) => patch({videoIncludeCursor})} />
          <DraftCheckbox label={t('settings-pointer-highlights')} detail={t('web-pointer-highlights-detail')} checked={draft.collectPointerEvents} onChange={(collectPointerEvents) => patch({collectPointerEvents})} />
        </SettingsGroup>
        <SettingsGroup title={t('web-settings-advanced')}>
          <SettingsRow label={t('settings-video-bitrate')} detail={t('web-bitrate-automatic')}><SettingsNumber label={t('settings-video-bitrate')} value={draft.videoBitrateOverrideMbps} optional unit="Mbps" onChange={(videoBitrateOverrideMbps) => patch({videoBitrateOverrideMbps})} /></SettingsRow>
          <SettingsRow label={t('settings-encoder')}><SettingsChoice label={t('settings-encoder')} value={draft.videoHardwarePreference}
            choices={[{value:'prefer', label:t('encoder-prefer')}, {value:'software', label:t('encoder-software')}]} onChange={(videoHardwarePreference) => patch({videoHardwarePreference})} /></SettingsRow>
          <SettingsRow label={t('settings-duration')}><SettingsNumber label={t('settings-duration')} unit={t('web-seconds-short')} value={draft.videoMaxDurationSeconds} onChange={(videoMaxDurationSeconds) => patch({videoMaxDurationSeconds})} /></SettingsRow>
        </SettingsGroup>
      </>}
      {section === 'audio' && <><SettingsGroup>
        <SettingsRow label={t('settings-audio-source')}><SettingsChoice label={t('settings-audio-source')} value={draft.audioSourceMode}
          choices={(model.audioSources ?? (['system', 'microphone', 'mixed'] as const).map((value) => ({value, disabled:false}))).map((option) => ({...option, label:t(`settings-audio-${option.value}`)}))} onChange={(audioSourceMode) => patch({audioSourceMode})} /></SettingsRow>
        <SettingsRow label={t('settings-microphone')}><div className="settings-inline-actions"><SettingsChoice label={t('settings-microphone')} value={draft.microphoneDeviceId}
          choices={model.devices} disabled={draft.audioSourceMode === 'system'} onChange={(microphoneDeviceId) => patch({microphoneDeviceId})} />
          <button type="button" className="tool-button" aria-label={t('settings-refresh-devices')} title={t('settings-refresh-devices')} onClick={model.refreshDevices}><RefreshCw /></button></div></SettingsRow>
      </SettingsGroup>
      <SettingsGroup title={t('web-settings-advanced')}>
        <SettingsRow label={t('settings-audio-quality')}><SettingsNumber label={t('settings-audio-quality')} unit="kbps" value={draft.audioBitrateKbps} onChange={(audioBitrateKbps) => patch({audioBitrateKbps})} /></SettingsRow>
      </SettingsGroup></>}
      {section === 'shortcuts' && <>
        {([
          { title: 'settings-screenshots', items: shortcuts.slice(0, 3) },
          { title: 'panel-recording', items: shortcuts.slice(3) },
        ] as const).map(({title, items}) => <SettingsGroup title={t(title)} key={title}>
          {items.map(([action, label]) => <SettingsRow key={action} label={t(label)}><ShortcutField label={t(label)} duplicate={duplicates.has(action)} value={draft.hotkeys[action] ?? ''}
            onChange={(value) => patch({hotkeys:{...draft.hotkeys, [action]:value}})} /></SettingsRow>)}
        </SettingsGroup>)}
      </>}
    </fieldset>
    <SettingsSaveBar {...model} scope="profile" invalid={duplicates.size > 0}
      failure={duplicates.size && section !== 'shortcuts' ? 'web-settings-fix-shortcuts' : model.failure} />
  </form>;
}
