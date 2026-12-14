import { writable } from 'svelte/store';
import type { AppThemePalette } from './app-theme';
import { contrastForeground } from './accent-contrast';

type Appearance = { palette: AppThemePalette; dark: boolean; scale: number; motion: boolean; controlRadius?: number };
export const desktopAppearance = writable<Appearance | null>(null);

// The LAN host publishes only colors, scale, motion and control radius. Never import arbitrary CSS.
export function followDesktop() {
  let previous = '';
  let pending = false;
  const controller = new AbortController();
  async function refresh() {
    if (pending || document.hidden) return;
    pending = true;
    try {
      const response = await fetch('/desktop-appearance.json', {
        cache: 'no-store', credentials: 'omit', signal: controller.signal
      });
      if (!response.ok) return;
      const data: Appearance = await response.json();
      const colors = ['paper','sidebar','panel','line','soft','code','ink','muted','accent'] as const;
      if (typeof data?.dark !== 'boolean' || typeof data.motion !== 'boolean' ||
          !Number.isInteger(data.scale) || data.scale < 50 || data.scale > 300 ||
          !colors.every(k => typeof data.palette?.[k] === 'string' && /^#[0-9a-f]{6}$/i.test(data.palette[k]))) return;
      if (typeof data.controlRadius !== 'number' || !Number.isFinite(data.controlRadius) || data.controlRadius < 0)
        delete data.controlRadius;
      const key = JSON.stringify(data);
      if (controller.signal.aborted || previous === key) return;
      previous = key;
      const root = document.documentElement;
      root.dataset.theme = data.dark ? 'dark' : 'light';
      for (const k of colors) root.style.setProperty('--desktop-'+k,data.palette[k]);
      root.style.setProperty('--desktop-on-accent',contrastForeground(data.palette.accent));
      desktopAppearance.set(data);
    } catch { /* Older hosts and temporary disconnects retain the existing appearance. */ }
    finally { pending = false; }
  }
  void refresh();
  const timer = setInterval(refresh, 5000);
  document.addEventListener('visibilitychange',refresh);
  return () => {
    controller.abort();
    clearInterval(timer);
    document.removeEventListener('visibilitychange',refresh);
  };
}
