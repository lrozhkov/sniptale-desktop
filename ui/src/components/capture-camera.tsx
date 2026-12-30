import { RefreshCw, VideoOff, Webcam } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import type { CameraChoice, CameraFormat, CameraSource, CaptureClient } from '../client/types';
import { useText } from '../localization/context';
import type { useCaptureSession } from './capture-session';
import { Popover } from './menu';

type Session = ReturnType<typeof useCaptureSession>;
type Props = { client:CaptureClient; session:Session; disabled:boolean; ready?:boolean; compact:boolean };
const identity = (item:CameraSource | CameraChoice) => item.key.join();
const modeName = (mode:CameraFormat) => `${mode.width} × ${mode.height} · ${mode.fps}`;

function CameraSettings({item, selected, apply, inspect, busy}:{
  item:CameraChoice; selected:CameraSource; apply:(value:CameraSource) => void; inspect:() => void; busy:boolean;
}) {
  const {t} = useText();
  const formats = item.formats ?? [];
  const mode = selected.mode && modeName(selected.mode);
  return <div className="camera-settings">
    <div className="window-picker">
      <select aria-label={t('web-camera-mode')} dir="ltr" value={mode ?? ''} disabled={busy || (!mode && !formats.length)}
        onChange={event => {
          const value = formats.find(entry => modeName(entry) === event.target.value);
          const camera:CameraSource = {kind:'camera',key:item.key,preview:selected.preview};
          if (value) camera.mode = value;
          apply(camera);
        }}>
        <option value="">{t('web-camera-auto')}</option>
        {mode && !formats.some(entry => modeName(entry) === mode) && <option value={mode} disabled>{mode}</option>}
        {formats.map(entry => <option key={modeName(entry)} value={modeName(entry)}>{modeName(entry)} {t('web-camera-fps')}</option>)}
      </select>
      <button type="button" className="tool-button session-link" title={t('web-camera-check-hint')} disabled={busy}
        onClick={inspect}>{t(busy ? 'web-camera-loading' : 'web-camera-check')}</button>
    </div>
    <small>{t('web-camera-check-hint')}</small>
    <label className="session-row">{t('web-camera-preview')}
      <input type="checkbox" checked={selected.preview} onChange={() => apply({...selected,preview:!selected.preview})} />
    </label>
  </div>;
}

function CameraMenu({session, busy, choices, refresh, failed}:{
  session:Session; busy:boolean; choices?:CameraChoice[]; refresh:(key?:number[]) => void; failed:boolean;
}) {
  const {t} = useText();
  const [detail, focus] = useState('');
  const active = session.cameras;
  const selection = active.find(entry => identity(entry) === detail) ?? active[0];
  const missing = busy && !choices ? [] :
    active.filter(source => !choices?.some(item => identity(item) === identity(source)));
  const list = [...(choices ?? []), ...missing.map(source => ({key:source.key,label:t('web-camera-device-missing'),formats:null}))];
  const current = selection && choices?.find(item => identity(item) === identity(selection));
  function apply(next:CameraSource) {
    session.setCameras(active.map(source => source === selection ? next :
      next.preview && source.preview ? {...source,preview:false} : source));
  }
  return <div className="session-audio">
    <div className="audio-heading">
      <strong>{t('web-camera')}</strong>
      <button type="button" className="tool-button" aria-label={t('web-camera-refresh')} title={t('web-camera-refresh')}
        aria-disabled={busy} onClick={() => { if (!busy) refresh(); }}><RefreshCw className={busy ? 'spinner' : undefined} aria-hidden="true" /></button>
    </div>
    {failed ? <p role="alert">{t('web-command-camera-unavailable')}</p> : !choices?.length &&
      <p role="status">{t(busy ? 'web-camera-loading' : 'web-camera-missing')}</p>}
    <div className="audio-devices camera-list">
      {list.map((item,index) => {
        const id = identity(item);
        const enabled = active.some(entry => identity(entry) === id);
        const name = item.label.trim() || t('web-camera') + ' ' + (index + 1);
        return <div key={id} data-active={current === item}>
          <label>
            <input type="checkbox" disabled={!enabled && session.count >= 3} checked={enabled} onChange={() => {
              if (enabled) session.setCameras(active.filter(entry => identity(entry) !== id));
              else {
                session.setCameras([...active,{kind:'camera',key:item.key,preview:false}]);
                focus(id);
              }
            }} />
            <bdi>{name}</bdi>
          </label>
          {enabled && active.length > 1 && choices?.includes(item) && <button type="button" className="tool-button session-link"
            aria-label={t('web-camera-mode') + ' ' + name} aria-pressed={current === item} onClick={() => focus(id)}>
            {t('web-camera-mode')}</button>}
        </div>;
      })}
    </div>
    {session.count === 3 && <p role="status">{t('web-set-limit')}</p>}
    {current && selection && <CameraSettings item={current} selected={selection} apply={apply}
      inspect={() => refresh(current.key)} busy={busy} />}
    <small className="session-hint">{t('web-camera-hint')}</small>
  </div>;
}

export function CaptureCamera({client, session, disabled, ready, compact}:Props) {
  const {t} = useText();
  const open = useRef<() => void>(null);
  const [choices, show] = useState<CameraChoice[]>();
  const [failed, fail] = useState(false);
  const [busy, checking] = useState(true);
  const [request, refresh] = useState<{key?:number[]}>({});
  useEffect(() => {
    let live = true;
    checking(true);
    fail(false);
    async function read() {
      await client.command(request.key ? {command:'formats', key:request.key} : {command:'cameras'});
      const next = await client.snapshot();
      if (live) show(next.setup?.cameras ?? []);
    }
    void read().catch(() => { if (live) fail(true); }).finally(() => { if (live) checking(false); });
    return () => { live = false; };
  },[client,request]);
  const on = session.cameras.length > 0;
  const Icon = on ? Webcam : VideoOff;
  function toggle() {
    if (on) { session.disableCameras(); return; }
    const last = session.previousCameras;
    if (!busy && !failed && choices && session.count < 3) {
      if (last.length && last.length + session.count <= 3 &&
        last.every(source => choices.some(item => identity(item) === identity(source)))) {
        session.setCameras(last);
        return;
      }
      if (!last.length && choices.length === 1) {
        session.setCameras([{kind:'camera', key:choices[0].key, preview:false}]);
        return;
      }
    }
    open.current?.();
  }
  return <div className="audio-source" data-compact={compact} data-enabled={on}>
    {!compact && <button type="button" data-toolbar-item="true" className="tool-button audio-toggle"
      title={t('web-camera')} aria-pressed={on} aria-label={t('web-camera')} disabled={disabled} onClick={toggle}>
      <Icon aria-hidden="true" />
      {session.cameras.length > 1 && <span className="source-count">{session.cameras.length}</span>}
    </button>}
    <Popover label={t('web-camera-options')} audio="camera" disabled={disabled} ready={ready} openRef={open}
      chevron={!compact} content={() => <CameraMenu session={session} choices={choices}
        busy={busy} failed={failed} refresh={key => refresh({key})} />}>
      {compact && <Icon aria-hidden="true" />}
    </Popover>
  </div>;
}
