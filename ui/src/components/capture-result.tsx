import { CheckCircle2, CircleAlert, Clock3, Images, ListTodo } from 'lucide-react';
import { useCallback, useEffect, useEffectEvent, useRef, useState } from 'react';
import { useKeyboard } from '../client/shortcuts';
import { useText } from '../localization/context';
import type { ResultClient, ResultSnapshot, SetAction } from '../client/results';
import { ResultScreenshot } from './result-screenshot';
import { ResultRecovery } from './result-recovery';

type View = {snapshot:ResultSnapshot; id:string; profile:string; recovery:boolean; requested:string[]};
type Action = 'copy' | 'save' | 'send' | 'batch' | 'close' | 'expand' | 'recover' | 'refresh' | 'set';
const failures: Record<Action, string> = {
  batch:'web-result-batch-failed', copy:'web-result-copy-failed', save:'web-result-save-failed', send:'web-result-send-failed',
  close:'web-result-failure', expand:'web-result-failure',
  set:'web-set-choice-failed', recover:'web-recovery-refused', refresh:'web-result-read-failed',
};

function profileIn(snapshot:ResultSnapshot, profile = snapshot.defaultTarget): string {
  return profile && snapshot.targets.some((item) => item.id === profile) ? profile : '';
}

function hasPending(snapshot:ResultSnapshot) {
  return snapshot.sets.length > 0 || snapshot.pending.length > 0 || snapshot.more || snapshot.unavailable;
}

function updateView(snapshot:ResultSnapshot, previous:View | null, manual:boolean, sentId?:string):View {
  // Keep the inspected identity, including when it leaves the bounded list. Never
  // carry an unconfirmed recipient to another image or replace a missing recipient.
  const acknowledged = previous && (previous.id === sentId || previous.snapshot.screenshots.length === 0 ||
    previous.snapshot.screenshots.some(item => item.id === previous.id && item.destination)) &&
    !snapshot.more && !snapshot.unavailable && !snapshot.screenshots.some(item => item.id === previous.id);
  const id = (!acknowledged && previous?.id) || snapshot.screenshots[0]?.id || '';
  return {
    snapshot, id,
    profile: profileIn(snapshot, previous?.id && !acknowledged ? previous.profile : snapshot.defaultTarget),
    recovery: !!previous?.recovery || (!previous && snapshot.sets.length > 0) || (!id && hasPending(snapshot)),
    requested: manual ? [] : (previous?.requested ?? []).filter((id) => snapshot.pending.some((row) => row.id === id)),
  };
}

function ResultEmpty({snapshot, saved, unavailable, disabled, next}: {
  snapshot:ResultSnapshot | undefined; saved:boolean; unavailable:boolean; disabled:boolean; next:() => void;
}) {
  const {t, locale} = useText();
  const total = snapshot?.screenshots.length ?? 0;
  return <div className="capture-result-empty">
    {saved ? <CheckCircle2 className="result-saved-icon" /> : <Images />}
    <strong role="status">{t(saved ? 'web-result-saved' : unavailable ? 'web-result-title' :
      total ? 'web-result-updated' : snapshot ? 'web-result-empty' : 'web-result-loading')}</strong>
    {!unavailable && total > 0 && <>
      {!snapshot?.more && !snapshot?.unavailable ? <span>{t('web-result-remaining')} <bdi>{new Intl.NumberFormat(locale).format(total)}</bdi></span> :
        <span>{t('web-result-more')}</span>}
      <button type="button" className="tool-button" disabled={disabled} onClick={next}>{t('web-result-next')}</button>
    </>}
  </div>;
}

function ResultStatus({result, pending, failure, saved}: {
  result:ResultSnapshot['screenshots'][number] | undefined; pending:Action | null; failure:string; saved:boolean;
}) {
  const {t} = useText();
  const state = result?.rejected ? 'rejected' : result?.destination ? 'waiting' :
    pending === 'save' ? 'saving' : result?.saving ? 'save-retained' : '';
  const fallback = pending ? 'working' : result ? 'retain' : saved ? 'finished' : 'idle';
  const key = state || (!failure && (result || pending || saved) ? fallback : '');
  return <div className="capture-result-status">
    {key && !(state === 'waiting' && failure === 'web-result-batch-failed') && <span role="status" data-tone={state}>
      {state === 'rejected' ? <CircleAlert /> : state === 'waiting' && <Clock3 />}
      {t(`web-result-${key}`)}
    </span>}
    {failure && <span role="alert">{t(failure)}</span>}
  </div>;
}

export function CaptureResult({client, fixture = false, onFixtureClose}: {
  client:ResultClient; fixture?: boolean; onFixtureClose?: () => void;
}) {
  const keyboard = useKeyboard();
  const {t} = useText();
  const [view, setView] = useState<View | null>(null);
  const [expanded, setExpanded] = useState(false);
  const [pending, setPending] = useState<Action | null>(null);
  const [failure, setFailure] = useState('');
  const [loadError, setLoadError] = useState(false);
  const [receipt, setReceipt] = useState<'copy' | 'save' | null>(null);
  const revision = useRef(0);
  const active = useRef(false);
  const deferred = useRef(false);

  const refresh = useCallback(async (manual = false, sentId?:string) => {
    const version = ++revision.current;
    try {
      let snapshot:ResultSnapshot;
      do {
        deferred.current = false;
        snapshot = await client.snapshot();
        if (version !== revision.current) return;
      } while (deferred.current);
      setView((current) => updateView(snapshot, current, manual, sentId));
      setLoadError(false);
    } catch {
      if (version === revision.current) setLoadError(true);
    }
  }, [client]);

  useEffect(() => {
    let disposed = false;
    let unsubscribe: (() => void) | undefined;
    const reload = () => {
      if (disposed) return;
      if (active.current) deferred.current = true;
      else refresh().catch(() => setLoadError(true));
    };
    client.subscribe(reload).then((stop) => {
      if (disposed) stop();
      else {
        unsubscribe = stop;
        reload();
      }
    }, reload);
    return () => { disposed = true; revision.current++; unsubscribe?.(); };
  }, [client, refresh]);

  const items = view?.snapshot.screenshots ?? [];
  const index = items.findIndex((item) => item.id === view?.id);
  const result = view?.recovery ? undefined : items[index];
  const destination = result?.destination;
  const disabled = pending !== null || loadError;
  const transferring = !!view && (items.some(row => row.destination && !row.rejected) ||
    view.snapshot.sets.some(row => row.targetId && row.stage !== 'rejected') ||
    view.requested.length > 0 || view.snapshot.pending.some(row => row.targetId && !row.rejected));
  useEffect(() => {
    if (!transferring || loadError) return;
    // A slow store must not be overtaken by another timer read.
    const timer = window.setTimeout(() => { if (!active.current) refresh().catch(() => setLoadError(true)); }, 500);
    return () => window.clearTimeout(timer);
  }, [transferring, view, pending, loadError, refresh]);

  const seenResults = useRef(false);
  const dismissEmpty = useEffectEvent(() => closeWindow(true));
  useEffect(() => {
    if (!view || loadError) return;
    if (view.snapshot.screenshots.length || view.snapshot.pending.length || view.snapshot.sets.length) {
      seenResults.current = true;
    } else if (seenResults.current && !hasPending(view.snapshot) && !pending && !failure && !active.current) {
      dismissEmpty();
    }
  }, [view, loadError, pending, failure]);

  function select(index: number) {
    if (active.current || disabled || !view || !items[index]) return;
    const id = items[index].id;
    setView((current) => current && {...current, id, profile:profileIn(current.snapshot)});
    setFailure('');
    setReceipt(null);
  }
  function choose(profile:string) {
    if (active.current || disabled || !view || destination) return;
    setView((current) => current && current.id === view.id ? {...current, profile:profileIn(current.snapshot, profile)} : current);
    setFailure('');
  }
  function toggle() {
    if (active.current || disabled || !view) return;
    setView((current) => current && {...current, recovery:!view.recovery});
    setFailure('');
    setReceipt(null);
  }
  function perform(action:Action, task:() => Promise<void>) {
    runAction(action, task).catch(() => {
      active.current = false;
      setFailure(failures[action]);
      setPending(null);
    });
  }
  async function runAction(action:Action, task:() => Promise<void>) {
    if (active.current || pending) return;
    active.current = true;
    // Prevent any earlier snapshot from replacing the result during a command.
    revision.current++;
    setPending(action);
    setFailure('');
    setReceipt(null);
    let sentId:string | undefined;
    try {
      await task();
      if (action === 'send' || action === 'batch') sentId = result?.id;
      if (action === 'copy' || action === 'save') setReceipt(action);
      if (action === 'expand') setExpanded(!expanded);
    } catch {
      setFailure(failures[action]);
    } finally {
      if (deferred.current || action === 'save' || action === 'send' || action === 'batch' || action === 'copy' || action === 'set') await refresh(false, sentId);
      active.current = false;
      setPending(null);
    }
  }
  function copy() {
    if (result && !disabled) perform('copy', () => client.copy(result.id));
  }
  function save() {
    if (result && !destination && !disabled) perform('save', () => client.action(result.id, {action:'save'}));
  }
  function send(openEditor:boolean) {
    if (!view || !result || disabled || result.saving || (destination && destination.openEditor !== openEditor)) return;
    const targetId = destination?.targetId ?? view.profile;
    if (!targetId || !view.snapshot.targets.some((item) => item.id === targetId)) return;
    perform('send', () => client.action(result.id, {action:'browser', openEditor, targetId}));
  }
  function sendAll() {
    const batch = view?.snapshot.batch;
    if (!view || !batch || !result || result.saving || destination || disabled || view.snapshot.unavailable) return;
    const targetId = profileIn(view.snapshot, view.profile);
    if (targetId) perform('batch', () => client.action(batch.token, {action:'send-all', targetId}));
  }
  function closeWindow(ifEmpty:boolean) {
    perform('close', async () => {
      const outcome = await client.close(ifEmpty);
      if (outcome === 'closed') {
        seenResults.current = false;
        onFixtureClose?.();
      } else if (outcome === 'refresh') {
        await refresh();
      } else {
        // Keep the empty check armed. Yield while another snapshot owns the store.
        await new Promise(resolve => window.setTimeout(resolve, 250));
      }
    });
  }
  function close() { closeWindow(false); }
  function expand() { perform('expand', () => client.expand(!expanded)); }
  function recording(id:string, action:SetAction) {
    if (!view?.recovery || disabled || !view.snapshot.sets.some((row) => row.id === id)) return;
    perform('set', () => client.action(id, action));
  }
  function recover(job:ResultSnapshot['pending'][number]) {
    if (!view?.recovery || !job.canRecover || disabled || view.requested.includes(job.id) || !view.snapshot.pending.includes(job)) return;
    perform('recover', async () => {
      await client.action(job.id, {action:'recover'});
      // The command only enqueues work. Keep the row until Rust reports a change.
      setView((current) => current && {...current, requested:[...current.requested, job.id]});
    });
  }
  function reload() { perform('refresh', () => refresh(true)); }

  const shortcut = useEffectEvent((event:KeyboardEvent) => {
    const editing = event.target instanceof HTMLElement &&
      (event.target.isContentEditable || !!event.target.closest('input,textarea,select,[role="textbox"]'));
    const action = keyboard.resultAction(event, editing);
    if (!action) return;
    event.preventDefault();
    if (!event.repeat) ({close, copy, save})[action]();
  });
  useEffect(() => {
    const handle = (event:KeyboardEvent) => shortcut(event);
    window.addEventListener('keydown', handle);
    return () => window.removeEventListener('keydown', handle);
  }, []);

  const toggleLabel = t(view?.recovery ? 'web-recovery-review' : 'web-recovery-title');
  const error = loadError ? 'web-result-read-failed' : failure;
  return <main className="capture-result-window" data-expanded={expanded}>
    <h1 className="visually-hidden">{t('web-result-title')}</h1>
    {fixture && <small className="capture-result-fixture">{t('web-sandbox-note')}</small>}
    {view?.recovery ? <ResultRecovery snapshot={view.snapshot} disabled={disabled} requested={view.requested} refresh={reload} recover={recover} recording={recording} /> :
      result && view ? <ResultScreenshot client={client} result={result} index={index} snapshot={view.snapshot}
      profile={view.profile} copied={receipt === 'copy'} pending={!!pending} disabled={disabled} expanded={expanded}
      expand={expand} choose={choose} select={select} copy={copy} save={save} send={send} sendAll={sendAll} /> :
      <ResultEmpty snapshot={view?.snapshot} saved={receipt === 'save'} unavailable={loadError} disabled={disabled} next={() => select(0)} />}
    <footer className="capture-result-footer">
      {view?.recovery && view.requested.length > 0 && !error && !pending ?
        <span className="capture-result-status">{t('web-recovery-check')}</span> :
        <ResultStatus result={loadError ? undefined : result} pending={pending}
          saved={receipt === 'save' && items.length === 0 && !!view && !hasPending(view.snapshot)} failure={error} />}
      <div className="capture-result-footer-actions">
        {loadError && <button type="button" className="tool-button capture-result-retry" disabled={!!pending} onClick={reload}>{t('web-retry')}</button>}
        {view && (view.recovery ? items.length > 0 : hasPending(view.snapshot)) &&
          <button type="button" className="tool-button capture-recovery-toggle" disabled={disabled} onClick={toggle}
            aria-label={toggleLabel} title={toggleLabel}>
            {view.recovery ? <Images aria-hidden="true" /> : <ListTodo aria-hidden="true" />}
            {view.recovery ? toggleLabel : (view.snapshot.more || view.snapshot.unavailable) ?
              <CircleAlert aria-hidden="true" /> : <bdi>{view.snapshot.pending.length + view.snapshot.sets.length}</bdi>}
          </button>}
        <button type="button" className="tool-button capture-result-later" disabled={!!pending} onClick={close}>
          {t(items.length ? 'web-dialog-later' : 'web-result-close')}
        </button>
      </div>
    </footer>
  </main>;
}
