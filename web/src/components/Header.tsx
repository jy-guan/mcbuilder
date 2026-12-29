import { SegmentedControl, useMantineColorScheme, type MantineColorScheme } from '@mantine/core';
import { formatHash, type View } from '../lib/hash.ts';

export function Header({ name, view }: { name: string; view: View }) {
  const { colorScheme, setColorScheme } = useMantineColorScheme();
  const link = (page: View['page'], label: string) => (
    <a
      href={formatHash({ ...view, page })}
      aria-current={view.page === page ? 'page' : undefined}
    >
      {label}
    </a>
  );
  return (
    <header>
      <h1 title={name}>{name}</h1>
      <nav aria-label="Pages">
        {link('overview', 'Overview')}
        {link('metrics', 'Metrics')}
        {link('choices', 'Choices')}
        {link('combos', 'Combos')}
        {link('tree', 'Tree')}
      </nav>
      <SegmentedControl
        aria-label="Colours"
        size="xs"
        value={colorScheme}
        onChange={(value) => setColorScheme(value as MantineColorScheme)}
        data={[
          { value: 'light', label: 'Light' },
          { value: 'dark', label: 'Dark' },
          { value: 'auto', label: 'Auto' },
        ]}
      />
    </header>
  );
}
