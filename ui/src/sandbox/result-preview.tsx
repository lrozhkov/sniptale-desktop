import { useMemo, useState } from 'react';
import { CaptureResult } from '../components/capture-result';
import type { ResultClient, ResultSnapshot } from '../client/results';
import { useText } from '../localization/context';

const target = 'a'.repeat(64);

function screenshot(): Promise<ArrayBuffer> {
  const canvas = document.createElement('canvas');
  canvas.width = 640;
  canvas.height = 360;
  const context = canvas.getContext('2d');
  if (!context) return Promise.reject(Error('Canvas unavailable'));
  context.fillStyle = '#d4e4df';
  context.fillRect(0, 0, 640, 360);
  context.fillStyle = '#fffaf3';
  context.fillRect(44, 35, 552, 290);
  context.fillStyle = '#273c45';
  context.fillRect(44, 35, 552, 32);
  context.fillStyle = '#51707f';
  context.fillRect(73, 100, 144, 10);
  context.fillStyle = '#a4b7b7';
  context.fillRect(73, 125, 107, 6);
  context.fillRect(73, 145, 128, 6);
  context.fillRect(73, 165, 88, 6);
  context.fillStyle = '#6e9a92';
  context.fillRect(269, 100, 295, 188);
  context.fillStyle = '#debb92';
  context.beginPath();
  context.arc(461, 150, 30, 0, Math.PI * 2);
  context.fill();
  context.fillStyle = '#385c5b';
  context.beginPath();
  context.moveTo(269, 274);
  context.lineTo(382, 154);
  context.lineTo(483, 238);
  context.lineTo(564, 192);
  context.lineTo(564, 288);
  context.lineTo(269, 288);
  context.fill();
  return new Promise((resolve, reject) => {
    canvas.toBlob((blob) => blob ? resolve(blob.arrayBuffer()) : reject(Error('Preview unavailable')), 'image/png');
  });
}

export function ResultPreview() {
  const {t} = useText();
  const [shown, show] = useState(true);
  const client = useMemo<ResultClient>(() => {
    const profileFixture = new URLSearchParams(window.location.search).get('browser');
    const label = profileFixture === 'long' ? 'Chrome · Sniptale workspace — International design team' : 'Chrome · Personal';
    const queue = profileFixture === 'queue';
    const group = profileFixture === 'set' || profileFixture === 'set-offline' || profileFixture === 'set-incomplete' || profileFixture === 'set-history';
    const profiles = profileFixture === 'profiles' || profileFixture === 'set';
    let closes = 0;
    let partial = profileFixture === 'partial-batch';
    const eligible = () => screenshots.filter(row => !row.destination && !row.saving && !row.rejected);
    let copyFailure = profileFixture === 'copy-failure';
    const mixed = profileFixture === 'mixed';
    const recovery = profileFixture === 'recovery' || mixed;
    let recoverFailure = mixed;
    let targets = profileFixture === 'none' || profileFixture === 'set-offline' ? [] : [{id:target, label}];
    if (profiles) targets.push({id:'b'.repeat(64), label:'Edge · Work'});
    const ids = queue ? Array.from({length:32}, (_, i) => `sample-${32-i}`) :
      profileFixture === 'recovery' || group ? [] : ['sample-2', 'sample-1'];
    let screenshots: ResultSnapshot['screenshots'] = ids.map((id) => ({
      id, width:1920, height:1080, saving:false, rejected:profileFixture === 'rejected',
      destination:profileFixture === 'rejected' ? {targetId:target, openEditor:false} : null,
    }));
    let sets: ResultSnapshot['sets'] = group ? [{
      id:'c'.repeat(64), windows:2, cameras:1, display:false, createdMs:1798360330123,
      targetId:profileFixture === 'set-history' ? target : null, stage:profileFixture === 'set-history' ? 'history' : 'waiting',
      ready:profileFixture !== 'set-incomplete', openEditor:false,
    }] : [];
    const pending: ResultSnapshot['pending'] = recovery ? [
      {id:'sample-video', kind:'recording', saved:true, rejected:true, targetId:target, totalBytes:7821000,
        durationMs:102000, createdMs:1798360330123, canRecover:true},
      {id:'sample-png', kind:'screenshot', saved:false, rejected:false, targetId:target, totalBytes:206700,
        durationMs:null, createdMs:1798360250123, canRecover:false},
    ] : [];
    return {
      snapshot: async () => {
        if (queue || recovery) document.body.dataset.requests = String(Number(document.body.dataset.requests ?? 0) + 1);
        return {
          ...(eligible().length > 1 && {batch:{count:eligible().length, token:'b'.repeat(64)}}),
          screenshots, pending, sets, more:mixed, unavailable:mixed,
          targets,
          defaultTarget: profiles ? null : targets[0]?.id ?? null,
        };
      },
      preview: screenshot,
      subscribe: async (reload) => {
        if (profileFixture === 'batch') {
          const acknowledge = () => {
            screenshots = screenshots.filter(row => !row.destination);
            reload();
          };
          window.addEventListener('fixture-ack', acknowledge);
          return () => window.removeEventListener('fixture-ack', acknowledge);
        }
        if (profiles) {
          const remove = () => {
            targets = targets.filter((item) => item.id === target);
            reload();
          };
          window.addEventListener('fixture-profile-removed', remove);
          return () => window.removeEventListener('fixture-profile-removed', remove);
        }
        if (!queue) return () => {};
        const ready = new Promise<void>((resolve) => {
          window.addEventListener('fixture-subscribe', () => resolve(), {once:true});
        });
        document.body.dataset.subscription = 'pending';
        await ready;
        const capture = () => {
          screenshots = [{...screenshots[0], id:'sample-33'}, ...screenshots.slice(0, 31)];
          reload();
        };
        window.addEventListener('fixture-capture', capture);
        return () => window.removeEventListener('fixture-capture', capture);
      },
      action: async (id, action) => {
        if (action.action === 'keep-set' || action.action === 'withdraw-set' || action.action === 'send-set') {
          if (sets[0]?.id !== id) throw Error('Stale set');
          sets = action.action === 'keep-set' || sets[0].stage === 'history' ? [] : [{...sets[0],
            stage:action.action === 'send-set' ? 'assigned' : 'waiting',
            targetId:action.action === 'send-set' ? action.targetId : null,
            openEditor:action.action === 'send-set' && action.openEditor,
            id:(action.action === 'send-set' ? 'd' : 'e').repeat(64)}];
          document.body.dataset.setAction = action.action;
          if (action.action === 'send-set') document.body.dataset.editSet = String(action.openEditor);
          return;
        }
        if (action.action === 'send-all') {
          if (id !== 'b'.repeat(64) || !targets.some(row => row.id === action.targetId)) throw Error('Stale batch');
          const selected = eligible();
          for (const row of selected) {
            screenshots = screenshots.map(item => item.id === row.id ? {...item, destination:{targetId:action.targetId, openEditor:false}} : item);
            if (partial) { partial = false; throw Error('Interrupted'); }
          }
          document.body.dataset.batchCount = String(selected.length);
          return;
        }
        if (action.action === 'recover') {
          const row = pending.find((item) => item.id === id);
          if (!row?.canRecover) throw Error('Recovery unavailable');
          document.body.dataset.recoveries = String(Number(document.body.dataset.recoveries ?? 0) + 1);
          document.body.dataset.recovered = row.kind;
          if (!recoverFailure) return;
          recoverFailure = false;
          throw Error('Recovery refused');
        }
        if (recovery) document.body.dataset.reviewAction = action.action;
        if (profileFixture === 'closing' && action.action === 'browser') {
          screenshots = screenshots.filter(row => row.id !== id);
          return;
        }
        screenshots = action.action === 'save' ? screenshots.filter((item) => item.id !== id) :
          screenshots.map((item) => item.id === id ? {...item, rejected:false, destination:action} : item);
      },
      copy: async () => {
        if (recovery) document.body.dataset.reviewAction = 'copy';
        if (!copyFailure) return;
        copyFailure = false;
        throw Error('Clipboard busy');
      },
      expand: async () => {},
      close: async (ifEmpty) => {
        if (ifEmpty && profileFixture === 'closing') {
          document.body.dataset.closeAttempts = String(++closes);
          if (closes === 1) return 'busy';
          if (closes === 2) {
            screenshots = [{id:'new-capture', width:1920, height:1080, saving:false, rejected:false, destination:null}];
            return 'refresh';
          }
        }
        return 'closed';
      },
    };
  }, []);
  return shown ? <CaptureResult client={client} fixture onFixtureClose={() => show(false)} /> :
    <button className="tool-button" type="button" onClick={() => show(true)}>{t('web-result-title')}</button>;
}
