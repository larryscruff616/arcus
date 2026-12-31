import { useEffect, useMemo, useRef, useState } from 'react';
import { AlertTriangle, Check, ChevronDown, ChevronRight, Loader2, Plus, RotateCcw, Trash2, X } from 'lucide-react';
import { InlineConfirmActions } from '../../components/ui/SettingsPrimitives';
import { useArcus } from '../../store/ArcusStore';
import { arcusApi } from '../../lib/api';
import type { EmulatorPreset, GenerationRule } from '../../types/arcus';
import {
  DEFAULT_GENERATIONS,
  formatIsoToDDMMYYYY,
  getGenerationRangeLabel,
  parseDDMMYYYYToIso,
  toSmartTitleCase,
} from '../../lib/format';
import { CLS_BTN, CLS_BTN_PRIMARY, CLS_LABEL, TabHeader } from './shared';
import type { GenerationsTabProps } from './types';

function omitKey<T>(map: Record<string, T>, key: string): Record<string, T> {
  if (!(key in map)) return map;
  const copy = { ...map };
  delete copy[key];
  return copy;
}

function buildDateDrafts(rules: GenerationRule[]): Record<string, string> {
  const map: Record<string, string> = {};
  for (const g of rules) map[g.id] = formatIsoToDDMMYYYY(g.start_date);
  return map;
}

export function GenerationsTab({ onRegisterAfterRestore }: GenerationsTabProps) {
  const { settings, updateSettingsNow, pushToast } = useArcus();
  const [presets, setPresets] = useState<EmulatorPreset[]>([]);

  useEffect(() => {
    void arcusApi
      .listEmulatorPresets()
      .then((db) => setPresets(db.emulators ?? []))
      .catch(() => {});
  }, []);

  const platformSuggestions = useMemo(() => {
    const set = new Set<string>();
    for (const g of settings.generations) {
      for (const p of g.platforms) if (p.trim()) set.add(p.trim());
    }
    for (const preset of presets) {
      for (const p of preset.platforms) if (p.trim()) set.add(p.trim());
    }
    return Array.from(set).sort((a, b) => a.localeCompare(b, undefined, { sensitivity: 'base' }));
  }, [settings.generations, presets]);

  const [genDraft, setGenDraft] = useState<GenerationRule[]>(() =>
    settings.generations.map((g) => ({ ...g, platforms: [...g.platforms] }))
  );
  const [genDateDrafts, setGenDateDrafts] = useState<Record<string, string>>(() =>
    buildDateDrafts(settings.generations)
  );
  const [genDateErrors, setGenDateErrors] = useState<Record<string, string>>({});
  const [newPlatformInputs, setNewPlatformInputs] = useState<Record<string, string>>({});
  const [savingGenerations, setSavingGenerations] = useState(false);
  const [genDirty, setGenDirty] = useState(false);
  const [expandedGens, setExpandedGens] = useState<Record<string, boolean>>({});
  const genDirtyRef = useRef(false);

  useEffect(() => {
    if (genDirtyRef.current) return;
    setGenDraft(settings.generations.map((g) => ({ ...g, platforms: [...g.platforms] })));
    setGenDateDrafts(buildDateDrafts(settings.generations));
    setGenDateErrors({});
  }, [settings.generations]);

  const markGenDirty = () => {
    genDirtyRef.current = true;
    setGenDirty(true);
  };

  const handleGenDateChange = (id: string, raw: string) => {
    setGenDateDrafts((prev) => ({ ...prev, [id]: raw }));
    markGenDirty();
    const parsed = parseDDMMYYYYToIso(raw);
    if (parsed) {
      setGenDateErrors((prev) => omitKey(prev, id));
      setGenDraft((prev) => prev.map((g) => (g.id === id ? { ...g, start_date: parsed } : g)));
    } else {
      setGenDateErrors((prev) => ({ ...prev, [id]: 'Use DD/MM/YYYY format' }));
    }
  };

  const handleAddGenPlatform = (id: string) => {
    const raw = (newPlatformInputs[id] ?? '').trim();
    if (!raw) return;
    setGenDraft((prev) =>
      prev.map((g) =>
        g.id !== id || g.platforms.some((p) => p.toLowerCase() === raw.toLowerCase())
          ? g
          : { ...g, platforms: [...g.platforms, raw] }
      )
    );
    setNewPlatformInputs((prev) => ({ ...prev, [id]: '' }));
    markGenDirty();
  };

  const handleRemoveGenPlatform = (id: string, platform: string) => {
    setGenDraft((prev) =>
      prev.map((g) =>
        g.id === id ? { ...g, platforms: g.platforms.filter((p) => p !== platform) } : g
      )
    );
    markGenDirty();
  };

  const allGensExpanded = genDraft.length > 0 && genDraft.every((g) => Boolean(expandedGens[g.id]));
  const handleToggleAllGens = () => {
    if (allGensExpanded) {
      setExpandedGens({});
    } else {
      const next: Record<string, boolean> = {};
      for (const g of genDraft) next[g.id] = true;
      setExpandedGens(next);
    }
  };

  const handleAddCustomGeneration = () => {
    const usedDates = new Set<string>();
    for (const g of genDraft) {
      const parsed = genDateDrafts[g.id] ? parseDDMMYYYYToIso(genDateDrafts[g.id]) : g.start_date;
      if (parsed) usedDates.add(parsed);
      else if (g.start_date) usedDates.add(g.start_date);
    }
    const cursor = new Date();
    let candidateIso = cursor.toISOString().slice(0, 10);
    while (usedDates.has(candidateIso)) {
      cursor.setUTCDate(cursor.getUTCDate() + 1);
      candidateIso = cursor.toISOString().slice(0, 10);
    }
    const id = `gen-custom-${Date.now()}`;
    setGenDraft((prev) => [
      ...prev,
      { id, name: `Generation ${prev.length + 1}`, start_date: candidateIso, platforms: [], is_custom: true },
    ]);
    setGenDateDrafts((prev) => ({ ...prev, [id]: formatIsoToDDMMYYYY(candidateIso) }));
    setExpandedGens((prev) => ({ ...prev, [id]: true }));
    markGenDirty();
  };

  const handleDeleteGeneration = (id: string) => {
    setGenDraft((prev) => prev.filter((g) => g.id !== id));
    setGenDateDrafts((prev) => omitKey(prev, id));
    setGenDateErrors((prev) => omitKey(prev, id));
    setNewPlatformInputs((prev) => omitKey(prev, id));
    setExpandedGens((prev) => omitKey(prev, id));
    markGenDirty();
  };

  const handleResetGenerations = () => {
    const defaults = DEFAULT_GENERATIONS.map((g) => ({ ...g, platforms: [...g.platforms] }));
    setGenDraft(defaults);
    setGenDateDrafts(buildDateDrafts(defaults));
    setGenDateErrors({});
    setNewPlatformInputs({});
    markGenDirty();
    pushToast('Loaded default generations — click Save & Re-apply to persist', 'info');
  };

  const handleSaveGenerations = async () => {
    const errors: Record<string, string> = {};
    const emptyNameIds: string[] = [];
    const nextRules: GenerationRule[] = [];
    const dateToIds = new Map<string, string[]>();
    for (const g of genDraft) {
      const trimmedName = toSmartTitleCase(g.name).trim();
      if (!trimmedName) emptyNameIds.push(g.id);
      const iso = parseDDMMYYYYToIso(genDateDrafts[g.id] ?? formatIsoToDDMMYYYY(g.start_date));
      if (!iso) {
        errors[g.id] = 'Invalid date — use DD/MM/YYYY';
      } else {
        dateToIds.set(iso, [...(dateToIds.get(iso) ?? []), g.id]);
        if (trimmedName) nextRules.push({ ...g, name: trimmedName, start_date: iso });
      }
    }
    let hasDuplicateDate = false;
    for (const ids of dateToIds.values()) {
      if (ids.length > 1) {
        hasDuplicateDate = true;
        for (const id of ids) errors[id] = 'Duplicate start date — each generation must be unique';
      }
    }
    if (emptyNameIds.length > 0 || Object.keys(errors).length > 0) {
      setGenDateErrors(errors);
      setExpandedGens((prev) => {
        const next = { ...prev };
        for (const id of [...Object.keys(errors), ...emptyNameIds]) next[id] = true;
        return next;
      });
      pushToast(
        emptyNameIds.length > 0
          ? 'Generation name cannot be empty'
          : hasDuplicateDate
            ? 'Each generation must have a unique start date before saving'
            : 'Fix invalid generation start dates (DD/MM/YYYY) before saving',
        'error'
      );
      return;
    }
    setGenDateErrors({});
    setSavingGenerations(true);
    try {
      await updateSettingsNow({ generations: nextRules });
      genDirtyRef.current = false;
      setGenDirty(false);
    } catch {
      /* toasted in ArcusStore */
    } finally {
      setSavingGenerations(false);
    }
  };

  useEffect(() => {
    onRegisterAfterRestore(() => {
      genDirtyRef.current = false;
      setGenDirty(false);
    });
  }, [onRegisterAfterRestore]);

  return (
    <>
      <TabHeader
        title="Generations"
        description="PC games map automatically by release date; emulated ROMs map by console platform. Manual overrides in Edit Game are preserved."
        actions={
          <>
            <button type="button" onClick={handleToggleAllGens} className={CLS_BTN}>
              {allGensExpanded ? (
                <ChevronDown className="h-3.5 w-3.5 text-slate-400" />
              ) : (
                <ChevronRight className="h-3.5 w-3.5 text-slate-400" />
              )}
              {allGensExpanded ? 'Collapse All' : 'Expand All'}
            </button>
            <button type="button" onClick={handleResetGenerations} className={CLS_BTN}>
              <RotateCcw className="h-3.5 w-3.5" />
              Reset Defaults
            </button>
            <button type="button" onClick={handleAddCustomGeneration} className={CLS_BTN}>
              <Plus className="h-3.5 w-3.5 text-[#06C8C8]" />
              Add Generation
            </button>
            {genDirty && (
              <span className="rounded-none border border-amber-400/30 bg-amber-400/10 px-2 py-0.5 text-[10px] font-medium text-amber-300">
                Unsaved changes
              </span>
            )}
            <button
              type="button"
              disabled={savingGenerations || !genDirty}
              onClick={() => void handleSaveGenerations()}
              className={CLS_BTN_PRIMARY}
            >
              {savingGenerations ? <Loader2 className="h-3.5 w-3.5 animate-spin" /> : <Check className="h-3.5 w-3.5" />}
              Save &amp; Re-apply
            </button>
          </>
        }
      />

      <datalist id="arcus-gen-platform-suggestions">
        {platformSuggestions.map((plat) => (
          <option key={plat} value={plat} />
        ))}
      </datalist>

      <div className="space-y-2.5">
        {genDraft.map((g) => {
          const dateError = genDateErrors[g.id];
          const rawDate = genDateDrafts[g.id] ?? formatIsoToDDMMYYYY(g.start_date);
          const rangeLabel = getGenerationRangeLabel(g, genDraft);
          const addInput = newPlatformInputs[g.id] ?? '';
          const isExpanded = Boolean(expandedGens[g.id]);

          return (
            <section
              key={g.id}
              className={`overflow-hidden rounded-none border bg-[#161B26] transition-colors ${
                dateError ? 'border-rose-500/50' : 'border-white/[0.08]'
              }`}
            >
              <div className="flex items-center gap-2 px-2.5 py-1">
                <button
                  type="button"
                  onClick={() => setExpandedGens((prev) => ({ ...prev, [g.id]: !prev[g.id] }))}
                  aria-expanded={isExpanded}
                  className="flex min-w-0 flex-1 flex-wrap items-center gap-2.5 text-left"
                >
                  {isExpanded ? (
                    <ChevronDown className="h-3.5 w-3.5 shrink-0 text-slate-400" />
                  ) : (
                    <ChevronRight className="h-3.5 w-3.5 shrink-0 text-slate-400" />
                  )}
                  <span className="truncate text-[12px] font-semibold text-slate-100">
                    {g.name || 'Unnamed generation'}
                  </span>
                  <span className="inline-flex items-center rounded-none border border-[#06C8C8]/25 bg-[#06C8C8]/10 px-2 py-0.5 font-mono text-[11px] font-medium text-[#2DD4BF]">
                    {rangeLabel}
                  </span>
                  <span className="inline-flex items-center rounded-none border border-white/10 bg-[#0E1015] px-2 py-0.5 text-[10px] font-medium text-slate-400">
                    {g.platforms.length} platform{g.platforms.length === 1 ? '' : 's'}
                  </span>
                  {dateError && (
                    <span className="inline-flex items-center gap-1 rounded-none border border-rose-500/40 bg-rose-500/15 px-2 py-0.5 text-[10px] font-medium text-rose-300">
                      <AlertTriangle className="h-3 w-3" />
                      Invalid date
                    </span>
                  )}
                </button>

                {g.is_custom && (
                  <div onClick={(e) => e.stopPropagation()} className="shrink-0">
                    <InlineConfirmActions
                      label={<Trash2 className="h-3.5 w-3.5" />}
                      buttonClassName="border-rose-500/30 bg-rose-500/10 p-1.5 text-rose-300 hover:bg-rose-500/20"
                      onConfirm={() => handleDeleteGeneration(g.id)}
                    />
                  </div>
                )}
              </div>

              {isExpanded && (
                <div className="space-y-3 border-t border-white/[0.06] px-4 pb-4 pt-3.5">
                  <div className="flex flex-wrap items-start gap-3">
                    <label className="w-44">
                      <span className={CLS_LABEL}>Name</span>
                      <input
                        id={`arcus-gen-name-${g.id}`}
                        value={g.name}
                        onChange={(e) => {
                          setGenDraft((prev) => prev.map((x) => (x.id === g.id ? { ...x, name: e.target.value } : x)));
                          markGenDirty();
                        }}
                        onBlur={() =>
                          setGenDraft((prev) =>
                            prev.map((x) => (x.id === g.id ? { ...x, name: toSmartTitleCase(x.name) } : x))
                          )
                        }
                        placeholder="e.g. Generation 1"
                        className={`w-full rounded-none border bg-[#0E1015] px-2.5 py-1 text-[12px] font-semibold text-slate-100 outline-none ${
                          !g.name.trim()
                            ? 'border-rose-500 ring-1 ring-rose-500/40'
                            : 'border-white/10 focus:border-[#06C8C8]/60'
                        }`}
                      />
                    </label>

                    <label className="w-40">
                      <span className={CLS_LABEL}>Start Date (DD/MM/YYYY)</span>
                      <input
                        id={`arcus-gen-date-${g.id}`}
                        value={rawDate}
                        onChange={(e) => handleGenDateChange(g.id, e.target.value)}
                        placeholder="DD/MM/YYYY"
                        className={`w-full rounded-none border bg-[#0E1015] px-2.5 py-1 font-mono text-[12px] text-slate-100 outline-none ${
                          dateError
                            ? 'border-rose-500 ring-1 ring-rose-500/40'
                            : 'border-white/10 focus:border-[#06C8C8]/60'
                        }`}
                      />
                      {dateError && <p className="mt-1 text-[10px] text-rose-400">{dateError}</p>}
                    </label>

                    <div className="min-w-[180px]">
                      <span className={CLS_LABEL}>PC Date Range</span>
                      <span className="inline-flex items-center rounded-none border border-[#06C8C8]/25 bg-[#06C8C8]/10 px-2.5 py-1 font-mono text-[11px] font-medium text-[#2DD4BF]">
                        {rangeLabel}
                      </span>
                    </div>
                  </div>

                  <div className="space-y-2">
                    <span className={CLS_LABEL}>Assigned Console Platforms ({g.platforms.length})</span>
                    <div className="flex flex-wrap items-center gap-1.5">
                      {g.platforms.map((plat) => (
                        <span
                          key={plat}
                          className="inline-flex items-center gap-1 rounded-none border border-white/10 bg-[#0E1015] px-2.5 py-1 text-[11px] text-slate-200"
                        >
                          {plat}
                          <button
                            type="button"
                            onClick={() => handleRemoveGenPlatform(g.id, plat)}
                            className="rounded-none p-0.5 text-slate-500 hover:bg-white/10 hover:text-rose-300"
                            title={`Remove ${plat}`}
                          >
                            <X className="h-2.5 w-2.5" />
                          </button>
                        </span>
                      ))}
                      <div className="inline-flex items-center gap-1">
                        <input
                          list="arcus-gen-platform-suggestions"
                          value={addInput}
                          onChange={(e) => setNewPlatformInputs((prev) => ({ ...prev, [g.id]: e.target.value }))}
                          onKeyDown={(e) => {
                            if (e.key === 'Enter') {
                              e.preventDefault();
                              handleAddGenPlatform(g.id);
                            }
                          }}
                          placeholder="+ Add platform"
                          className="w-36 rounded-none border border-dashed border-white/15 bg-[#0E1015] px-2.5 py-1 text-[11px] text-slate-200 placeholder-slate-500 outline-none focus:border-[#06C8C8]/60"
                        />
                        {addInput.trim() && (
                          <button
                            type="button"
                            onClick={() => handleAddGenPlatform(g.id)}
                            className="rounded-none bg-[#06C8C8]/15 px-2 py-1 text-[10px] font-semibold text-[#2DD4BF] hover:bg-[#06C8C8]/25"
                          >
                            Add
                          </button>
                        )}
                      </div>
                    </div>
                  </div>
                </div>
              )}
            </section>
          );
        })}
      </div>
    </>
  );
}
