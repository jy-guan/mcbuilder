import { useCallback, useMemo, useSyncExternalStore } from 'react';
import { formatHash, parseHash, type View } from './hash.ts';

const CHANGED = 'mcbuilder:view';

function subscribe(changed: () => void): () => void {
  window.addEventListener('hashchange', changed);
  window.addEventListener(CHANGED, changed);
  return () => {
    window.removeEventListener('hashchange', changed);
    window.removeEventListener(CHANGED, changed);
  };
}

/** What the address says, and a way to change it. */
export function useView() {
  const hash = useSyncExternalStore(subscribe, () => window.location.hash);
  const view = useMemo(() => parseHash(hash), [hash]);
  /** With `replace`, going back does not undo it. */
  const show = useCallback((change: Partial<View>, replace = false) => {
    const next = formatHash({ ...parseHash(window.location.hash), ...change });
    if (replace) {
      window.history.replaceState(null, '', next);
      window.dispatchEvent(new Event(CHANGED));
    } else {
      window.location.hash = next;
    }
  }, []);
  return { view, show };
}
