import { CircleAlert, CircleCheck, Clock3, FileVideo, Image, RefreshCw, RotateCcw } from 'lucide-react';
import { useId, useMemo } from 'react';
import { useText } from '../localization/context';
import { ResultSet } from './result-set';
import type { ResultSnapshot, SetAction } from '../client/results';

type Job = ResultSnapshot['pending'][number];

function metadataFormatters(locale:string) {
  const sizeUnit = (unit:string) => new Intl.NumberFormat(locale, {style:'unit', unit, maximumFractionDigits:1});
  const megabytes = sizeUnit('megabyte');
  const kilobytes = sizeUnit('kilobyte');
  const bytes = sizeUnit('byte');
  const clock = new Intl.DateTimeFormat(locale, {dateStyle:'short', timeStyle:'short'});
  const whole = new Intl.NumberFormat(locale, {useGrouping:false});
  const pair = new Intl.NumberFormat(locale, {minimumIntegerDigits:2});
  const fractions = new Intl.NumberFormat(locale, {style:'unit', unit:'second', maximumFractionDigits:3});
  return {
    clock,
    size(value:number) {
      if (value >= 1_000_000) return megabytes.format(value / 1_000_000);
      if (value >= 1_000) return kilobytes.format(value / 1_000);
      return bytes.format(value);
    },
    duration(ms:number) {
      const seconds = Math.floor(ms / 1000);
      if (!seconds) return fractions.format(ms / 1000);
      const hours = Math.floor(seconds / 3600);
      const minutes = Math.floor(seconds / 60) % 60;
      return [hours ? whole.format(hours) : '', pair.format(minutes), pair.format(seconds % 60)].filter(Boolean).join(':');
    },
  };
}

function RecoveryItem({job, format, profile, disabled, requested, recover}: {
  job:Job; format:ReturnType<typeof metadataFormatters>; profile:string | undefined;
  disabled:boolean; requested:boolean; recover:(job:Job) => void;
}) {
  const {t} = useText();
  const description = useId();
  const recording = job.kind === 'recording';
  const FileIcon = recording ? FileVideo : Image;
  const FileStatus = job.saved ? CircleCheck : CircleAlert;
  const recipient = job.targetId ? profile ?? t('web-result-browser-missing') : null;
  const retryTitle = requested ? 'web-recovery-check' : job.canRecover ? 'web-recovery-retry' : 'web-recovery-disabled';
  return <li className="capture-recovery-item" data-kind={job.kind}>
    <FileIcon aria-hidden="true" />
    <div id={description} className="capture-recovery-details">
      <div className="capture-recovery-meta">
        <bdi>{recording ? 'MP4' : 'PNG'}</bdi>
        <time dateTime={new Date(job.createdMs).toISOString()}>{format.clock.format(job.createdMs)}</time>
        {job.durationMs !== null && <bdi dir="ltr">{format.duration(job.durationMs)}</bdi>}
        <span>{format.size(job.totalBytes)}</span>
      </div>
      <div className="capture-recovery-progress">
        <span data-tone={job.saved ? 'saved' : 'warning'}>
          <FileStatus aria-hidden="true" />{t(job.saved ? 'web-recovery-saved' : 'web-recovery-unsaved')}
        </span>
        {job.rejected ? <span data-tone="rejected"><CircleAlert aria-hidden="true" />{t('web-recovery-rejected')}</span> :
          recipient && profile && <span><Clock3 aria-hidden="true" />{t('web-recovery-waiting')}</span>}
      </div>
      {recipient && <bdi className="capture-recovery-profile">{recipient}</bdi>}
      {requested && <span className="capture-recovery-receipt" role="status">{t('web-recovery-accepted')}</span>}
    </div>
    <button className="tool-button" type="button" disabled={disabled || requested || !job.canRecover} title={t(retryTitle)}
      aria-describedby={description} onClick={() => recover(job)}>
      <RotateCcw aria-hidden="true" /><span>{t('web-retry')}</span>
    </button>
  </li>;
}

export function ResultRecovery({snapshot, disabled, requested, refresh, recover, recording}: {
  recording:(id:string, action:SetAction) => void;
  snapshot:ResultSnapshot; disabled:boolean; requested:string[]; refresh:() => void; recover:(job:Job) => void;
}) {
  const {t, locale} = useText();
  const format = useMemo(() => metadataFormatters(locale), [locale]);
  const heading = useId();
  return <section className="capture-result-recovery" aria-labelledby={heading}>
    <header>
      <h2 id={heading}>{t('web-recovery-title')}</h2>
      <button className="tool-button capture-recovery-refresh" type="button" disabled={disabled} onClick={refresh}>
        <RefreshCw aria-hidden="true" /><span>{t('web-recovery-refresh')}</span>
      </button>
    </header>
    <div className="capture-recovery-scroll">
      {(snapshot.more || snapshot.unavailable) && <div className="capture-recovery-warning" role="status">
        {snapshot.unavailable && <span>{t('web-recovery-partial')}</span>}
        {snapshot.more && <span>{t('web-recovery-more')}</span>}
      </div>}
      {snapshot.sets.map((row) => <ResultSet key={row.id} row={row} targets={snapshot.targets} initial={snapshot.defaultTarget} disabled={disabled} act={recording}/>)}
      {snapshot.pending.length ? <ul>
        {snapshot.pending.map((job) => <RecoveryItem key={job.id} job={job} format={format} disabled={disabled}
          profile={snapshot.targets.find((item) => item.id === job.targetId)?.label}
          requested={requested.includes(job.id)} recover={recover} />)}
      </ul> : !snapshot.sets.length && !snapshot.more && !snapshot.unavailable && <p role="status">{t('web-recovery-empty')}</p>}
    </div>
  </section>;
}
