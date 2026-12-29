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
  /** The mark it is about. */
  mark: Element;
  x: number;
  y: number;
}

function about(mark: Element, text: string): Shown {
  const at = mark.getBoundingClientRect();
  return { text, mark, x: at.left + at.width / 2, y: at.top };
}

const Context = createContext<(tip: Shown | null) => void>(() => {});

export function TipProvider({ children }: { children: ReactNode }) {
  const [tip, setTip] = useState<Shown | null>(null);
  const box = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (tip === null) return;
    const hide = () => setTip(null);
    // Focusing a mark can itself scroll it into view, so its tooltip goes along.
    const scrolled = () =>
      tip.mark === document.activeElement ? setTip(about(tip.mark, tip.text)) : hide();
    const key = (event: KeyboardEvent) => event.key === 'Escape' && hide();
    window.addEventListener('scroll', scrolled, true);
    window.addEventListener('keydown', key);
    return () => {
      window.removeEventListener('scroll', scrolled, true);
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
      const on = (event: SyntheticEvent<Element>) => show(about(event.currentTarget, text));
      const off = () => show(null);
      return { onPointerEnter: on, onPointerLeave: off, onFocus: on, onBlur: off };
    },
    [show],
  );
}
