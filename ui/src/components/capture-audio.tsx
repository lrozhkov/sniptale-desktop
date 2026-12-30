import { Mic, MicOff, RefreshCw, Volume2, VolumeX } from 'lucide-react';
import { useEffect, useEffectEvent, useId, useRef, useState } from 'react';
import type { CaptureClient, Microphone, PanelInputs } from '../client/types';
import { useText } from '../localization/context';
import type { useCaptureSession } from './capture-session';
import { Popover } from './menu';

type Session = ReturnType<typeof useCaptureSession>;
type Source = 'microphone' | 'system';
type Options = { client:CaptureClient; session:Session; disabled:boolean; ready?:boolean; compact:boolean };

function Microphones({ inputs, selected, change }:{
  inputs:PanelInputs; selected:Microphone; change:(mic:Microphone) => void;
}) {
  const {t} = useText();
  const group = useId();
  if (!inputs.microphones.length) return <p role="status">{t('web-no-microphones')}</p>;
  const selectedKey = selected === 'default' ? null : selected.device.join();
  const missing = selectedKey && !inputs.microphones.some(item => item.key.join() === selectedKey);
  const preferred = inputs.microphones.find(item => item.default);
  return <div className="audio-devices" role="radiogroup" aria-label={t('settings-microphone')}>
    <label>
      <input type="radio" name={group} disabled={!preferred} checked={selected === 'default'} onChange={() => change('default')} />
      <span>{t('settings-device-default')}<small>{preferred ? <bdi>{preferred.label}</bdi> : t('settings-device-missing')}</small></span>
    </label>
    {missing && <p role="status">{t('settings-device-missing')}</p>}
    {inputs.microphones.map((item, index) => <label key={item.key.join()}>
      <input type="radio" name={group} checked={item.key.join() === selectedKey}
        onChange={() => change({device:item.key})} />
      <bdi>{item.label.trim() || t('settings-microphone') + ' ' + (index + 1)}</bdi>
    </label>)}
  </div>;
}

function InputOptions({client, session, source}:Pick<Options,'session'|'client'> & {source:Source}) {
  const {t} = useText();
  const [revision, refresh] = useState(0);
  const [inputs, show] = useState<PanelInputs | null>();
  useEffect(() => {
    let active = true;
    async function read() {
      await client.command({command:'inputs'});
      const next = await client.snapshot();
      if (active) show(next.setup?.inputs ?? null);
    }
    read().catch(() => { if (active) show(null); });
    return () => { active = false; };
  }, [client, revision]);
  const mic = source === 'microphone';
  const saved = mic ? session.microphoneLevel : session.systemLevel;
  const [preview, setPreview] = useState<number | null>(null);
  const drag = useRef<{id:number; input:HTMLInputElement} | null>(null);
  const level = preview ?? saved;
  function apply(value:number) {
    setPreview(null);
    if (value === saved) return;
    if (mic) session.change('microphoneLevel', value);
    else session.change('systemLevel', value);
  }
  // Capturing the pointer on the input interrupts native range dragging in WebKit.
  // Observe the release at the window so a drag can finish outside the track.
  const finish = useEffectEvent((event:PointerEvent | FocusEvent) => {
    const active = drag.current;
    if (!active || ('pointerId' in event && active.id !== event.pointerId)) return;
    drag.current = null;
    if (event.type === 'pointerup') apply(active.input.valueAsNumber);
    else setPreview(null);
  });
  useEffect(() => {
    const stop = (event:PointerEvent | FocusEvent) => finish(event);
    window.addEventListener('pointerup', stop, true);
    window.addEventListener('pointercancel', stop, true);
    window.addEventListener('blur', stop);
    return () => {
      window.removeEventListener('pointerup', stop, true);
      window.removeEventListener('pointercancel', stop, true);
      window.removeEventListener('blur', stop);
    };
  }, []);
  return <div className="session-audio">
    <div className="audio-heading">
      <strong>{t(mic ? 'settings-microphone' : 'settings-audio-system')}</strong>
      <button type="button" className="tool-button" title={t('settings-refresh-devices')} aria-label={t('settings-refresh-devices')}
        aria-disabled={inputs === undefined} onClick={() => {
          if (inputs !== undefined) { show(undefined); refresh(value => value + 1); }
        }}><RefreshCw aria-hidden="true" /></button>
    </div>
    <label className="audio-level">
      {t('web-capture-level')}
      <input type="range" min="1" max="100" step="1" value={level} aria-label={t('web-capture-level')}
        aria-valuetext={level + '%'}
        onPointerDown={event => {
          if (event.button !== 0 || !event.isPrimary) return;
          drag.current = {id:event.pointerId, input:event.currentTarget};
          setPreview(saved);
        }}
        onChange={event => {
          const value = event.currentTarget.valueAsNumber;
          if (drag.current) setPreview(value);
          else apply(value);
        }} />
      <span>{level}%</span>
    </label>
    {inputs === undefined ? <p role="status">{t('web-device-loading')}</p> : !inputs ?
      <p role="alert">{t('feedback-audio-unavailable')}</p> : mic ?
      <Microphones inputs={inputs} selected={session.microphone} change={value => session.change('microphone',value)} /> :
      <p>{t(inputs.system ? 'web-system-output' : 'feedback-audio-unavailable')}</p>}
    <small className="session-hint">{t('web-session-hint')}</small>
  </div>;
}

export function CaptureAudio({client, session, disabled, ready, compact}:Options) {
  const {t} = useText();
  const mic = session.audio === 'microphone' || session.audio === 'mixed';
  const system = session.audio === 'system' || session.audio === 'mixed';
  function toggle(source:Source) {
    const nextMic = source === 'microphone' ? !mic : mic;
    const nextSystem = source === 'system' ? !system : system;
    session.change('audio', nextMic ? nextSystem ? 'mixed' : 'microphone' : nextSystem ? 'system' : 'silent');
  }
  return <>{(['system', 'microphone'] as const).map(source => {
    const on = source === 'microphone' ? mic : system;
    const Icon = source === 'microphone' ? on ? Mic : MicOff : on ? Volume2 : VolumeX;
    const label = t(source === 'microphone' ? 'settings-microphone' : 'settings-audio-system');
    const menu = t(source === 'microphone' ? 'web-input-microphone' : 'web-input-system');
    return <div className="audio-source" key={source} data-compact={compact} data-enabled={on}>
      {!compact && <button type="button" data-toolbar-item="true" className="tool-button audio-toggle" title={label}
        aria-pressed={on} aria-label={label} disabled={disabled} onClick={() => toggle(source)}>
        <Icon aria-hidden="true" />
      </button>}
      <Popover label={menu} audio={source} disabled={disabled} ready={ready} chevron={!compact}
        content={() => <>
          {compact && <label className="session-row compact-enable">{label}
            <input type="checkbox" checked={on} onChange={() => toggle(source)} />
          </label>}
          <InputOptions client={client} session={session} source={source} />
        </>}>{compact && <Icon aria-hidden="true" />}</Popover>
    </div>;
  })}</>;
}
