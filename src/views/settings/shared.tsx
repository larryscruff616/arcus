import { type ReactNode, useEffect, useRef } from 'react';
import { Loader2, Search, X } from 'lucide-react';
import type { SyncStatus } from '../../types/arcus';
import { formatLauncherLabel } from './types';

const CLS_INPUT_BASE = 'rounded-none border border-white/10 px-2.5 py-1 outline-none focus:border-[#06C8C8]/60';
export const CLS_INPUT = `${CLS_INPUT_BASE} bg-[#0E1015] text-[12px] text-slate-100`;
export const CLS_INPUT_MONO = `${CLS_INPUT_BASE} bg-[#0E1015] font-mono text-[11px] text-slate-200`;
export const CLS_INPUT_CARD = `${CLS_INPUT_BASE} bg-[#161B26] text-[12px] text-slate-100`;
export const CLS_INPUT_CARD_MONO = `${CLS_INPUT_BASE} bg-[#161B26] font-mono text-[11px] text-slate-200`;
export const CLS_BTN =
  'inline-flex items-center gap-1.5 rounded-none border border-white/12 bg-[#1A202E] px-2.5 py-1 text-[12px] text-slate-200 hover:border-[#06C8C8]/50 disabled:cursor-not-allowed disabled:opacity-50';
export const CLS_BTN_PRIMARY =
  'inline-flex items-center gap-1.5 rounded-none bg-[#06C8C8] px-2.5 py-1 text-[12px] font-semibold text-[#081214] hover:bg-[#1ADADA] disabled:cursor-not-allowed disabled:opacity-50';
export const CLS_BTN_ACCENT =
  'inline-flex items-center gap-1.5 rounded-none border border-[#06C8C8]/40 bg-[#06C8C8]/12 font-medium text-[#2DD4BF] hover:bg-[#06C8C8]/20 disabled:cursor-not-allowed disabled:opacity-50';
export const CLS_LABEL = 'mb-1 block text-[10px] font-semibold tracking-wider text-slate-500 uppercase';

export const isSyncActive = (s: SyncStatus): boolean =>
  s.is_syncing || Object.values(s.stores).some((st) => st.is_running);

export function omitKey<T>(map: Record<string, T>, key: string): Record<string, T> {
  if (!(key in map)) return map;
  const copy = { ...map };
  delete copy[key];
  return copy;
}

/** Captures Escape on window only when this settings tab is active and no modal/confirm overlay is open. */
export function useTabEscape(active: boolean, onEscape: () => boolean) {
  const ref = useRef(onEscape);
  ref.current = onEscape;
  useEffect(() => {
    if (!active) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key !== 'Escape') return;
      if (ref.current()) {
        e.preventDefault();
        e.stopPropagation();
      }
    };
    window.addEventListener('keydown', onKeyDown, true);
    return () => window.removeEventListener('keydown', onKeyDown, true);
  }, [active]);
}

export function SearchInput({
  value, onChange, placeholder, clearLabel, autoFocus, className = 'bg-[#0E1015]', inputClassName = 'text-[12px]',
}: {
  value: string; onChange: (value: string) => void; placeholder: string;
  clearLabel?: string; autoFocus?: boolean; className?: string; inputClassName?: string;
}) {
  return (
    <div className={`flex min-w-0 items-center gap-2 rounded-none border border-white/10 px-2.5 py-1 ${className}`}>
      <Search className="h-3.5 w-3.5 shrink-0 text-slate-400" />
      <input
        autoFocus={autoFocus}
        value={value}
        onChange={(e) => onChange(e.target.value)}
        placeholder={placeholder}
        className={`min-w-0 w-full bg-transparent text-slate-100 placeholder-slate-500 outline-none ${inputClassName}`}
      />
      {value && (
        <button type="button" onClick={() => onChange('')} aria-label={clearLabel} className="text-slate-500 hover:text-slate-200">
          <X className="h-3.5 w-3.5" />
        </button>
      )}
    </div>
  );
}

export function TabHeader({ title, description, actions }: { title: string; description: string; actions?: ReactNode }) {
  return (
    <div className="flex flex-wrap items-start justify-between gap-3">
      <div>
        <h1 className="text-[15px] font-bold text-slate-100">{title}</h1>
        <p className="mt-0.5 text-[11px] text-slate-400">{description}</p>
      </div>
      {actions && <div className="flex flex-wrap items-center gap-2">{actions}</div>}
    </div>
  );
}

export function SyncProgressBanner({
  syncStatus, fallbackMessage, onCancel,
}: {
  syncStatus: SyncStatus; fallbackMessage: string; onCancel?: () => void;
}) {
  if (!syncStatus.is_syncing) return null;
  const active = Object.values(syncStatus.stores).find((s) => s.is_running);
  const msg =
    active?.detail_message ||
    (syncStatus.active_store === 'all'
      ? 'Syncing enabled stores…'
      : syncStatus.active_store
        ? `Syncing ${formatLauncherLabel(syncStatus.active_store)}…`
        : fallbackMessage);
  const cur = active?.progress_current ?? 0;
  const tot = active?.progress_total ?? 0;
  const pct = tot > 0 ? Math.min(100, Math.round((cur / tot) * 100)) : 0;
  return (
    <div className="space-y-2 rounded-none border border-[#06C8C8]/30 bg-[#06C8C8]/10 p-3">
      <div className="flex items-center justify-between gap-3 text-[12px]">
        <span className="flex min-w-0 items-center gap-2 font-medium text-[#2DD4BF]">
          <Loader2 className="h-3.5 w-3.5 shrink-0 animate-spin" />
          <span className="truncate">{msg}</span>
        </span>
        <div className="flex shrink-0 items-center gap-2.5">
          {tot > 0 && <span className="font-mono text-[11px] text-slate-300 tabular-nums">{cur} / {tot}</span>}
          {onCancel && (
            <button
              type="button"
              onClick={onCancel}
              className="flex items-center gap-1 rounded-none border border-rose-500/35 bg-rose-500/12 px-2 py-0.5 text-[11px] font-medium text-rose-300 hover:bg-rose-500/20"
            >
              <X className="h-3 w-3" />
              Cancel
            </button>
          )}
        </div>
      </div>
      {tot > 0 && (
        <div className="h-1.5 w-full overflow-hidden rounded-none bg-white/10">
          <div className="h-full rounded-none bg-[#06C8C8] transition-all duration-200" style={{ width: `${pct}%` }} />
        </div>
      )}
    </div>
  );
}
