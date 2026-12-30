import type { SettingsSection } from '../client/types';
import { useEffect, useRef, useState } from 'react';
import type { CSSProperties, PointerEventHandler } from 'react';
import type { CaptureClient } from '../client/types';
import type { PanelFrameClient, PanelGrip, PanelInsets } from '../client/panel-frame';
import { useText } from '../localization/context';
import { CaptureToolbar } from './capture-toolbar';

function panelDrag(schedule: () => void) {
  let pending: PanelGrip | undefined;
  let release: (() => void) | undefined;
  const start: PointerEventHandler<HTMLButtonElement> = (event) => {
    if (release || event.button !== 0 || !event.isPrimary) return;
    const handle = event.currentTarget;
    const bar = handle.closest('[role="toolbar"]')?.getBoundingClientRect();
    if (!bar) return;
    event.preventDefault();
    const { pointerId } = event;
    const grip = {x:event.clientX - bar.left, y:event.clientY - bar.top};
    let lastX = event.screenX, lastY = event.screenY;
    let hasScreenPosition = lastX !== 0 || lastY !== 0;
    let clientX = event.clientX, clientY = event.clientY;
    const move = (next: PointerEvent) => {
      if (next.pointerId !== pointerId) return;
      if (!(next.buttons & 1)) { stop(); return; }
      // Some WebViews report (0, 0) for every screen position. Once screen coordinates
      // exist, ignore client motion caused by the native window itself moving.
      hasScreenPosition ||= next.screenX !== 0 || next.screenY !== 0;
      const moved = hasScreenPosition ? lastX !== next.screenX || lastY !== next.screenY
        : clientX !== next.clientX || clientY !== next.clientY;
      if (!moved) return;
      lastX = next.screenX; lastY = next.screenY;
      clientX = next.clientX; clientY = next.clientY;
      pending = grip;
      schedule();
    };
    const stop = (end?: PointerEvent) => {
      if (end && end.pointerId !== pointerId) return;
      pending = undefined;
      delete handle.dataset.grabbed;
      release = undefined;
      handle.removeEventListener('pointermove', move);
      handle.removeEventListener('pointerup', stop);
      handle.removeEventListener('pointercancel', stop);
      handle.removeEventListener('lostpointercapture', stop);
      window.removeEventListener('blur', blur);
      if (handle.hasPointerCapture(pointerId)) handle.releasePointerCapture(pointerId);
    };
    const blur = () => stop();
    handle.setPointerCapture(pointerId);
    handle.dataset.grabbed = 'true';
    release = blur;
    handle.addEventListener('pointermove', move);
    handle.addEventListener('pointerup', stop);
    handle.addEventListener('pointercancel', stop);
    handle.addEventListener('lostpointercapture', stop);
    window.addEventListener('blur', blur);
  };
  return {
    start,
    take() { const grip = pending; pending = undefined; return grip; },
    cancel() { release?.(); },
  };
}

/** Presentation geometry only. Capture and recording state stay in the supplied client. */
export function DesktopPanel({client, frame, openSettings, openResults, close}: {
  client:CaptureClient; frame:PanelFrameClient; openSettings:(section?:SettingsSection) => Promise<void>; openResults?:() => Promise<void>; close:() => Promise<void>;
}) {
  const { t } = useText();
  const root = useRef<HTMLDivElement>(null);
  const insets = useRef<PanelInsets>({left:12, top:12, aboveRoom:12, belowRoom:520, feedbackAbove:false, overlayAbove:false});
  const first = useRef(true);
  const [layout, setLayout] = useState({...insets.current, height:0, overlay:false, feedback:false, modal:false});
  const [ready, setReady] = useState(false);
  const [failed, setFailed] = useState(false);
  const retry = useRef(() => {});
  const startDrag = useRef<PointerEventHandler<HTMLButtonElement>>(() => {});
  useEffect(() => {
    let active = true, sending = false, queued = false, animation = 0, previous = '';
    let observedFeedback: HTMLElement | null = null;
    let observedMenu: HTMLElement | null = null;
    const observer = new ResizeObserver(schedule);
    // Pointer movement already arrives at display cadence. Don't wait for a
    // second animation frame before asking Windows to move the window.
    const drag = panelDrag(run);
    startDrag.current = drag.start;
    function run() {
      measure().catch(() => { if (active) { drag.cancel(); setFailed(true); setReady(true); retry.current = schedule; } });
    }
    function schedule() { if (!animation) animation = requestAnimationFrame(() => { animation = 0; run(); }); }
    async function measure() {
      if (!active || !root.current) return;
      if (sending) { queued = true; return; }
      const toolbar = root.current.querySelector<HTMLElement>('[role="toolbar"]');
      if (!toolbar) return;
      const feedback = root.current.querySelector<HTMLElement>('.capture-feedback');
      const menu = root.current.querySelector<HTMLElement>('[data-floating-surface]');
      observer.observe(toolbar);
      if (observedMenu !== menu) {
        if (observedMenu) observer.unobserve(observedMenu);
        observedMenu = menu;
        if (menu) observer.observe(menu);
      }
      if (observedFeedback !== feedback) {
        if (observedFeedback) observer.unobserve(observedFeedback);
        if (feedback) observer.observe(feedback);
        observedFeedback = feedback;
      }
      const bounds = toolbar.getBoundingClientRect();
      const request = {first:first.current, pixelRatio:devicePixelRatio, width:bounds.width, height:bounds.height, feedbackHeight:Math.min(240, feedback?.scrollHeight ?? 0),
        feedbackAbove:insets.current.feedbackAbove,
        overlayHeight:menu ? Math.min(496, menu.scrollHeight) : 0, modal:!!root.current.querySelector('dialog[open]'),
        left:insets.current.left, top:insets.current.top};
      const signature = JSON.stringify(request);
      const grip = drag.take();
      if (!grip && signature === previous) return;
      previous = signature; sending = true;
      try {
        const next = grip ? await frame.drag(request, grip) : await frame.layout(request);
        if (active) {
          first.current = false;
          insets.current = next;
          // A move normally changes only the native window origin. The toolbar
          // needs a new render only when its visible content or local frame changes.
          const overlay = !!menu || request.modal;
          setLayout((prior) => {
            if (prior.left === next.left && prior.top === next.top && prior.height === bounds.height &&
                prior.overlay === !!menu && prior.feedback === !!feedback && prior.modal === request.modal &&
                (!overlay || prior.overlayAbove === next.overlayAbove) &&
                (!feedback || prior.feedbackAbove === next.feedbackAbove) &&
                (!(overlay || feedback) || (prior.aboveRoom === next.aboveRoom && prior.belowRoom === next.belowRoom))) return prior;
            return {...next, height:bounds.height, overlay:!!menu, feedback:!!feedback, modal:request.modal};
          });
          setFailed(false); setReady(true);
        }
      } catch {
        if (active) {
          drag.cancel();
          setFailed(true); setReady(true);
          retry.current = () => { previous = ''; schedule(); };
        }
      } finally {
        sending = false;
        if (queued && active) { queued = false; run(); }
      }
    }
    const mutation = new MutationObserver(schedule);
    if (root.current) mutation.observe(root.current, {subtree:true, childList:true, characterData:true, attributes:true, attributeFilter:['open','aria-expanded']});
    document.fonts.ready.then(() => { if (active) schedule(); }, () => { if (active) schedule(); });
    window.addEventListener('resize', schedule);
    schedule();
    return () => { active = false; drag.cancel(); window.removeEventListener('resize', schedule); observer.disconnect(); mutation.disconnect(); cancelAnimationFrame(animation); };
  }, [frame]);
  function action(task:() => Promise<void>) {
    task().then(() => setFailed(false)).catch(() => { setFailed(true); retry.current = () => action(task); });
  }
  const overlayRoom = layout.overlayAbove ? layout.aboveRoom : layout.belowRoom;
  const feedbackRoom = layout.feedbackAbove ? layout.aboveRoom : layout.belowRoom;
  return <div className="desktop-panel-host" ref={root} data-feedback-above={layout.feedbackAbove} data-overlay-above={layout.overlayAbove}
    data-short-menu={overlayRoom < 490}
    style={{'--panel-left':`${layout.left}px`, '--panel-top':`${layout.top}px`, '--bar-height':`${layout.height}px`,
      '--overlay-room':`${overlayRoom}px`, '--feedback-room':`${feedbackRoom}px`, visibility:ready ? 'visible' : 'hidden'} as CSSProperties}>
    <CaptureToolbar client={client} space={failed ? undefined : layout} onOpenSettings={(section) => action(() => openSettings(section))} onOpenResults={openResults ? () => action(openResults) : undefined} onClose={() => action(close)}
      onDragStart={(event) => startDrag.current(event)} />
    {failed && <p className="panel-window-failure" role="alert">{t('web-window-action-failed')} <button type="button" className="tool-button" onClick={() => retry.current()}>{t('web-retry')}</button></p>}
  </div>;
}
