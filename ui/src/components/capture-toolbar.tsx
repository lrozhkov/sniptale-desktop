import type { SettingsSection } from '../client/types';
import { Camera, Images, Check, CircleAlert, FolderOpen, GripVertical, Hourglass, Info, LoaderCircle, Minus, Pause, Play, Scan, Settings, Square, Trash2, Video, X } from 'lucide-react';
import { useEffect, useId, useLayoutEffect, useRef, useState } from 'react';
import type { PointerEventHandler } from 'react';
import type { CaptureClient, CaptureKind, CaptureTarget } from '../client/types';
import { useCapture } from '../client/use-capture';
import { useText } from '../localization/context';
import { useCaptureFocus } from './capture-focus';
import { CaptureCamera } from './capture-camera';
import { CaptureAudio } from './capture-audio';
import { useCaptureSession } from './capture-session';
import { CaptureOptions, captureTime, targetAccess } from './capture-options';

function ResultsButton({client, completion, open}: {
  client: CaptureClient; completion: number | null; open: () => void;
}) {
  const { t, locale } = useText();
  const description = useId();
  const [total, setTotal] = useState<number | null>(null);
  const generation = useRef(0);
  useEffect(() => {
    if (!client.subscribePendingCount) return;
    let disposed = false;
    let unsubscribe: (() => void) | undefined;
    client.subscribePendingCount((count) => {
      if (disposed) return;
      generation.current++;
      setTotal(count);
    }).then((stop) => {
      if (disposed) stop();
      else unsubscribe = stop;
    }, () => { /* An explicit refresh remains available on focus and completion. */ });
    return () => { disposed = true; unsubscribe?.(); };
  }, [client]);
  useEffect(() => {
    const refresh = () => {
      const request = ++generation.current;
      if (!client.pendingCount) { setTotal(null); return; }
      client.pendingCount().then(
        (value) => { if (request === generation.current) setTotal(value); },
        () => { if (request === generation.current) setTotal(null); },
      );
    };
    refresh();
    window.addEventListener('focus', refresh);
    return () => { generation.current++; window.removeEventListener('focus', refresh); };
  }, [client, completion]);
  const badge = total && total > 0 ? total === 65 ? '64+' : total.toLocaleString(locale) : null;
  return <button className="tool-button capture-results-button" data-toolbar-item="true" aria-label={t('web-result-title')}
    aria-describedby={badge ? description : undefined} title={t('web-result-title')} onClick={open}>
    <Images aria-hidden="true" />
    {badge && <>
      <span className="capture-result-count" aria-hidden="true" dir="ltr">{badge}</span>
      <span id={description} hidden>{t('web-capture-pending-results')} <bdi dir="ltr">{badge}</bdi></span>
    </>}
  </button>;
}

const receiptMs = 4000;
const exitMs = 170;

function CaptureReceipt({ epoch, message, ready, dragging, dismiss, focusToolbar, openFolder }: {
  epoch:number; message:string; ready:boolean; dragging:boolean; dismiss:(epoch:number) => void; openFolder?:(epoch:number) => Promise<void>;
  focusToolbar: () => void;
}) {
  const { t } = useText();
  const [focused, setFocused] = useState(false);
  const [opening, setOpening] = useState(false);
  const [failed, setFailed] = useState(false);
  const [reading, setReading] = useState(false);
  const [leaving, setLeaving] = useState(false);
  const remaining = useRef(receiptMs);
  const receipt = useRef<HTMLDivElement>(null);
  const finish = () => {
    if (!receipt.current) return;
    if (receipt.current.contains(document.activeElement)) focusToolbar();
    dismiss(epoch);
  };
  const paused = !ready || reading || focused || opening || dragging || failed;
  // The timer also runs when the system has disabled all CSS animations.
  useLayoutEffect(() => {
    if (leaving) {
      const end = window.setTimeout(() => dismiss(epoch), exitMs);
      return () => window.clearTimeout(end);
    }
    if (paused) return;
    const start = performance.now();
    const timer = window.setTimeout(() => setLeaving(true), remaining.current);
    return () => {
      window.clearTimeout(timer);
      remaining.current = Math.max(0, remaining.current - (performance.now() - start));
    };
  }, [paused, leaving, dismiss, epoch]);
  return <div ref={receipt} className="capture-feedback capture-receipt" data-ready={ready} data-leaving={leaving} data-error={failed}
    style={leaving ? {animationDuration:`${exitMs}ms`} : undefined}
    onPointerEnter={() => setReading(true)} onPointerLeave={() => setReading(false)} onPointerCancel={() => setReading(false)}>
    {failed ? <CircleAlert aria-hidden="true" /> : <Check aria-hidden="true" />}
    <p role={failed ? 'alert' : 'status'}>{failed ? t('web-folder-failed') : message}</p>
    {openFolder && <button className="tool-button receipt-folder" type="button" aria-label={t('tray-open-folder')}
      title={t('tray-open-folder')} onFocus={() => setFocused(document.documentElement.dataset.inputMode === 'keyboard')} onBlur={() => setFocused(false)}
      aria-disabled={opening} disabled={leaving} onClick={() => {
        if (opening || leaving) return;
        setOpening(true);
        openFolder(epoch).then(finish, () => {
          setFailed(true);
          setOpening(false);
        });
      }}><FolderOpen aria-hidden="true" /></button>}
    {failed ? <button className="tool-button receipt-close" type="button" aria-label={t('web-result-close')}
      title={t('web-result-close')} onClick={finish}><X aria-hidden="true" /></button> :
      <span className="capture-countdown" aria-hidden="true"
        style={{animationDuration:`${receiptMs}ms`, animationPlayState:paused ? 'paused' : 'running'}} />}
  </div>;
}

export function CaptureToolbar({ client, onDragStart, onClose, onOpenSettings, onOpenResults, space }: {
  client: CaptureClient; onDragStart?: PointerEventHandler<HTMLButtonElement>;
  space?: {overlay:boolean; feedback:boolean; modal:boolean};
  onClose: () => void; onOpenSettings: (section?:SettingsSection) => void; onOpenResults?: () => void;
}) {
  const { t, locale } = useText();
  const { snapshot, toolbar, configure, afterEdits, sending, connectionFailed, commandFailure, resetCommandFailure, reconnect, send } = useCapture(client);
  const [kindDraft, setKind] = useState<CaptureKind | null>(null);
  const kind = kindDraft ?? snapshot?.kind ?? 'screenshot';
  const mode = snapshot?.capabilities[kind];
  const session = useCaptureSession(kind, connectionFailed ? null : snapshot?.setup ?? null,
    snapshot?.defaultQuality ?? 'balanced', toolbar?.overrides ?? {video:{}}, configure);
  const audio = kind === 'video' && mode?.supported && session.setup ? session.audio : undefined;
  const [targetDraft, setTarget] = useState<CaptureTarget>('region');
  const target = session.window ? 'window' : targetDraft;
  const access = targetAccess(mode, target, !!session.window);
  const locked = sending || connectionFailed || !snapshot || snapshot.setupRequired || !snapshot.commands.includes('start');
  const canStart = !locked && access.ready && !session.invalid && (!session.modified || !!session.setup);
  const openOptions = useRef<() => void>(null);
  useEffect(() => { resetCommandFailure(); }, [target, kind, resetCommandFailure]);
  const [confirmDiscard, setConfirmDiscard] = useState<number | null>(null);
  const [dismissed, setDismissed] = useState<number | null>(null);
  const [dragging, setDragging] = useState(false);
  const dialog = useRef<HTMLDialogElement>(null);
  const dialogTitle = useId();
  const root = useRef<HTMLDivElement>(null);
  const [compact, setCompact] = useState(false);
  useLayoutEffect(() => {
    const bar = root.current;
    if (!bar) return;
    const measure = () => setCompact(bar.clientWidth < 410);
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(bar);
    return () => observer.disconnect();
  }, []);
  useEffect(() => {
    const items = Array.from(root.current?.querySelectorAll<HTMLButtonElement>('[data-toolbar-item="true"]:not(:disabled)') ?? []);
    const entry = items.find((item) => item === document.activeElement) ?? items.find((item) => item.getAttribute('aria-pressed') === 'true') ?? items[0];
    items.forEach((item) => { item.tabIndex = item === entry ? 0 : -1; });
  }, [snapshot?.commands.join(','), kind, sending, audio, compact, locked, canStart, mode?.supported]);
  useEffect(() => {
    if (confirmDiscard !== null) dialog.current?.showModal();
    else dialog.current?.close();
  }, [confirmDiscard]);
  useEffect(() => {
    if (confirmDiscard !== null && snapshot && confirmDiscard !== snapshot.operationEpoch) setConfirmDiscard(null);
  }, [confirmDiscard, snapshot]);
  const markFocus = useCaptureFocus(root, snapshot?.phase);
  const command = (action: 'start' | 'pause' | 'resume' | 'stop' | 'discard', epoch = snapshot?.operationEpoch) => {
    if (epoch === undefined) return;
    markFocus();
    if (action === 'start') {
      if (toolbar) send({command:action, expectedEpoch:epoch, expectedSession:toolbar.revision, options:session.options(target)});
    } else send({command:action, expectedEpoch:epoch});
  };
  const allowed = (action:'pause'|'resume'|'stop'|'discard') => !sending && !!snapshot?.commands.includes(action);
  const busy = snapshot && ['selecting', 'starting', 'saving'].includes(snapshot.phase);
  const recording = snapshot?.phase === 'recording' || snapshot?.phase === 'paused';
  // Revoking permission prevents a new capture. Keep the last publication result visible.
  const result = sending || commandFailure || snapshot?.operationEpoch === dismissed ? null : snapshot;
  const feedback = connectionFailed ? { key: 'web-connection-failed', error: true }
    : result?.outcome === 'saved' ? {key:result.files ? 'web-set-saved' : 'web-outcome-saved', error:false}
    : result?.files && result.outcome === 'partial' ?
      {key:result.files.saved === result.files.total ? 'web-set-interrupted' : 'web-outcome-partial', error:true}
    : result?.outcome === 'save-failed' || result?.outcome === 'set-failed' ? {key:`web-outcome-${result.outcome}`, error:true}
    : snapshot && !mode?.supported ? {key:snapshot.capabilities.video.supported || snapshot.capabilities.screenshot.supported ? 'web-mode-unsupported' : 'web-not-supported', error:false}
    : snapshot?.setupRequired ? {key:'web-setup-required', error:false}
    : mode && !access.supported ? {key:'web-source-unsupported', error:false}
    : access.denied ? {key:'web-outcome-permission-denied', error:true}
    : session.invalid ? {key:'web-session-invalid-duration', error:true}
    : commandFailure ? {key:`web-command-${commandFailure}`, error:true}
    : session.window && mode?.windowSelection !== 'list' ? {key:'web-window-clear-required', error:false}
    : !access.ready && mode?.sourceAvailable ? {key:target === 'window' && mode.windowSelection !== 'system' ? 'web-window-unavailable' : 'web-capture-unavailable', error:false}
    : result?.outcome ? { key: `web-outcome-${result.outcome}`, error: result.phase === 'failed' }
    : mode && !mode.sourceAvailable ? {key:'web-capture-unavailable', error:false} : null;
  const elapsed = Math.floor((snapshot?.elapsedMs ?? 0) / 1000);
  const elapsedLabel = captureTime(elapsed, locale);
  const pending = !!busy || sending;
  const paused = snapshot?.phase === 'paused';
  const selectingWindow = snapshot?.phase === 'selecting' && target === 'window' && mode?.windowSelection === 'system';
  const pendingText = selectingWindow ? t('web-phase-selecting-window') : pending ? t(`web-phase-${busy && snapshot ? snapshot.phase : 'starting'}`) : '';
  const primaryLabel = pendingText || t(kind === 'screenshot' ? 'panel-capture' : 'panel-record');
  const toggleLabel = t(paused ? 'panel-resume' : 'panel-pause');
  const hideLabel = t(recording ? paused ? 'web-hide-panel-paused' : 'web-hide-panel-recording' : 'web-hide-panel');
  const FeedbackIcon = feedback?.error ? CircleAlert : Info;
  const receipt = snapshot?.phase === 'complete' && feedback &&
    ['web-set-saved', 'web-outcome-saved', 'web-outcome-discarded', 'web-outcome-cancelled'].includes(feedback.key)
    ? snapshot.operationEpoch : null;
  return <div className="capture-surface">
    <div className="capture-toolbar" data-recording={recording} role="toolbar" aria-busy={pending || (!snapshot && !connectionFailed)} aria-label={t('web-capture-toolbar')} ref={root}
      onFocus={(event) => {
        const selected = (event.target as HTMLElement).closest<HTMLButtonElement>('[data-toolbar-item="true"]');
        if (selected) root.current?.querySelectorAll<HTMLButtonElement>('[data-toolbar-item="true"]').forEach((item) => { item.tabIndex = item === selected ? 0 : -1; });
      }}
      onKeyDown={(event) => {
        if ((event.target as HTMLElement).closest('[data-floating-surface]') || !['ArrowLeft', 'ArrowRight', 'Home', 'End'].includes(event.key)) return;
        event.preventDefault();
        const items = Array.from(event.currentTarget.querySelectorAll<HTMLButtonElement>('[data-toolbar-item="true"]:not(:disabled)'));
        const current = items.indexOf(document.activeElement as HTMLButtonElement);
        const rtl = getComputedStyle(event.currentTarget).direction === 'rtl';
        const delta = event.key === 'ArrowRight' !== rtl ? 1 : -1;
        const next = event.key === 'Home' ? 0 : event.key === 'End' ? items.length - 1 : (current + delta + items.length) % items.length;
        items[next]?.focus();
      }}>
      <button className="drag-handle" tabIndex={-1} aria-label={t('web-move-panel')} title={t('web-move-panel')}
        onPointerDown={(event) => {
          onDragStart?.(event);
          if (event.currentTarget.hasPointerCapture(event.pointerId)) setDragging(true);
        }} onLostPointerCapture={() => setDragging(false)}><GripVertical /></button>
      {!recording && <div className="capture-command-group" key="capture">
        <div className="capture-mode-switch" role="group" aria-label={t('web-capture-mode')}>
          {([{ value: 'screenshot', Icon: Camera }, { value: 'video', Icon: Video }] as const).map(({ value, Icon }) =>
            <button type="button" className="tool-button" key={value} data-toolbar-item="true"
              aria-label={t(`panel-${value}`)} title={t(`panel-${value}`)} aria-pressed={kind === value}
              disabled={locked || !snapshot?.capabilities[value].supported} onClick={() => setKind(value)}><Icon aria-hidden="true" /></button>)}
        </div>
        <CaptureOptions client={client} openDelivery={() => afterEdits(() => onOpenSettings('delivery'))} kind={kind} target={target} setTarget={value => {
          if (value !== 'window' && session.window) session.change('window', undefined);
          setTarget(value);
        }} session={session} openRef={openOptions}
          mode={mode} disabled={locked || !mode?.supported} ready={space?.overlay} />
        {audio && <>
          <CaptureAudio session={session} compact={compact} disabled={locked} ready={space?.overlay} client={client} />
          <CaptureCamera session={session} compact={compact} disabled={locked} ready={space?.overlay} client={client} />
        </>}
        <button className="primary-button capture-primary" data-action="start" data-pending={pending} data-toolbar-item="true"
          aria-label={primaryLabel} title={primaryLabel} disabled={!canStart} onClick={() => command('start')}>
          {pending ? snapshot?.phase === 'selecting' ? <Scan aria-hidden="true" /> : <>
            <LoaderCircle aria-hidden="true" className="spinner capture-pending-spinner" />
            <Hourglass aria-hidden="true" className="capture-pending-static" />
          </> : kind === 'screenshot' ? <Camera /> : <Video />}
          <span>{audio && !pending ? t('web-record-short') : primaryLabel}</span>
        </button>
      </div>}
      {recording && <div className="capture-command-group" key="recording">
        <div className="recording-clock" data-paused={paused}>
          <span className="recording-dot" aria-hidden="true" />
          <small className="visually-hidden" role="status">{t(paused ? 'web-paused' : 'panel-recording')}</small>
          <bdi dir="ltr">{elapsedLabel}</bdi>
        </div>
        <button className="tool-button recording-toggle" data-action={paused ? 'resume' : 'pause'} data-toolbar-item="true" disabled={!allowed(paused ? 'resume' : 'pause')}
          aria-label={toggleLabel} title={toggleLabel} onClick={() => command(paused ? 'resume' : 'pause')}>
          {paused ? <Play aria-hidden="true" /> : <Pause aria-hidden="true" />}
        </button>
        <button className="primary-button capture-primary" data-action="stop" data-toolbar-item="true" aria-label={t('panel-stop')}
          title={t('panel-stop')} disabled={!allowed('stop')} onClick={() => command('stop')}><Square /><span>{t('panel-stop')}</span></button>
        <button className="tool-button danger-button" data-toolbar-item="true" disabled={!allowed('discard')} aria-label={t('panel-discard')} title={t('panel-discard')} onClick={() => setConfirmDiscard(snapshot.operationEpoch)}><Trash2 /></button>
      </div>}
      <div className="capture-window-tools">
        {onOpenResults && <ResultsButton client={client} open={onOpenResults}
          completion={snapshot?.phase === 'complete' || snapshot?.phase === 'failed' ? snapshot.operationEpoch : null} />}
        <button className="tool-button" data-toolbar-item="true" aria-label={t('web-app-settings')} title={t('web-app-settings')} onClick={() => onOpenSettings()}><Settings /></button>
        <button className="tool-button close-button" data-toolbar-item="true" aria-label={hideLabel} title={hideLabel} onClick={() => afterEdits(onClose)}><Minus /></button>
      </div>
    </div>
    <span className="visually-hidden" role="status">{!recording && pendingText}</span>
    {feedback && receipt !== null && receipt !== dismissed &&
      <CaptureReceipt key={receipt} epoch={receipt} message={t(feedback.key,snapshot?.files)} ready={space?.feedback ?? true} dragging={dragging} dismiss={setDismissed}
        focusToolbar={() => root.current?.querySelector<HTMLButtonElement>('[data-toolbar-item="true"][tabindex="0"]:enabled')?.focus({preventScroll:true})}
        openFolder={snapshot?.outcome === 'saved' ? (expectedEpoch) => client.command({command:'open-folder', expectedEpoch}) : undefined} />}
    {feedback && receipt === null && <div className="capture-feedback" data-ready={space?.feedback} data-error={feedback.error} key={feedback.key}>
      <FeedbackIcon aria-hidden="true" /><p role={feedback.error ? 'alert' : 'status'}>{t(feedback.key,snapshot?.files)}</p>
      {connectionFailed && <button type="button" className="tool-button" onClick={reconnect}>{t('web-retry')}</button>}
      {access.list && session.setup && !locked &&
        (feedback.key === 'web-command-window-lost' || feedback.key === 'web-command-source-unavailable' || feedback.key === 'web-window-unavailable') &&
        <button type="button" className="tool-button" onClick={() => {
          resetCommandFailure();
          openOptions.current?.();
        }}>{t('web-window-choose')}</button>}
      {feedback.key === 'web-setup-required' && <button type="button" className="tool-button" onClick={() => onOpenSettings('capture')}>{t('panel-setup')}</button>}
      {feedback.key === 'web-outcome-save-failed' && onOpenResults && <button type="button" className="tool-button" onClick={onOpenResults}>{t('web-result-title')}</button>}
    </div>}
    <dialog className="dialog-surface" data-ready={space?.modal} aria-labelledby={dialogTitle} aria-describedby={`${dialogTitle}-body`} ref={dialog} onCancel={() => setConfirmDiscard(null)}>
      <header className="dialog-heading"><Trash2 aria-hidden="true" data-tone="danger" /><h2 id={dialogTitle}>{t('web-discard-title')}</h2></header>
      <p id={`${dialogTitle}-body`}>{t('web-discard-body')}</p>
      <div className="dialog-actions"><button autoFocus className="tool-button" onClick={() => setConfirmDiscard(null)}>{t('settings-cancel')}</button>
        <button className="primary-button destructive" onClick={() => { setConfirmDiscard(null); command('discard', confirmDiscard ?? undefined); }}>{t('panel-discard')}</button></div>
    </dialog>
  </div>;
}
