import { Check, Pencil, Plus, RefreshCw, X } from 'lucide-react';
import { useEffect, useId, useRef, useState } from 'react';
import type { CaptureClient, RecordWindow, SelectedWindow, WindowSize } from '../client/types';
import type { useCaptureSession } from './capture-session';
import { useText } from '../localization/context';

function WindowSizes({ item, value, apply }:{item:RecordWindow; value:WindowSize; apply:(value:WindowSize) => void}) {
  const { t } = useText();
  const group = useId();
  const error = useId();
  const edit = useRef<HTMLButtonElement>(null);
  const [dimensions, setDimensions] = useState<{width:string; height:string} | null>(null);
  const custom = typeof value === 'object' && !((value.width === 1280 && value.height === 720) || (value.width === 1920 && value.height === 1080));
  const options = [
    {size:'current', label:t('web-frame-current'), name:t('web-frame-current'), disabled:false},
    {size:'maximized', label:t('web-frame-maximize'), name:t('web-frame-maximize'), disabled:!item.maximizable},
    {size:{width:1280, height:720}, label:'HD', name:'HD 1280 × 720', disabled:!item.resizable},
    {size:{width:1920, height:1080}, label:'Full HD', name:'Full HD 1920 × 1080', disabled:!item.resizable},
  ] as const;
  const current = typeof value === 'object' ? value : item;
  const sizeText = current.width + ' × ' + current.height;
  const width = Number(dimensions?.width), height = Number(dimensions?.height);
  const accepted = {
    width:Number.isInteger(width) && width > 0 && width <= 7680 && !(width % 2),
    height:Number.isInteger(height) && height > 0 && height <= 4320 && !(height % 2),
  };
  const valid = accepted.width && accepted.height;
  function close() { setDimensions(null); edit.current?.focus(); }
  return <>
    <div className="window-presets">
      <div role="radiogroup" aria-label={t('web-frame-size')} className="session-choices">
        {options.map(({size,label,name,disabled}) => <label key={name} title={name} className="quality-option">
          <input type="radio" name={group} aria-label={name} disabled={disabled}
            checked={typeof size === 'object' ? typeof value === 'object' && size.width === value.width && size.height === value.height : value === size}
            onChange={() => {setDimensions(null); apply(size);}} />{label}
        </label>)}
      </div>
      <button ref={edit} type="button" className="tool-button" title={t('web-frame-custom')} aria-label={t('web-frame-custom')}
        aria-expanded={!!dimensions} aria-pressed={custom} disabled={!item.resizable}
        onClick={() => setDimensions(dimensions ? null : {width:String(current.width),height:String(current.height)})}><Pencil aria-hidden="true" /></button>
    </div>
    {dimensions ? <form onSubmit={event => {
      event.preventDefault();
      if (valid) { apply({width,height}); close(); }
    }} onKeyDown={event => {
      if (event.key === 'Escape') {event.stopPropagation(); event.preventDefault(); close();}
    }}>
      <div className="session-row" dir="ltr">
        {(['width','height'] as const).map(field => <label key={field}>
          {field === 'width' ? null : '× '}
          <input type="number" dir="ltr" autoFocus={field === 'width'} min={2} step={2} required max={field === 'width' ? 7680 : 4320}
            aria-invalid={!accepted[field]} aria-describedby={accepted[field] ? undefined : error}
            aria-label={t(field === 'width' ? 'web-frame-width' : 'web-frame-height')} value={dimensions[field]}
            onChange={event => setDimensions({...dimensions, [field]:event.target.value})} />
        </label>)}
        <button className="tool-button" type="submit" disabled={!valid} aria-label={t('web-frame-apply')} title={t('web-frame-apply')}><Check aria-hidden="true" /></button>
        <button className="tool-button" type="button" onClick={close} aria-label={t('web-frame-cancel')} title={t('web-frame-cancel')}><X aria-hidden="true" /></button>
      </div>
      {!valid && <p role="alert" id={error}>{t('web-frame-even')}</p>}
    </form> : <p>{t('web-frame-size')} · {value === 'maximized' ? t('web-frame-maximize') : <bdi dir="ltr">{sizeText}</bdi>}
      {value !== 'current' && <> · {t('web-frame-restore')}</>}</p>}
  </>;
}

export function WindowOptions({client, session, selected, change, showWindow}:{
  session:ReturnType<typeof useCaptureSession>;
  client:CaptureClient; selected?:SelectedWindow; change:(value:SelectedWindow | undefined) => void;
  showWindow:(entry:RecordWindow | undefined) => void;
}) {
  const { t } = useText();
  const [windows, setWindows] = useState<RecordWindow[] | null>();
  const [refresh, reload] = useState(0);
  useEffect(() => {
    let closed = false;
    client.windows().then(items => { if (!closed) setWindows(items); }, () => { if (!closed) setWindows(null); });
    return () => {closed = true;};
  }, [client,refresh]);
  const [editing, setEditing] = useState('');
  const active = selected?.key.join() ?? '';
  const item = windows?.find(entry => entry.key.join() === active);
  const loading = windows === undefined;
  useEffect(() => { if (windows) showWindow(item); }, [item, windows, showWindow]);
  const extras = session.windows;
  const chosen = new Set(extras.map(entry => entry.key.join()));
  const choices = windows?.filter(entry => !chosen.has(entry.key.join())) ?? [];
  const available = choices.filter(entry => entry.key.join() !== active);
  const missing = !!selected && !item;
  const rows = 1 + choices.length + Number(missing);
  const focus = selected && editing && chosen.has(editing) ? editing : active;
  const current = extras.find(entry => entry.key.join() === focus) ?? selected;
  const view = windows?.find(entry => entry.key.join() === focus);
  function resize(size:WindowSize) {
    if (!current) return;
    if (focus === active) change({...current,size});
    else session.setWindows(extras.map(entry => entry === current ? {...entry,size} : entry));
  }
  return <div className="record-window">
    <div className="window-picker">
      {!windows ? <p role={loading ? 'status' : 'alert'}>{t(loading ? 'web-window-checking' : 'web-window-read-failed')}</p>
        : <select aria-label={t('web-record-window')} size={Math.min(4, Math.max(2, rows))} value={active} onChange={event => {
        const key = event.target.value;
        const next = choices.find(entry => entry.key.join() === key);
        if (!key || next) change(next ? {key:next.key,size:'current'} : undefined);
      }}>
        <option value="">{t('panel-window')}</option>
        {missing && <option value={active} disabled>{t('web-window-missing')}</option>}
        {choices.map(entry => <option key={entry.key.join()} value={entry.key.join()} title={entry.label} dir="auto">{entry.label}</option>)}
      </select>}
      <button className="tool-button" type="button" aria-label={t('web-window-refresh')} title={t('web-window-refresh')}
        aria-busy={loading} aria-disabled={loading} onClick={() => {if (!loading) { setWindows(undefined); reload(n => n + 1); }}}>
        <RefreshCw className={loading ? 'spinner' : undefined} aria-hidden="true" />
      </button>
    </div>
    {selected && <div className="set-choices">
      {extras.length > 0 && <div className="window-members" role="group" aria-label={t('web-window-members')}>
        {[selected,...extras].map((selection,index) => {
          const key = selection.key.join();
          const title = windows?.find(entry => entry.key.join() === key)?.label;
          const name = index === 0 ? t('web-window-primary') : title || t(loading ? 'web-window-checking' : 'web-window-missing');
          return <div key={key} data-active={focus === key}>
            <button type="button" className="window-chip" aria-pressed={focus === key} title={title}
              onClick={() => setEditing(key)}><bdi>{name}</bdi></button>
            {index > 0 && <button type="button" className="tool-button" title={t('web-window-remove')}
              aria-label={t('web-window-remove') + ' ' + name} onClick={() => {
                if (focus === key) setEditing('');
                session.setWindows(extras.filter(entry => entry !== selection));
              }}><X aria-hidden="true" /></button>}
          </div>;
        })}
      </div>}
      {current && view && <WindowSizes key={focus} value={current.size} item={view} apply={resize} />}
      {item && session.count < 3 && available.length > 0 &&
        <label className="window-add">
          <Plus aria-hidden="true" />
          <select aria-label={t('web-window-add')} value="" onChange={event => {
            const next = available.find(entry => entry.key.join() === event.target.value);
            if (!next) return;
            session.setWindows([...extras,{key:next.key,size:'current'}]);
            setEditing(next.key.join());
          }}><option value="" disabled>{t('web-window-add')}</option>
          {available.map(entry => <option key={entry.key.join()} value={entry.key.join()} dir="auto">{entry.label}</option>)}</select>
        </label>}
      {extras.length > 0 && <p>{t('web-set-folder')}</p>}
    </div>}
    {windows?.length === 0 && <p role="status">{t('web-window-empty')}</p>}
  </div>;
}
