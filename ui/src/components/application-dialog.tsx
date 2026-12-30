import { useEffect, useId, useRef, useState } from 'react';
import { AppWindow, ArrowRight, CircleAlert, FileVideo, FolderCheck, FolderOpen, Info, LogOut, MonitorUp, Puzzle, RotateCcw, ShieldQuestion, Trash2, X } from 'lucide-react';
import type { PromptClient, PromptContent, PromptView } from '../client/prompts';
import { useText } from '../localization/context';

function promptIcon(content:PromptContent) {
  switch (content.kind) {
    case 'connection': return ShieldQuestion;
    case 'destination': return content.localSaved ? FolderCheck : CircleAlert;
    case 'export-job': return FileVideo;
    case 'restore-export': return RotateCcw;
    case 'discard-recording':
    case 'discard-export': return Trash2;
    case 'quit-recording': return LogOut;
  }
}

function Details({content}:{content:PromptContent}) {
  const {t} = useText();
  if (content.kind === 'connection') return <>
    <dl className="dialog-details">
      <div><dt><Puzzle aria-hidden="true" />{t('web-dialog-extension')}</dt><dd><bdi>{content.extension}</bdi></dd></div>
      <div><dt><AppWindow aria-hidden="true" />{t('web-dialog-launcher')}</dt><dd><bdi>{content.launcher}</bdi></dd></div>
    </dl>
    <p className="dialog-hint"><Info aria-hidden="true" />{t('web-dialog-launcher-diagnostic')}</p>
  </>;
  if ('profile' in content) return <dl className="dialog-details">
    <div><dt><AppWindow aria-hidden="true" />{t('web-dialog-export-profile')}</dt><dd><bdi>{content.profile}</bdi></dd></div>
  </dl>;
  return null;
}

/** The order of the browser targets determines the native reply number. */
function Destinations({content, sending, reply}:{
  content:Extract<PromptContent, {kind:'destination'}>; sending:boolean; reply:(choice:number) => void;
}) {
  const {t} = useText();
  return <div className="dialog-destinations">
    {content.localSaved && <button type="button" className="tool-button" disabled={sending} onClick={() => reply(1)}>
      <FolderOpen aria-hidden="true" /><span>{t('web-dialog-local-folder')}</span>
    </button>}
    {content.targets.map((label, index) => <button type="button" className="tool-button" key={index} disabled={sending} onClick={() => reply(index + 2)}>
      <MonitorUp aria-hidden="true" /><bdi>{label}</bdi><ArrowRight aria-hidden="true" />
    </button>)}
  </div>;
}

/** App-owned prompts share the same tokens, focus behavior and typed client in the sandbox. */
export function ApplicationDialog({client}:{client:PromptClient}) {
  const {t} = useText();
  const [view, setView] = useState<PromptView | null>(null);
  const [failed, setFailed] = useState(false);
  const [sending, setSending] = useState(false);
  const pending = useRef(false);
  const cancel = useRef<HTMLButtonElement>(null);
  const title = useId(), body = useId();
  useEffect(() => {
    let active = true;
    client.snapshot().then((value) => { if (active) setView(value); }, () => { if (active) setFailed(true); });
    return () => { active = false; };
  }, [client]);
  useEffect(() => { if (!sending) cancel.current?.focus(); }, [view, failed, sending]);
  function dispatch(task:() => Promise<void>) {
    if (pending.current) return;
    pending.current = true;
    setSending(true);
    task().catch(() => {
      // The generation may have expired. Never offer to send a second approval.
      setView(null);
      setFailed(true);
      pending.current = false;
      setSending(false);
    });
  }
  function reply(choice:number) { if (view) dispatch(() => client.reply(view.generation, choice)); }
  function dismiss() { dispatch(() => client.dismiss()); }
  const content = view?.content;
  if (!content && !failed) return <main className="application-dialog-host" aria-busy="true" />;
  const kind = content?.kind;
  const Icon = content ? promptIcon(content) : CircleAlert;
  const destructive = kind === 'discard-recording' || kind === 'discard-export';
  const retained = content?.kind === 'destination' && !content.localSaved;
  const heading = failed ? 'web-dialog-expired' : kind === 'discard-recording' ? 'web-discard-title'
    : retained ? 'web-retained-title' : `web-dialog-${kind}-title`;
  const description = failed ? 'web-dialog-unavailable' : kind === 'discard-recording' ? 'web-discard-body'
    : content?.kind === 'destination' && !content.targets.length
      ? retained ? 'web-dialog-retained-no-browser' : 'web-dialog-saved-no-browser'
      : retained ? 'web-dialog-destination-retained' : `web-dialog-${kind}-body`;
  const action = kind === 'discard-recording' ? 'panel-discard' : kind === 'connection' ? 'web-dialog-allow'
    : kind === 'quit-recording' ? 'web-dialog-stop-exit' : `web-dialog-${kind}-action`;
  const back = failed ? 'web-result-close' : kind === 'connection' ? 'web-dialog-deny'
    : kind === 'destination' ? 'web-dialog-later' : 'settings-cancel';
  return <main className="application-dialog-host">
    <section className="application-dialog" role="dialog" aria-modal="true" aria-labelledby={title} aria-describedby={body} aria-busy={sending}
      onKeyDown={(event) => {
        if (event.key === 'Escape') { event.preventDefault(); dismiss(); }
        if (event.key === 'Tab') {
          const buttons = Array.from(event.currentTarget.querySelectorAll<HTMLButtonElement>('button:not(:disabled)'));
          const first = buttons[0], last = buttons.at(-1);
          if (event.shiftKey && document.activeElement === first) { event.preventDefault(); last?.focus(); }
          else if (!event.shiftKey && document.activeElement === last) { event.preventDefault(); first?.focus(); }
        }
      }}>
      <header className="dialog-heading">
        <Icon aria-hidden="true" data-tone={destructive ? 'danger' : retained || failed ? 'warning' : kind === 'destination' ? 'success' : 'accent'} />
        <h1 id={title}>{t(heading)}</h1>
        {!failed && <button type="button" className="tool-button close-button" aria-label={t('web-result-close')} disabled={sending} onClick={dismiss}><X /></button>}
      </header>
      <p id={body} role={failed ? 'alert' : undefined}>{t(description)}</p>
      {content && <Details content={content} />}
      {content?.kind === 'destination' && <Destinations content={content} sending={sending} reply={reply} />}
      <footer className="dialog-actions">
        <button type="button" ref={cancel} className={failed ? 'primary-button' : 'tool-button'} disabled={sending} onClick={dismiss}>{t(back)}</button>
        {content && kind !== 'destination' && <button type="button" className={destructive ? 'primary-button destructive' : 'primary-button'} disabled={sending} onClick={() => reply(1)}>{t(action)}</button>}
      </footer>
    </section>
  </main>;
}
