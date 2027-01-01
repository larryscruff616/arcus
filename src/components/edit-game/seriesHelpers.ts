import { compareNamesAZ } from '../../lib/format';
import type { Series } from '../../types/arcus';
import type { CollectionPickerItem } from './PortalDropdown';

export function normalizeDateInputValue(raw: string | null | undefined): string {
  const t = raw?.trim() ?? '';
  const m = /^(\d{4})(?:-(\d{2})(?:-(\d{2}))?)?$/.exec(t) ?? /^(\d{4})-(\d{2})-(\d{2})/.exec(t);
  return m ? `${m[1]}-${m[2] ?? '01'}-${m[3] ?? '01'}` : '';
}

export function findRootSeriesId(
  seriesId: string,
  seriesById: Map<string, { id: string; parent_series_id: string | null }>
): string {
  let cur = seriesId;
  const visited = new Set<string>();
  while (cur && !visited.has(cur)) {
    visited.add(cur);
    const parent = seriesById.get(cur)?.parent_series_id;
    if (!parent || !seriesById.has(parent)) break;
    cur = parent;
  }
  return cur;
}

export function getDescendantSubSeriesItems(series: Series[], mainSeriesId: string): CollectionPickerItem[] {
  if (!mainSeriesId || mainSeriesId === '__unchanged__') return [];
  const byId = new Map(series.map((s) => [s.id, s]));
  const isDescendant = (id: string): boolean => {
    const visited = new Set<string>([id]);
    let cur = byId.get(id)?.parent_series_id ?? null;
    while (cur && !visited.has(cur)) {
      if (cur === mainSeriesId) return true;
      visited.add(cur);
      cur = byId.get(cur)?.parent_series_id ?? null;
    }
    return false;
  };
  return series.filter((s) => isDescendant(s.id)).sort((a, b) => compareNamesAZ(a.name, b.name)).map((s) => ({ id: s.id, label: s.name }));
}
