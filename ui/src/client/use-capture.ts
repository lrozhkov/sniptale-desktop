import { useCallback, useEffect, useRef, useState } from 'react';
import type { CaptureClient, CaptureRequest, CaptureSnapshot, ToolbarOverrides, ToolbarSession } from './types';

function commandError(error:unknown) {
  return error === 'busy' || error === 'rejected' || error === 'source-unavailable' || error === 'microphone-unavailable' || error === 'window-lost' || error === 'camera-unavailable' || error === 'preview-unavailable'
    ? error : 'unavailable' as const;
}

export function useCapture(client: CaptureClient) {
  const [snapshot, setSnapshot] = useState<CaptureSnapshot | null>(null);
  const [connectionFailed, setConnectionFailed] = useState(false);
  const [commandFailure, setCommandFailure] = useState<ReturnType<typeof commandError> | null>(null);
  const [attempt, setAttempt] = useState(0);
  const pending = useRef(false);
  const writing = useRef<Promise<void> | null>(null);
  const [preview, setPreview] = useState<ToolbarSession | null>(null);
  const [sending, setSending] = useState(false);
  const accept = useCallback((next: CaptureSnapshot) => {
    setSnapshot((current) => current && current.revision >= next.revision ? current : next);
  }, []);
  useEffect(() => {
    let active = true;
    let unsubscribe: (() => void) | undefined;
    async function connect() {
      const stop = await client.subscribe((next) => {
        if (active) { accept(next); setConnectionFailed(false); }
      }, () => { if (active) setConnectionFailed(true); });
      if (!active) { stop(); return; }
      unsubscribe = stop;
      const next = await client.snapshot();
      if (active) { accept(next); setConnectionFailed(false); }
    }
    void connect().catch(() => { if (active) setConnectionFailed(true); });
    return () => { active = false; unsubscribe?.(); };
  }, [client, attempt, accept]);
  useEffect(() => { setCommandFailure(null); }, [snapshot?.operationEpoch, snapshot?.outcome]);
  // Keep rapid edits in order without disabling the menu or moving keyboard focus.
  // A refused write also cancels changes derived from its unconfirmed values.
  const toolbar = preview ?? snapshot?.toolbar;
  const configure = (overrides:ToolbarOverrides) => {
    if (!toolbar || pending.current || connectionFailed) return;
    const expectedSession = toolbar.revision;
    setCommandFailure(null);
    setPreview({revision:expectedSession + 1, overrides});
    const change = () => client.command({command:'configure', expectedSession, overrides});
    const task = writing.current ? writing.current.then(change) : change();
    writing.current = task;
    async function settle() {
      try { await task; }
      catch (error) {
        setCommandFailure(commandError(error));
      }
      if (writing.current !== task) return;
      try { accept(await client.snapshot()); }
      catch { setConnectionFailed(true); }
      if (writing.current === task) {
        writing.current = null;
        setPreview(null);
      }
    }
    settle().catch(() => { setConnectionFailed(true); });
  };
  function afterEdits(action:() => void) {
    const last = writing.current;
    if (!last) { action(); return; }
    last.then(() => {
      if (writing.current && writing.current !== last) afterEdits(action);
      else action();
    }).catch(() => { /* settle reports the refusal and the toolbar stays open. */ });
  }
  const send = useCallback((request: CaptureRequest): void => {
    if (pending.current) return;
    pending.current = true; setSending(true); setCommandFailure(null);
    async function dispatch() {
      try {
        if (request.command === 'start') await writing.current;
        await client.command(request);
        try { accept(await client.snapshot()); }
        catch { setConnectionFailed(true); }
      } catch (error) {
        setCommandFailure(commandError(error));
        try { accept(await client.snapshot()); }
        catch { setConnectionFailed(true); }
      } finally {
        pending.current = false; setSending(false);
      }
    }
    dispatch().catch(() => { pending.current = false; setSending(false); setConnectionFailed(true); });
  }, [client, accept]);
  const resetCommandFailure = useCallback(() => setCommandFailure(null), []);
  return { resetCommandFailure, snapshot, toolbar, configure, afterEdits, connectionFailed, commandFailure, sending, send, reconnect:() => setAttempt((value) => value + 1) };
}
