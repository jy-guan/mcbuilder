// One tooltip for every mark, shown on hover and on keyboard focus. A chart can
// have thousands of marks, so they do not each have their own.

import {
  createContext,
  useContext,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
  type SyntheticEvent,
} from 'react';

interface Shown {
  text: string;
  x: number;
  y: number;
}

const Context = createContext<(tip: Shown | null) => void>(() => {});

export function TipProvider({ children }: { children: ReactNode }) {
  const [tip, setTip] = useState<Shown | null>(null);
  const box = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (tip === null) return;
    const hide = () => setTip(null);
    const key = (event: KeyboardEvent) => event.key === 'Escape' && hide();
    window.addEventListener('scroll', hide, true);
    window.addEventListener('keydown', key);
    return () => {
      window.removeEventListener('scroll', hide, true);
      window.removeEventListener('keydown', key);
    };
  }, [tip]);

  // Kept within the window.
  useLayoutEffect(() => {
    const element = box.current;
    if (element === null || tip === null) return;
    const { width, height } = element.getBoundingClientRect();
    const most = document.documentElement.clientWidth - width - 4;
    element.style.left = `${Math.max(4, Math.min(tip.x - width / 2, most))}px`;
    element.style.top = `${tip.y - height - 6 < 4 ? tip.y + 24 : tip.y - height - 6}px`;
  }, [tip]);

  return (
    <Context.Provider value={setTip}>
      {children}
      {tip && (
        <div className="tip" role="tooltip" ref={box}>
          {tip.text}
        </div>
      )}
    </Context.Provider>
  );
}

/** The props that give a mark its tooltip. */
export function useTip() {
  const show = useContext(Context);
  return useMemo(
    () => (text: string) => {
      const on = (event: SyntheticEvent<Element>) => {
        const at = event.currentTarget.getBoundingClientRect();
        show({ text, x: at.left + at.width / 2, y: at.top });
      };
      const off = () => show(null);
      return { onPointerEnter: on, onPointerLeave: off, onFocus: on, onBlur: off };
    },
    [show],
  );
}
