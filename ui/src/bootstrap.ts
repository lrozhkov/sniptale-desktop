import { localeDescriptor, negotiateLocale } from './localization/formatter';
import { isDesktopRuntime, tauriPreferencesClient } from './client/tauri';
import { parsePreferences, type UiPreferences } from './client/preferences';
import { shortcutProfile } from './client/shortcuts';
import { FixturePreferencesClient } from './sandbox/preferences-client';

export const desktop = isDesktopRuntime();
// Only the browser sandbox can simulate another keyboard convention.
export const keyboard = shortcutProfile(desktop ? 'win' : new URLSearchParams(location.search).get('keyboard'));
if (desktop && location.pathname === '/') document.documentElement.dataset.captureWindow = 'true';
if (desktop && ['/result','/dialog'].includes(location.pathname)) document.documentElement.dataset.floatingWindow = 'true';

function initialAppearance(): UiPreferences {
  if (desktop && '__SNIPTALE_APPEARANCE__' in window) {
    try { return parsePreferences(window.__SNIPTALE_APPEARANCE__); }
    catch { /* The regular preferences subscription still loads the authoritative snapshot. */ }
  }
  return { locale: negotiateLocale(navigator.languages), theme: 'system' };
}

export function applyAppearance({locale, theme}: UiPreferences, dark: boolean) {
  const root = document.documentElement;
  root.dataset.theme = theme === 'system' ? dark ? 'dark' : 'light' : theme;
  root.lang = locale;
  root.dir = localeDescriptor(locale).direction;
}

export const initial = initialAppearance();
applyAppearance(initial, matchMedia('(prefers-color-scheme: dark)').matches);
export const preferences = desktop ? tauriPreferencesClient : new FixturePreferencesClient(initial, location.pathname !== '/settings');
function dispose() {
  window.removeEventListener('pagehide', dispose);
  if (preferences instanceof FixturePreferencesClient) preferences.dispose();
}
window.addEventListener('pagehide', dispose, { once: true });
if (import.meta.hot) import.meta.hot.dispose(dispose);
