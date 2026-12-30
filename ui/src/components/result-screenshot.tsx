import { Check, ChevronLeft, ChevronRight, Clipboard, ExternalLink, FolderDown, Image, Images, Library, Maximize2, Minimize2 } from 'lucide-react';
import { useEffect, useState } from 'react';
import { useKeyboard } from '../client/shortcuts';
import { useText } from '../localization/context';
import type { ResultClient, ResultSnapshot } from '../client/results';
import { Chevron } from './chevron';

type Screenshot = ResultSnapshot['screenshots'][number];

function Preview({id, client, expanded, expand}: {
  id:string; client:ResultClient; expanded:boolean; expand:() => void;
}) {
  const {t} = useText();
  const [image, setImage] = useState<string | null>(null);
  const [ready, setReady] = useState(false);
  const [attempt, setAttempt] = useState(0);
  useEffect(() => {
    let disposed = false;
    let frame: number | undefined;
    const reader = new FileReader();
    reader.addEventListener('load', () => {
      if (!disposed) setImage(typeof reader.result === 'string' ? reader.result : '');
    });
    reader.addEventListener('error', () => { if (!disposed) setImage(''); });
    function read() {
      client.preview(id).then(bytes => {
        if (!disposed) reader.readAsDataURL(new Blob([bytes], {type:'image/png'}));
      }).catch((error: unknown) => {
        if (disposed) return;
        // A simultaneous snapshot can briefly own the result reader. Retry
        // only that refusal, once, and only for this still-mounted image.
        if (error === 'busy' && frame === undefined) frame = requestAnimationFrame(read);
        else setImage('');
      });
    }
    read();
    return () => {
      disposed = true;
      if (frame !== undefined) cancelAnimationFrame(frame);
      if (reader.readyState === FileReader.LOADING) reader.abort();
    };
  }, [client, id, attempt]);
  function retry() {
    setImage(null);
    setReady(false);
    setAttempt(value => value + 1);
  }
  const failed = image === '';
  const label = failed ? 'web-retry' : expanded ? 'web-result-compact' : 'web-result-expand';
  const ExpandIcon = expanded ? Minimize2 : Maximize2;
  return <button type="button" className="capture-result-preview" aria-label={t(label)}
    aria-description={failed ? t('web-result-no-preview') : undefined}
    aria-busy={!ready && !failed} aria-disabled={!ready && !failed} onClick={failed ? retry : ready ? expand : undefined}>
    {image && <img alt={t('web-result-image')} src={image} hidden={!ready}
      onLoad={() => setReady(true)} onError={() => { setReady(false); setImage(''); }} />}
    {!ready && <span className="capture-result-placeholder"><Image aria-hidden="true" />
      <span>{t(failed ? 'web-result-no-preview' : 'web-result-loading')}</span>
      {failed && <strong>{t('web-retry')}</strong>}
    </span>}
    {ready && <span className="capture-result-zoom" aria-hidden="true"><ExpandIcon /></span>}
  </button>;
}

function Recipient({targets, result, profile, disabled, choose, send, batch, sendAll}: {
  targets:ResultSnapshot['targets']; result:Screenshot; profile:string; disabled:boolean;
  choose:(id:string) => void; send:(openEditor:boolean) => void;
  batch?:number; sendAll:() => void;
}) {
  const {t} = useText();
  const destination = result.destination;
  const bound = destination?.targetId;
  const selected = targets.find((item) => item.id === (bound ?? profile));
  if (!targets.length || (bound && !selected)) return <div className="capture-result-browser-missing">
    <strong>{t('web-result-browser-missing')}</strong>
    {!bound && <span>{t('web-result-connect')}</span>}
  </div>;
  const unavailable = disabled || !selected || result.saving;
  return <div className="capture-result-browser-group">
    <label className="capture-result-profile">
      <select className="capture-result-target" aria-label={t('web-dialog-export-profile')}
        title={selected?.label ?? t('web-result-choose-profile')} disabled={!!bound || result.saving || disabled}
        value={selected?.id ?? ''} onChange={(event) => choose(event.target.value)}>
        <option value="" disabled>{t('web-result-choose-profile')}</option>
        {targets.map((item) => <option key={item.id} value={item.id}>{item.label}</option>)}
      </select>
      <Chevron expanded={false} />
    </label>
    <div className="capture-result-library">
      <button type="button" className="tool-button" disabled={unavailable || !!destination?.openEditor} onClick={() => send(false)}>
        <Library /><span>{t('web-result-library')}</span>
      </button>
      <button type="button" className="tool-button" aria-label={t('web-result-editor')} disabled={unavailable || destination?.openEditor === false}
        title={t('web-result-and-edit')} aria-description={t('web-result-and-edit')} onClick={() => send(true)}>
        <ExternalLink />
      </button>
    </div>
    {batch && !destination && !result.saving && <button type="button" className="tool-button result-batch" disabled={unavailable} onClick={sendAll}>
      <Images /><span>{t('web-result-send-all', {count:batch})}</span>
    </button>}
  </div>;
}

export function ResultScreenshot({client, snapshot, result, index, profile, copied, pending, disabled, expanded, expand, select, choose, copy, save, send, sendAll}: {
  client:ResultClient; snapshot:ResultSnapshot; result:Screenshot; index:number; profile:string; copied:boolean;
  pending:boolean; disabled:boolean; expanded:boolean; expand:() => void; select:(index:number) => void;
  choose:(id:string) => void; copy:() => void; save:() => void; sendAll:() => void; send:(openEditor:boolean) => void;
}) {
  const keyboard = useKeyboard();
  const {t, locale} = useText();
  const position = new Intl.NumberFormat(locale);
  const rtl = document.documentElement.dir === 'rtl';
  const PreviousIcon = rtl ? ChevronRight : ChevronLeft;
  const NextIcon = rtl ? ChevronLeft : ChevronRight;
  const total = snapshot.screenshots.length;
  const dimensions = `PNG · ${position.format(result.width)} × ${position.format(result.height)}`;
  return <div className="capture-result-body">
    <div className="capture-result-media">
      <Preview key={result.id} client={client} id={result.id} expanded={expanded} expand={expand} />
      <div className="capture-result-caption">
        <span className="capture-result-meta" dir="ltr" title={dimensions}>{dimensions}</span>
        {total > 1 && <div className="capture-result-pagination">
          <button type="button" className="tool-button" aria-label={t('web-result-previous')} disabled={disabled || !index} onClick={() => select(index - 1)}><PreviousIcon /></button>
          <span>{t('web-result-count', {current:index + 1, total})}</span>
          <button type="button" className="tool-button" aria-label={t('web-result-next')} disabled={disabled || index === total - 1} onClick={() => select(index + 1)}><NextIcon /></button>
        </div>}
      </div>
    </div>
    <div className="capture-result-actions" aria-busy={pending}>
      <button type="button" className="primary-button capture-result-copy" aria-label={t('web-result-copy')} aria-keyshortcuts={keyboard.copy.aria} disabled={disabled} onClick={copy}>
        {copied ? <Check /> : <Clipboard />}
        <span role="status">{t(copied ? 'web-result-copied' : 'web-result-copy')}</span>
        {!copied && <kbd aria-hidden="true" dir="ltr">{keyboard.copy.label}</kbd>}
      </button>
      <button type="button" className="tool-button capture-result-save" aria-keyshortcuts={keyboard.save.aria} disabled={disabled || !!result.destination} onClick={save}>
        <FolderDown /><span>{t('web-result-save')}</span><kbd aria-hidden="true" dir="ltr">{keyboard.save.label}</kbd>
      </button>
      <Recipient targets={snapshot.targets} result={result} profile={profile} disabled={disabled} choose={choose} send={send}
        batch={snapshot.unavailable ? undefined : snapshot.batch?.count} sendAll={sendAll} />
    </div>
  </div>;
}
