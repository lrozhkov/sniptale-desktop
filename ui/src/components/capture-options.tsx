import { AppWindow, Check, Monitor, Pin, Scan } from 'lucide-react';
import { useId, useState, type Ref } from 'react';
import type { CaptureCapability, CaptureClient, CaptureKind, CaptureTarget, RecordWindow } from '../client/types';
import { WindowOptions } from './capture-window';
import { useText } from '../localization/context';
import { SessionOptions, type useCaptureSession } from './capture-session';
import { Popover } from './menu';

const targetIcons = { region: Scan, display: Monitor, window: AppWindow };
const targetKeys = { region: 'panel-region', display: 'panel-screen', window: 'panel-window' };
const qualityKeys = { low: 'quality-low', balanced: 'quality-balanced', high: 'quality-high', ultra: 'quality-ultra' };
export function targetAccess(mode: CaptureCapability | undefined, target: CaptureTarget, pinned = false) {
  const source = mode?.targets[target];
  const supported = !!mode?.supported && !!source?.supported;
  const denied = mode?.permission === 'denied' || source?.permission === 'denied';
  const allowed = supported && !denied && !!mode?.sourceAvailable;
  // In list mode the window availability flag describes the foreground window only.
  const list = allowed && target === 'window' && mode?.windowSelection === 'list';
  return {supported, denied, list, ready:pinned ? list : allowed && !!source?.sourceAvailable};
}
export function captureTime(seconds: number, locale: string) {
  const pair = new Intl.NumberFormat(locale, { minimumIntegerDigits: 2, useGrouping: false });
  return [Math.floor(seconds / 3600), Math.floor(seconds / 60) % 60, seconds % 60].map((part) => pair.format(part)).join(':');
}

export function CaptureOptions({ kind, target, setTarget, mode, disabled, ready, session, client, openRef, openDelivery }: {
  openDelivery:() => void;
  client:CaptureClient;
  openRef:Ref<() => void>;
  kind:CaptureKind; target:CaptureTarget; setTarget:(target:CaptureTarget) => void; mode:CaptureCapability | undefined;
  disabled:boolean; ready?:boolean; session: ReturnType<typeof useCaptureSession>;
}) {
  const {quality} = session;
  const { t } = useText();
  const group = useId();
  // Titles belong to this panel only. The resident owns the actual selection.
  const [shown, showWindow] = useState<RecordWindow>();
  const pinned = session.window;
  const windowAccess = targetAccess(mode, 'window');
  const list = windowAccess.list && !!session.setup;
  const system = mode?.windowSelection === 'system';
  const sourceKey = (value:CaptureTarget) => value === 'window' && system ? 'web-source-window' : targetKeys[value];
  if ((!pinned || !list) && shown) showWindow(undefined);
  const title = list && pinned && shown?.key.join() === pinned.key.join() ? shown.label : undefined;
  const SourceIcon = pinned ? Pin : targetIcons[target];
  const shortSource = t(target === 'region' ? 'panel-region' : target === 'display' ? 'web-source-screen' : 'web-source-window');
  const source = title ? `${t('web-record-window')} · \u2068${title}\u2069` : t(pinned ? 'web-record-window' : sourceKey(target));
  const summary = kind === 'video' ? `${source} · ${t(qualityKeys[quality])}` : source;
  return <Popover openRef={openRef} label={t('web-capture-options')} description={session.modified ? `${summary} · ${t('web-session-hint')}` : summary} disabled={disabled} ready={ready} content={(close) => <>
    <fieldset><legend className="visually-hidden">{t('panel-target-label')}</legend>
      <div className="source-options">
        {(['region', 'display', 'window'] as const).map((value) => {
          const Icon = targetIcons[value];
          const pick = value === 'window' && list;
          const hint = value === 'display' ? undefined : t(value === 'region' ? 'panel-select-region' :
            system ? 'web-window-system' : pick ? 'web-record-window' : 'panel-select-window');
          return <label className="source-option" key={value} title={hint}>
            <input type="radio" name={`${group}-source`} checked={target === value} value={value}
              aria-label={t(sourceKey(value))} aria-description={hint} disabled={!pick && !targetAccess(mode, value).ready} onChange={() => setTarget(value)} />
            <Icon aria-hidden="true" /><span>{t(value === 'region' ? 'panel-region' : value === 'display' ? 'web-source-screen' : 'web-source-window')}</span>
            <Check className="choice-check" aria-hidden="true" />
          </label>;
        })}
      </div>
    </fieldset>
    {target === 'window' && list &&
      <WindowOptions client={client} session={session} selected={pinned} showWindow={showWindow} change={value => session.change('window', value)} />}
    {target === 'window' && system && windowAccess.ready && !pinned && <p className="session-hint">{t('web-window-system')}</p>}
    {pinned && !list && <button className="tool-button session-link" type="button" onClick={() => session.change('window', undefined)}>
      {t('web-window-clear')}
    </button>}
    {kind === 'video' && <div className="session-row quality-row" role="radiogroup" aria-label={t('web-recording-quality')}>
      <span>{t('settings-quality')}</span>
      <div className="quality-options">{(['low', 'balanced', 'high', 'ultra'] as const).map((value) =>
        <label className="quality-option" key={value} title={t(qualityKeys[value])}>
          <input type="radio" name={`${group}-quality`} aria-label={t(qualityKeys[value])} checked={quality === value} value={value} onChange={() => session.change('quality', value)} />
          <span>{t(value === 'balanced' ? 'web-quality-balanced' : value === 'ultra' ? 'web-quality-ultra' : qualityKeys[value])}</span>
        </label>)}
      </div>
    </div>}
    <SessionOptions session={session} openDelivery={() => { close(); openDelivery(); }} />
  </>}>
    <SourceIcon aria-hidden="true" /><bdi className="capture-source-label" data-window={target === 'window' && kind === 'video'}>{title ?? shortSource}</bdi>
    {session.windows.length > 0 && <span className="source-count" aria-hidden="true">{session.windows.length+1}</span>}
    {session.modified && !pinned && <span className="session-dot" aria-hidden="true" />}
  </Popover>;
}
