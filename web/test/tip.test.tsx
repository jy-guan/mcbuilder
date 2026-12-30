// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, expect, it } from 'vitest';
import { TipProvider, useTip } from '../src/components/Tip.tsx';

function Mark() {
  const tip = useTip();
  return (
    <div role="img" tabIndex={0} {...tip('about it')}>
      mark
    </div>
  );
}

beforeEach(() => {
  render(
    <TipProvider>
      <Mark />
    </TipProvider>,
  );
});
afterEach(cleanup);

it('keeps the tooltip of a focused mark while the page scrolls', () => {
  const mark = screen.getByRole('img');
  act(() => mark.focus());
  // Focus on a mark that is out of sight scrolls to it, after the tooltip is there.
  fireEvent.scroll(window);
  expect(screen.getByRole('tooltip').textContent).toBe('about it');
  fireEvent.keyDown(window, { key: 'Escape' });
  expect(screen.queryByRole('tooltip')).toBeNull();
});

it('hides the tooltip of a mark under the pointer when the page scrolls', () => {
  fireEvent.pointerEnter(screen.getByRole('img'));
  expect(screen.getByRole('tooltip')).toBeTruthy();
  fireEvent.scroll(window);
  expect(screen.queryByRole('tooltip')).toBeNull();
});
