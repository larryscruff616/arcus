import { useMemo, useState } from 'react';
import { Check, Loader2, Plus, Search } from 'lucide-react';
import { toSmartTitleCase } from '../lib/format';

export interface CollectionPickerItem {
  id: string;
  label: string;
  isSub?: boolean;
  parentLabel?: string;
  disabled?: boolean;
  badge?: string;
}

export interface CollectionPickerProps {
  items: CollectionPickerItem[];
  placeholder: string;
  selectedId?: string | null;
  selectedIds?: string[];
  multiSelect?: boolean;
  showStandalone?: boolean;
  standaloneLabel?: string;
  onSelectStandalone?: () => void;
  standaloneActive?: boolean;
  showUnchanged?: boolean;
  unchangedLabel?: string;
  onSelectUnchanged?: () => void;
  unchangedActive?: boolean;
  onSelect: (id: string) => void;
  onCreate?: (name: string) => void | Promise<void>;
  emptyLabel?: string;
  autoFocusSearch?: boolean;
  className?: string;
  listClassName?: string;
}

export function CollectionPicker({
  items,
  placeholder,
  selectedId,
  selectedIds,
  multiSelect = false,
  showStandalone = false,
  standaloneLabel = 'None / Standalone',
  onSelectStandalone,
  standaloneActive = false,
  showUnchanged = false,
  unchangedLabel = 'Keep Unchanged (Mixed)',
  onSelectUnchanged,
  unchangedActive = false,
  onSelect,
  onCreate,
  emptyLabel = 'No items found',
  autoFocusSearch = false,
  className = '',
  listClassName = 'max-h-56',
}: CollectionPickerProps) {
  const [query, setQuery] = useState('');
  const [creating, setCreating] = useState(false);

  const trimmed = query.trim();
  const formattedCreateName = toSmartTitleCase(trimmed);
  const normalizedQuery = trimmed.toLowerCase();

  const exactMatch = useMemo(() => {
    if (!normalizedQuery) return undefined;
    const withCollectionSuffix = normalizedQuery.endsWith(' collection')
      ? normalizedQuery
      : `${normalizedQuery} collection`;
    return items.find((item) => {
      const normalizedLabel = item.label.trim().toLowerCase();
      return normalizedLabel === normalizedQuery || normalizedLabel === withCollectionSuffix;
    });
  }, [items, normalizedQuery]);

  const filteredItems = useMemo(() => {
    if (!normalizedQuery) return items;
    return items.filter((item) => {
      if (item.label.toLowerCase().includes(normalizedQuery)) return true;
      if (item.parentLabel && item.parentLabel.toLowerCase().includes(normalizedQuery)) return true;
      return false;
    });
  }, [items, normalizedQuery]);

  const canCreate = Boolean(onCreate && trimmed && !exactMatch && !creating);

  const isSelected = (id: string): boolean => {
    if (selectedIds) return selectedIds.includes(id);
    if (selectedId !== undefined && selectedId !== null) return selectedId === id;
    return false;
  };

  const handleCreate = async () => {
    if (!onCreate || !trimmed || exactMatch || creating) return;
    setCreating(true);
    try {
      await onCreate(formattedCreateName);
      setQuery('');
    } finally {
      setCreating(false);
    }
  };

  const handleKeyDown = (e: React.KeyboardEvent<HTMLInputElement>) => {
    if (e.key === 'Enter') {
      e.preventDefault();
      e.stopPropagation();
      if (exactMatch) {
        if (!exactMatch.disabled) {
          onSelect(exactMatch.id);
        }
      } else if (canCreate) {
        void handleCreate();
      }
    }
  };

  return (
    <div
      className={`flex flex-col overflow-hidden rounded-none border border-white/12 bg-[#161B26] p-1.5 shadow-2xl ${className}`}
      onMouseDown={(e) => e.stopPropagation()}
      onClick={(e) => e.stopPropagation()}
    >
      {/* Top live search-or-create bar */}
      <div className="mb-1 flex items-center gap-1 border-b border-white/8 px-0.5 pb-1.5">
        <div className="relative flex min-w-0 flex-1 items-center">
          <Search className="pointer-events-none absolute left-2 h-3 w-3 text-slate-500" />
          <input
            type="text"
            autoFocus={autoFocusSearch}
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            onKeyDown={handleKeyDown}
            placeholder={placeholder}
            className="min-w-0 flex-1 rounded-none border border-white/10 bg-[#0E1015] py-1 pr-2 pl-6.5 text-xs text-slate-100 placeholder-slate-500 outline-none focus:border-[#06C8C8]/60 select-text"
          />
        </div>
        {onCreate && (
          <button
            type="button"
            disabled={!canCreate}
            onClick={() => void handleCreate()}
            title={
              exactMatch
                ? 'Already exists'
                : trimmed
                ? `Create "${formattedCreateName}"`
                : 'Type a name to create'
            }
            className="flex h-[26px] w-[26px] shrink-0 items-center justify-center rounded-none bg-[#06C8C8] text-[#081214] transition-colors hover:bg-[#1ADADA] disabled:cursor-not-allowed disabled:opacity-35"
          >
            {creating ? (
              <Loader2 className="h-3.5 w-3.5 animate-spin" />
            ) : (
              <Plus className="h-3.5 w-3.5" />
            )}
          </button>
        )}
      </div>
      {trimmed && exactMatch && (
        <div className="mb-1 truncate px-1.5 text-[10px] text-slate-400">
          Matches existing &ldquo;{exactMatch.label}&rdquo; below
        </div>
      )}

      {/* Scrollable option list */}
      <div className={`overflow-y-auto ${listClassName}`}>
        {showUnchanged && onSelectUnchanged && (
          <button
            type="button"
            onClick={onSelectUnchanged}
            className={`flex w-full items-center justify-between gap-2 rounded-none px-2.5 py-1.5 text-left text-xs transition-colors ${
              unchangedActive
                ? 'bg-[#06C8C8]/12 text-[#2DD4BF]'
                : 'text-slate-300 hover:bg-white/6'
            }`}
          >
            <span className="truncate">{unchangedLabel}</span>
            {unchangedActive && <Check className="h-3.5 w-3.5 shrink-0 text-[#06C8C8]" />}
          </button>
        )}

        {showStandalone && onSelectStandalone && (
          <button
            type="button"
            onClick={onSelectStandalone}
            className={`flex w-full items-center justify-between gap-2 rounded-none px-2.5 py-1.5 text-left text-xs transition-colors ${
              standaloneActive
                ? 'bg-[#06C8C8]/12 text-[#2DD4BF]'
                : 'text-slate-300 hover:bg-white/6'
            }`}
          >
            <span className="truncate">{standaloneLabel}</span>
            {standaloneActive && <Check className="h-3.5 w-3.5 shrink-0 text-[#06C8C8]" />}
          </button>
        )}

        {filteredItems.length === 0 ? (
          <div className="px-2.5 py-2 text-center text-[11px] text-slate-500">
            {trimmed && onCreate && !exactMatch
              ? `Press + or Enter to create "${formattedCreateName}"`
              : emptyLabel}
          </div>
        ) : (
          filteredItems.map((item) => {
            const active = isSelected(item.id);
            const disabled = Boolean(item.disabled);
            return (
              <button
                key={item.id}
                type="button"
                disabled={disabled}
                onClick={() => !disabled && onSelect(item.id)}
                className={`flex w-full items-center justify-between gap-2 rounded-none px-2.5 py-1.5 text-left text-xs transition-colors ${
                  item.isSub ? 'pl-5' : ''
                } ${
                  disabled
                    ? 'cursor-not-allowed text-slate-500'
                    : active
                    ? 'bg-[#06C8C8]/12 text-[#2DD4BF]'
                    : 'text-slate-200 hover:bg-white/6'
                }`}
              >
                <span className="flex min-w-0 items-center gap-2">
                  {multiSelect && (
                    <span
                      className={`flex h-4 w-4 shrink-0 items-center justify-center rounded-none border ${
                        disabled
                          ? 'border-white/10 bg-white/[0.03]'
                          : active
                          ? 'border-[#06C8C8] bg-[#06C8C8] text-[#081214]'
                          : 'border-white/20 bg-[#0E1015]'
                      }`}
                    >
                      {active && !disabled && <Check className="h-3 w-3 stroke-[3]" />}
                    </span>
                  )}
                  <span className="truncate">
                    {item.isSub ? `↳ ${item.label}` : item.label}
                  </span>
                </span>
                {item.badge ? (
                  <span className="shrink-0 rounded-none border border-[#06C8C8]/30 bg-[#06C8C8]/10 px-1.5 py-0.5 text-[10px] font-medium text-[#2DD4BF]/80">
                    {item.badge}
                  </span>
                ) : (
                  !multiSelect &&
                  active && <Check className="h-3.5 w-3.5 shrink-0 text-[#06C8C8]" />
                )}
              </button>
            );
          })
        )}
      </div>
    </div>
  );
}
