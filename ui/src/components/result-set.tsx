import { Camera, FileVideo, Library, Undo2 } from 'lucide-react';
import { useId, useState } from 'react';
import { useText } from '../localization/context';
import type { ResultSnapshot, SetAction } from '../client/results';
import { Chevron } from './chevron';

export function ResultSet({row, targets, initial, disabled, act}: {
  row:ResultSnapshot['sets'][number]; targets:ResultSnapshot['targets']; initial:string | null;
  disabled:boolean; act:(id:string, action:SetAction) => void;
}) {
  const {t, locale} = useText();
  const [profile, choose] = useState(initial ?? '');
  const [editor, edit] = useState(false);
  const title = useId();
  const summary = useId();
  const target = targets.find((entry) => entry.id === (row.targetId ?? profile));
  const when = new Intl.DateTimeFormat(locale, {dateStyle:'short', timeStyle:'short'}).format(row.createdMs);
  const count = new Intl.NumberFormat(locale);
  const send = () => {
    if (disabled || !target || !row.ready || (row.targetId && row.stage !== 'rejected')) return;
    act(row.id, {action:'send-set', targetId:target.id, openEditor:row.targetId ? row.openEditor : editor});
  };
  return <section className="result-set" aria-labelledby={title}>
    <div className="capture-recovery-meta">
      <strong id={title}>{t(row.stage === 'history' ? 'web-set-imported' : row.ready ? 'web-set-ready' : 'web-set-partial')}</strong>
      <time dateTime={new Date(row.createdMs).toISOString()}>{when}</time>
    </div>
    <div className="result-set-summary" id={summary}>
      <span><FileVideo aria-hidden="true" />{row.display ? t('web-set-display') : t('web-set-windows', {count:count.format(row.windows)})}</span>
      {row.cameras > 0 && <span><Camera aria-hidden="true" />{t('web-set-cameras', {count:count.format(row.cameras)})}</span>}
    </div>
    {row.targetId ? <>
      <p role="status">{t(row.stage === 'history' ? 'web-set-history' : !row.ready ? 'web-set-unavailable' :
        row.stage === 'rejected' ? 'web-set-declined' : 'web-set-waiting')} · <bdi>{target?.label ?? t('web-result-browser-missing')}</bdi></p>
      <div className="result-set-controls">
        <button type="button" className="tool-button" disabled={disabled} onClick={() => act(row.id, {action:'withdraw-set'})}>
          <Undo2 aria-hidden="true" />{t(row.stage === 'history' ? 'web-set-stop-history' : 'web-set-withdraw')}
        </button>
        {row.ready && row.stage === 'rejected' && target && <button type="button" className="tool-button" disabled={disabled} onClick={send}>{t('web-retry')}</button>}
      </div>
    </> : <>
      {!row.ready ? <p role="status">{t('web-set-not-ready')}</p> : targets.length === 0 ?
        <p role="status">{t('web-result-connect')}</p> :
        <div className="result-set-controls">
          <label className="capture-result-profile">
            <select className="capture-result-target" aria-label={t('web-dialog-export-profile')} disabled={disabled}
              value={target?.id ?? ''} onChange={(event) => choose(event.target.value)}>
              <option value="" disabled>{t('web-result-choose-profile')}</option>
              {targets.map((entry) => <option value={entry.id} key={entry.id}>{entry.label}</option>)}
            </select>
            <Chevron expanded={false} />
          </label>
          <label><input type="checkbox" checked={editor} disabled={disabled} onChange={(event) => edit(event.target.checked)} />
            {t('web-result-editor')}</label>
        </div>}
      <div className="result-set-controls">
        <button className="tool-button" type="button" disabled={disabled} onClick={() => act(row.id, {action:'keep-set'})}>
          {t('web-set-keep')}
        </button>
        {row.ready && targets.length > 0 && <button className="primary-button" type="button" aria-describedby={summary}
          disabled={disabled || !target} onClick={send}><Library aria-hidden="true" />{t('web-set-send')}</button>}
      </div>
    </>}
  </section>;
}
