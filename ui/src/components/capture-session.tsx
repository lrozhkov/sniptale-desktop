import { ArrowUpRight, ChevronDown, RotateCcw, SlidersHorizontal } from 'lucide-react';
import { useId, useState } from 'react';
import type { CameraSource, SelectedWindow, AdditionalSource, CaptureKind, CaptureOptions, CaptureQuality, CaptureSetup, CaptureTarget, ScreenshotSession, ToolbarOverrides, VideoSession } from '../client/types';
import { useText } from '../localization/context';

type Draft = Pick<VideoSession, 'audio'|'microphone'|'microphoneLevel'|'systemLevel'|'window'> & Partial<Pick<CaptureSetup, 'fps' | 'videoCursor' | 'screenshotCursor' | 'collectPointerEvents'>> & {
  quality?: CaptureQuality; duration?: string; delivery?: ScreenshotSession['delivery'];
};

const frameRates = {fps24:24, fps30:30, fps60:60} as const;

function assign<T extends object, K extends keyof T>(draft:T, key:K, value:T[K]) {
  if (value === undefined) delete draft[key];
  else draft[key] = value;
}

/** Only an incomplete duration belongs to the window. Valid choices belong to the resident. */
export function useCaptureSession(kind:CaptureKind, setup: CaptureSetup | null, defaultQuality:CaptureQuality,
  overrides:ToolbarOverrides, configure:(next:ToolbarOverrides) => void) {
  const [invalidDuration, setInvalidDuration] = useState<string | null>(null);
  const [durationDefault, setDurationDefault] = useState(setup?.maxDurationSeconds);
  if (setup && durationDefault !== setup.maxDurationSeconds) {
    setDurationDefault(setup.maxDurationSeconds);
    setInvalidDuration(null);
  }
  const {video:values, screenshotCursor, screenshotDelivery} = overrides;
  const quality = overrides.quality ?? defaultQuality;
  const video = kind === 'video';
  const delivery: 'ask' | 'profile' | 'local' = setup?.ask ? 'ask' : setup?.targetLabel ? 'profile' : 'local';
  const defaults = {...setup, window:undefined, microphoneLevel:100, systemLevel:100, quality:defaultQuality, duration:String(setup?.maxDurationSeconds), delivery};
  function change(...[key, value]:{[K in keyof Draft]-?:[K, Draft[K]]}[keyof Draft]) {
    const next = {...overrides, video:{...values}};
    const keep = key === 'microphone' && value && value !== 'default' && setup?.microphone && setup.microphone !== 'default'
      ? value.device.join() !== setup.microphone.device.join() : value !== defaults[key];
    switch (key) {
      case 'quality': assign(next, key, keep ? value : undefined); break;
      case 'window': {
        assign(next.video, key, value);
        const remaining = values.additional?.filter(source => source.kind === 'camera' ||
          (value && source.selection.key.join() !== value.key.join()));
        assign(next.video, 'additional', remaining?.length ? remaining : undefined);
        break;
      }
      case 'screenshotCursor': assign(next, key, keep ? value : undefined); break;
      case 'videoCursor': assign(next.video, 'cursor', keep ? value : undefined); break;
      case 'duration': assign(next.video, 'maxDurationSeconds', keep ? Number(value) : undefined); break;
      case 'fps': assign(next.video, key, keep && value ? `fps${value}` : undefined); break;
      case 'microphone': assign(next.video, key, keep ? value : undefined); break;
      case 'systemLevel':
      case 'microphoneLevel': assign(next.video, key, keep ? value : undefined); break;
      case 'audio': assign(next.video, key, keep ? value : undefined); break;
      case 'collectPointerEvents': assign(next.video, key, keep ? value : undefined); break;
      case 'delivery':
        if (video) assign(next.video, key, keep ? value : undefined);
        else assign(next, 'screenshotDelivery', keep ? value : undefined);
        break;
    }
    configure(next);
  }
  function changeDuration(value:string) {
    const seconds = Number(value);
    if (!Number.isInteger(seconds) || seconds < 1 || seconds > 43_200) {
      setInvalidDuration(value);
      return;
    }
    setInvalidDuration(null);
    change('duration', String(seconds));
  }
  function options(target:CaptureTarget): CaptureOptions {
    if (kind === 'screenshot') return {kind, target, session:{cursor:screenshotCursor, delivery:screenshotDelivery}};
    return {kind, target, quality, session:values};
  }
  const additional = video ? values.additional ?? [] : [];
  const cameras = additional.filter(entry => entry.kind === 'camera');
  const windows = additional.flatMap(entry => entry.kind === 'window' ? [entry.selection] : []);
  function sources(activeWindows:SelectedWindow[], activeCameras:CameraSource[]) {
    const next = {...overrides, video:{...values}};
    const list:AdditionalSource[] = [...activeWindows.map(selection => ({kind:'window' as const,selection})), ...activeCameras];
    if (list.length > 3) return;
    assign(next.video, 'additional', list.length ? list : undefined);
    configure(next);
  }
  const [previousCameras, remember] = useState<CameraSource[]>([]);
  function reset() {
    if (video) {
      remember([]);
      setInvalidDuration(null);
      const next = {...overrides, video:{}};
      delete next.quality;
      configure(next);
    } else {
      configure({video:values, ...(overrides.quality && {quality:overrides.quality})});
    }
  }
  return {
    window:video ? values.window : undefined, windows, cameras, count:additional.length,
    setWindows:(entries:SelectedWindow[]) => sources(entries,cameras),
    previousCameras,
    disableCameras:() => { remember(cameras); sources(windows,[]); },
    setCameras:(entries:CameraSource[]) => { remember(entries); sources(windows,entries); },
    change, changeDuration, options, quality, invalid:video && invalidDuration !== null, video, reset,
    modified:video ? invalidDuration !== null || !!overrides.quality || Object.keys(values).length > 0 :
      screenshotCursor !== undefined || screenshotDelivery !== undefined,
    microphone:values.microphone ?? setup?.microphone ?? 'default',
    microphoneLevel:values.microphoneLevel ?? 100, systemLevel:values.systemLevel ?? 100,
    setup, audio:values.audio ?? setup?.audio, fps:values.fps ? frameRates[values.fps] : setup?.fps,
    duration:invalidDuration ?? String(values.maxDurationSeconds ?? setup?.maxDurationSeconds),
    cursor:video ? values.cursor ?? setup?.videoCursor : screenshotCursor ?? setup?.screenshotCursor,
    collect:values.collectPointerEvents ?? setup?.collectPointerEvents, delivery:(video ? values.delivery : screenshotDelivery) ?? delivery,
  } as const;
}
type Session = ReturnType<typeof useCaptureSession>;

function ChoiceRow<T extends string | number>({ label, value, items, select }: {
  label:string; value:T | undefined; items:readonly {id:T; name:string; short?:string}[]; select:(id:T) => void;
}) {
  const group = useId();
  return <div className="session-choices" role="radiogroup" aria-label={label}>
    {items.map((item) => <label key={item.id} className="quality-option" title={item.name}>
      <input type="radio" name={group} aria-label={item.name} checked={value === item.id} onChange={() => select(item.id)} />
      {item.short ?? item.name}
    </label>)}
  </div>;
}

export function SessionOptions({ session, openDelivery }:{session:Session; openDelivery:() => void}) {
  const { t } = useText();
  const { setup, video, change } = session;
  const limitHint = useId();
  if (!setup) return null;
  const destinations = [
    {id:'local', name:t('web-session-local')},
    {id:'ask', name:t('web-session-ask')},
  ] as const;
  const target = setup.targetLabel && !setup.ask ? setup.targetLabel : null;
  const routing = <>
    <div className="session-row capture-setup-delivery">
      <span>{t('web-after-capture')}</span>
      <ChoiceRow<'local' | 'ask' | 'profile'> label={t('web-after-capture')} value={session.count && session.delivery === 'profile' ? 'local' : session.delivery}
        items={target && !session.count ? [...destinations, {id:'profile', name:t('web-session-browser')}] : destinations}
        select={(value) => change('delivery', value === 'profile' ? undefined : value)} />
    </div>
    {!session.count && target && session.delivery === 'profile' && <p className="session-destination">{t('web-capture-setup-auto-browser')} · <bdi>{target}</bdi></p>}
  </>;
  return <div className="session-options">
    {!video && <>
      {routing}
      {!target && <button className="tool-button session-link" type="button" onClick={openDelivery}>
        {t('web-setup-delivery')}<ArrowUpRight aria-hidden="true" />
      </button>}
    </>}
    {video && <div className="session-row">
      <span>{t('settings-frame-rate')}</span>
      <ChoiceRow label={t('settings-frame-rate')} value={session.fps}
        items={([24,30,60] as const).map((id) => ({id, name:t('value-fps',{value:id}), short:String(id)}))}
        select={(value) => change('fps', value)} />
    </div>}
    <details className="capture-setup-summary" data-kind={video ? 'video' : 'screenshot'}>
      <summary><SlidersHorizontal aria-hidden="true" /><span>{t('web-session-title')}</span>
        {session.modified && <span className="session-mark">{t('web-session-edited')}</span>}
        <ChevronDown aria-hidden="true" />
      </summary>
      <div className="session-details">
        {video && <>
          <label className="session-row">
            <span>{t('settings-duration')}</span>
            <input type="number" dir="ltr" min="1" max="43200" required value={session.duration}
              aria-label={t('settings-duration')} aria-invalid={session.invalid} aria-describedby={session.invalid ? limitHint : undefined}
              onChange={(event) => session.changeDuration(event.target.value)} />
            {t('web-seconds-short')}
          </label>
          {session.invalid && <p role="alert" id={limitHint}>{t('web-session-invalid-duration')}</p>}
        </>}
        <label className="session-row">
          <span>{t('web-capture-setup-cursor')}</span>
          <input type="checkbox" checked={session.cursor}
            onChange={(event) => video ? change('videoCursor', event.target.checked) : change('screenshotCursor', event.target.checked)} />
        </label>
        {video && <label className="session-row" title={t('web-pointer-highlights-detail')}>
          <span>{t('web-capture-setup-events')}</span>
          <input type="checkbox" checked={session.collect} onChange={(event) => change('collectPointerEvents', event.target.checked)} />
        </label>}
        {session.count > 0 && <p className="session-destination">{t('web-set-folder')}</p>}
        {video && routing}
        <div className="session-footer">
          <small className="session-hint">{t('web-session-hint')}</small>
          <button className="tool-button session-link" type="button" disabled={!session.modified} onClick={session.reset}>
            <RotateCcw aria-hidden="true" />{t('web-session-reset')}
          </button>
        </div>
      </div>
    </details>
  </div>;
}
