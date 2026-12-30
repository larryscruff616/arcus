import { compareNamesAZ } from '../../lib/format';
import type { Series } from '../../types/arcus';
import type { CollectionPickerItem } from './PortalDropdown';

export function normalizeDateInputValue(raw: string | null | undefined): string {
  const trimmed = raw?.trim() ?? '';
  if (!trimmed) return '';
  const isoMatch = /^(\d{4})-(\d{2})-(\d{2})/.exec(trimmed);
  if (isoMatch) return `${isoMatch[1]}-${isoMatch[2]}-${isoMatch[3]}`;
  const ymMatch = /^(\d{4})-(\d{2})$/.exec(trimmed);
  if (ymMatch) return `${ymMatch[1]}-${ymMatch[2]}-01`;
  const yMatch = /^(\d{4})$/.exec(trimmed);
  if (yMatch) return `${yMatch[1]}-01-01`;
  return '';
}

export function findRootSeriesId(
  seriesId: string,
  seriesById: Map<string, { id: string; parent_series_id: string | null }>
): string {
  let currentId = seriesId;
  const visited = new Set<string>();
  while (currentId) {
    if (visited.has(currentId)) break;
    visited.add(currentId);
    const node = seriesById.get(currentId);
    if (!node || !node.parent_series_id) break;
    if (!seriesById.has(node.parent_series_id)) break;
    currentId = node.parent_series_id;
  }
  return currentId;
}

export function getDescendantSubSeriesItems(
  series: Series[],
  mainSeriesId: string
): CollectionPickerItem[] {
  if (!mainSeriesId || mainSeriesId === '__unchanged__') return [];
  const byId = new Map(series.map((s) => [s.id, s]));
  const isDescendant = (id: string): boolean => {
    const visited = new Set<string>([id]);
    let cur = byId.get(id)?.parent_series_id ?? null;
    while (cur) {
      if (cur === mainSeriesId) return true;
      if (visited.has(cur)) return false;
      visited.add(cur);
      cur = byId.get(cur)?.parent_series_id ?? null;
    }
    return false;
  };
  return series
    .filter((s) => isDescendant(s.id))
    .sort((a, b) => compareNamesAZ(a.name, b.name))
    .map((s) => ({ id: s.id, label: s.name }));
}
