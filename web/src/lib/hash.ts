/** What the address says is being looked at. */
export interface View {
  page: 'overview' | 'metrics' | 'choices' | 'combos';
  /** `null` for the first. */
  metric: string | null;
  /** A key made by `partKey`. */
  part: string;
  /** The choice node looked at; `null` for the first. */
  node: string | null;
  /** What its options are compared by; `null` for the first. */
  measure: string | null;
  /** The policies chosen in the settings; `null` if the address does not say. */
  policies: string[] | null;
}

export function parseHash(hash: string): View {
  const text = hash.replace(/^#\/?/, '');
  const at = text.indexOf('?');
  const page = at < 0 ? text : text.slice(0, at);
  const query = new URLSearchParams(at < 0 ? '' : text.slice(at + 1));
  const policies = query.getAll('policy');
  return {
    page: page === 'metrics' || page === 'choices' || page === 'combos' ? page : 'overview',
    metric: query.get('metric'),
    part: query.get('part') ?? 'all',
    node: query.get('node'),
    measure: query.get('measure'),
    // An empty one says that all are chosen.
    policies: query.has('policy') ? policies.filter((name) => name !== '') : null,
  };
}

export function formatHash(view: View): string {
  const query = new URLSearchParams();
  if (view.metric !== null) query.set('metric', view.metric);
  if (view.part !== 'all') query.set('part', view.part);
  if (view.node !== null) query.set('node', view.node);
  if (view.measure !== null) query.set('measure', view.measure);
  if (view.policies !== null) {
    for (const name of view.policies.length > 0 ? view.policies : ['']) {
      query.append('policy', name);
    }
  }
  const text = query.toString();
  return `#/${view.page}${text === '' ? '' : `?${text}`}`;
}
