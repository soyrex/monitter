// Cookies span ports. Keep credentials in origin-scoped storage and save
// only a hint about which existing connection the browser should restore.
function cookieName() {
  return 'monitter-pairing-' + (location.port || (location.protocol === 'https:' ? '443' : '80'));
}

export function pairingMode() {
  try {
    const prefix = cookieName() + '=';
    return document.cookie.split(';').map(s => s.trim()).find(s => s.startsWith(prefix))?.slice(prefix.length);
  } catch { return undefined; }
}

export function rememberPairing(mode: 'owner' | 'lan' | null) {
  try {
    const secure = location.protocol === 'https:' ? '; Secure' : '';
    document.cookie = `${cookieName()}=${mode ?? ''}; Path=/; Max-Age=${mode ? 2592000 : 0}; SameSite=Strict${secure}`;
  } catch { /* Storage restrictions should not interrupt this session. */ }
  if (mode !== 'lan') {
    try {
      if (mode) localStorage.setItem('monitter-owner-pairing','1');
      else localStorage.removeItem('monitter-owner-pairing');
    } catch { /* The cookie may still be available. */ }
  }
}

export function pairingRoute(path: string) {
  return path + (new URLSearchParams(location.search).get('dashboard') === '1' ? '&dashboard=1' : '');
}
