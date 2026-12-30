import type { SettingsSection } from './client/types';
import { DialogPreview } from './sandbox/dialog-preview';
import { ApplicationDialog } from './components/application-dialog';
import { CaptureResult } from './components/capture-result';
import { ResultPreview } from './sandbox/result-preview';
import { onSettingsSection, openDesktopResults, tauriPromptClient, tauriResultClient } from './client/tauri';
import { useEffect, useLayoutEffect, useState } from 'react';
import { Localization } from './localization';
import { useText } from './localization/context';
import { Sandbox } from './sandbox/app';
import { DesktopSettings } from './components/desktop-settings';
import { SettingsPreview } from './sandbox/settings-preview';
import { DesktopPanel } from './components/desktop-panel';
import { usePreferences } from './client/use-preferences';
import { closeDesktopPanel, openDesktopSettings, tauriCaptureClient, tauriSettingsClient, tauriPanelFrameClient } from './client/tauri';
import { KeyboardProfile } from './client/shortcuts';
import { applyAppearance, desktop, initial, keyboard, preferences } from './bootstrap';

function settingsAnchor(): SettingsSection | undefined {
  const section = location.hash.slice(1);
  return section === 'capture' || section === 'audio' || section === 'delivery' ? section : undefined;
}

function useSettingsNavigation() {
  const [navigation, setNavigation] = useState<{settingsSection?:SettingsSection; settingsRequest:number}>(() => {
    const section = settingsAnchor();
    return section ? {settingsSection:section, settingsRequest:0} : {settingsRequest:0};
  });
  useEffect(() => {
    if (location.pathname !== '/settings') return;
    let active = true;
    const accept = (settingsSection:SettingsSection) => {
      if (active) setNavigation((last) => ({settingsSection, settingsRequest:last.settingsRequest + 1}));
    };
    if (!desktop) {
      const navigate = () => {
        const section = settingsAnchor();
        if (section) accept(section);
      };
      window.addEventListener('hashchange', navigate);
      return () => window.removeEventListener('hashchange', navigate);
    }
    let unsubscribe: (() => void) | undefined;
    onSettingsSection(accept).then((remove) => {
      if (active) unsubscribe = remove;
      else remove();
    }, () => { /* Manual section navigation stays available. */ });
    return () => { active = false; unsubscribe?.(); };
  }, []);
  return navigation;
}

function Desktop() {
  const { t } = useText();
  if (!desktop) return <p className="desktop-required">{t('web-desktop-required')}</p>;
  return <DesktopPanel client={tauriCaptureClient} frame={tauriPanelFrameClient} openSettings={openDesktopSettings} openResults={openDesktopResults} close={closeDesktopPanel} />;
}
export function App() {
  const { value, save, failed } = usePreferences(preferences, initial);
  const navigation = useSettingsNavigation();
  const { locale, theme } = value;
  useLayoutEffect(() => {
    const media = matchMedia('(prefers-color-scheme: dark)');
    const apply = () => applyAppearance({locale, theme}, media.matches);
    apply(); media.addEventListener('change', apply);
    return () => media.removeEventListener('change', apply);
  }, [theme, locale]);
  return <KeyboardProfile value={keyboard}><Localization locale={locale}>{location.pathname === '/dialog'
    ? desktop ? <ApplicationDialog client={tauriPromptClient} /> : <DialogPreview />
    : location.pathname === '/result'
    ? desktop ? <CaptureResult client={tauriResultClient} /> : <ResultPreview />
    : location.pathname === '/settings'
    ? desktop ? <DesktopSettings {...navigation} value={value} save={save} failed={failed} client={tauriSettingsClient} /> : <SettingsPreview {...navigation} value={value} save={save} failed={failed} />
    : location.pathname === '/sandbox'
      ? <Sandbox theme={theme} setTheme={(theme) => save({ theme })} setLocale={(locale) => save({ locale })} />
      : <Desktop />}</Localization></KeyboardProfile>;
}
