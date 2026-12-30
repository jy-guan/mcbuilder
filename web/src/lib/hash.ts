/** What the address says is being looked at. */
export interface View {
  page: 'overview' | 'metrics' | 'choices' | 'combos' | 'tree';
  /** `null` for the first. */
  metric: string | null;
  /** A key made by `partKey`. */
  part: string;
  /** The viewed choice node. `null` for the first. */
  node: string | null;
  /** The measure for the comparison of its options. `null` for the first. */
  measure: string | null;
  /** The policies in the settings. `null` if the address does not say. */
  policies: string[] | null;
  /** The unfolded graphs in the tree. `null` if the address does not say. */
  unfold: string[] | null;
  /** The pinned paths of the tree, as text, in the order pinned. */
  pins: string[];
}

export function parseHash(hash: string): View {
  const text = hash.replace(/^#\/?/, '');
  const at = text.indexOf('?');
  const page = at < 0 ? text : text.slice(0, at);
  const query = new URLSearchParams(at < 0 ? '' : text.slice(at + 1));
  // An empty one says that all are chosen, or for graphs that none is.
  const list = (name: string) =>
    query.has(name) ? query.getAll(name).filter((value) => value !== '') : null;
  const pages = ['metrics', 'choices', 'combos', 'tree'] as const;
  return {
    page: pages.find((known) => known === page) ?? 'overview',
    metric: query.get('metric'),
    part: query.get('part') ?? 'all',
    node: query.get('node'),
    measure: query.get('measure'),
    policies: list('policy'),
    unfold: list('unfold'),
    pins: query.getAll('pin').filter((pin) => pin !== ''),
  };
}

export function formatHash(view: View): string {
  const query = new URLSearchParams();
  if (view.metric !== null) query.set('metric', view.metric);
  if (view.part !== 'all') query.set('part', view.part);
  if (view.node !== null) query.set('node', view.node);
  if (view.measure !== null) query.set('measure', view.measure);
  const list = (name: string, values: string[] | null) => {
    if (values === null) return;
    for (const value of values.length > 0 ? values : ['']) query.append(name, value);
  };
  list('policy', view.policies);
  list('unfold', view.unfold);
  for (const pin of view.pins) query.append('pin', pin);
  const text = query.toString();
  return `#/${view.page}${text === '' ? '' : `?${text}`}`;
}
