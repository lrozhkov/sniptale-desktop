import type { SettingsSection } from '../client/types';
import { Camera, Globe2, Send, Keyboard, Mic, Monitor, Moon, Palette, Sun, Video } from 'lucide-react';
import { useId, useLayoutEffect, useRef, useState } from 'react';
import type { ReactNode } from 'react';
import type { UiPreferences, PreferencesPatch } from '../client/preferences';
import { useText } from '../localization/context';
import { ChoiceMenu } from './menu';
import { localeDescriptor, localeDescriptors } from '../localization/formatter';
import { CaptureSettingsForm } from './capture-settings';
import type { CaptureSettingsPresentation } from './capture-settings';
import { DeliverySettings } from './delivery-settings';
import type { DeliverySettingsPresentation } from './delivery-settings';
import { SettingsGroup, SettingsRow } from './settings-controls';

export type SettingsNavigation = {
  settingsSection?: SettingsSection;
  settingsRequest?: number;
};

export function AppSettings({ value, save, failed, preview, capture, delivery, buildLabel, children, settingsSection, settingsRequest }: SettingsNavigation & {
  buildLabel?: string | undefined;
  value: UiPreferences; save: (value: PreferencesPatch) => void; failed: boolean; preview: boolean;
  capture?: CaptureSettingsPresentation; delivery?: DeliverySettingsPresentation;
  children?: ReactNode;
}) {
  const { t } = useText();
  const pageId = useId();
  const headingId = useId();
  const unsavedId = useId();
  const profileGroupId = useId();
  const [section, setSection] = useState<'general' | 'capture' | 'video' | 'audio' | 'shortcuts' | 'delivery'>(settingsSection ?? 'general');
  const page = useRef<HTMLElement>(null);
  const requestedFocus = useRef<SettingsNavigation['settingsSection']>(undefined);
  const ready = capture && !capture.pending && !capture.unavailable;

  useLayoutEffect(() => { page.current?.scrollTo(0, 0); }, [section]);

  // One explicit navigation request may arrive before the first settings snapshot.
  // A later click or keystroke must take precedence over delayed focus.
  function cancelFocus() { requestedFocus.current = undefined; }
  useLayoutEffect(() => {
    if (!settingsSection || document.querySelector('dialog[open]')) return;
    requestedFocus.current = settingsSection;
    setSection(settingsSection);
  }, [settingsSection, settingsRequest]);
  useLayoutEffect(() => {
    if (!ready || requestedFocus.current !== section) return;
    cancelFocus();
    const selector = section === 'capture' ? '.destination-field button' :
      section === 'delivery' ? '.delivery-settings-fields .menu-trigger' : '[data-target="audio"] .menu-trigger';
    page.current?.querySelector<HTMLButtonElement>(selector)?.focus();
  }, [ready, section, settingsSection, settingsRequest]);
  const sections = [
    { id: 'general', label: t('web-general'), icon: Palette, description: 'web-general-description' },
    { id: 'capture', label: t('settings-capture'), icon: Camera, description: 'settings-local-description' },
    { id: 'video', label: t('settings-video'), icon: Video, description: 'settings-video-description' },
    { id: 'audio', label: t('settings-audio'), icon: Mic, description: 'settings-audio-description' },
    { id: 'shortcuts', label: t('settings-shortcuts'), icon: Keyboard, description: 'settings-shortcuts-description' },
    ...(delivery ? [{ id:'delivery' as const, label:t('web-after-capture'), icon:Send, description:'web-delivery-description' }] : []),
  ] as const;
  const current = sections.find(({id}) => id === section) ?? sections[0];
  const deliverySection = sections.find(({id}) => id === 'delivery');
  function renderSection({id, label, icon: Icon}: typeof sections[number], dirty = false) {
    return <button type="button" key={id} aria-current={current.id === id ? 'page' : undefined} aria-controls={pageId}
      aria-describedby={dirty ? unsavedId : undefined} onClick={() => { cancelFocus(); setSection(id); }}>
      <Icon aria-hidden="true" /><span>{label}</span>
      {dirty && <span className="settings-draft-dot" aria-hidden="true" />}
    </button>;
  }
  return <main className="app-settings-window" onKeyDownCapture={cancelFocus} onPointerDownCapture={cancelFocus}>
    <h1 className="visually-hidden">{t('web-app-settings')}</h1>
    <div className="settings-workspace" data-navigation={!!capture}>
      {capture && <div className="settings-sidebar"><nav className="settings-navigation" aria-label={t('web-settings-sections')}>
        <span hidden id={unsavedId}>{t('web-settings-unsaved')}</span>
        <div className="settings-nav-group">{renderSection(sections[0])}</div>
        <div className="settings-nav-group settings-nav-profile" role="group" aria-labelledby={profileGroupId} aria-describedby={capture.dirty ? unsavedId : undefined}>
          <div className="settings-nav-label" id={profileGroupId}>
            {t('web-profile-scope')}{capture.dirty && <span className="settings-draft-dot" aria-hidden="true" />}
          </div>
          {sections.filter(({id}) => id !== 'general' && id !== 'delivery').map((item) => renderSection(item))}
        </div>
        {deliverySection && <div className="settings-nav-group">{renderSection(deliverySection, delivery?.dirty)}</div>}
        {buildLabel && <small className="settings-build" dir="ltr">{buildLabel}</small>}
      </nav></div>}
      <section ref={page} className="settings-page" id={pageId} aria-labelledby={headingId}>
        <div className="settings-section-content" key={current.id}>
          <header className="settings-section-intro">
            <h2 id={headingId}>{current.label}</h2><p>{t(current.description)}</p>
          </header>
          {current.id === 'general' ? <SettingsGroup>
            <SettingsRow label={t('web-theme')}><div className="settings-theme-switch" role="group" aria-label={t('web-theme')}>
              {([{theme:'system', icon:Monitor, key:'web-system'}, {theme:'light', icon:Sun, key:'theme-light'}, {theme:'dark', icon:Moon, key:'theme-dark'}] as const).map(({theme, icon: Icon, key}) =>
                <button type="button" className="tool-button" aria-pressed={value.theme === theme} key={theme} onClick={() => save({theme})}><Icon /><span>{t(key)}</span></button>)}
            </div></SettingsRow>
            <SettingsRow label={t('web-language')}><ChoiceMenu appearance="field" label={t('web-language')} value={value.locale}
              choices={localeDescriptors.map((locale) => ({value:locale.tag, label:locale.nativeName}))}
              onChange={(next) => { const locale = localeDescriptors.find((item) => item.tag === next); if (locale) save({locale:locale.tag}); }}>
              <Globe2 /><span>{localeDescriptor(value.locale).nativeName}</span>
            </ChoiceMenu></SettingsRow>
          </SettingsGroup> : current.id === 'delivery' ? delivery && <DeliverySettings model={delivery}
            onShowFolder={() => { requestedFocus.current = 'capture'; setSection('capture'); }} /> :
            capture && <CaptureSettingsForm section={current.id} model={capture} />}
          {failed && <p role="alert" className="settings-preference-error error">{t('web-preferences-failed')}</p>}
          {children}
        </div>
      </section>
    </div>
    {preview && <footer>{t('web-sandbox-note')}</footer>}
  </main>;
}
