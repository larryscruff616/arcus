import { useEffect, useMemo, useRef, useState } from 'react';
import { AlertTriangle, Check, ChevronDown, ChevronRight, Loader2, Plus, RotateCcw, Trash2, X } from 'lucide-react';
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

export function GenerationsTab({ onRegisterAfterRestore }: { onRegisterAfterRestore: (reset: () => void) => void }) {
  const {
    settings,
    updateSettingsNow,
    activeSettingsTab,
    activeModal,
    removeConfirm,
    pushToast,
  } = useArcus();

  const [presets, setPresets] = useState<EmulatorPreset[]>([]);

  useEffect(() => {
    void arcusApi
      .listEmulatorPresets()
      .then((db) => {
        setPresets(db.emulators ?? []);
      })
      .catch(() => {});
  }, []);

  const platformSuggestions = useMemo(() => {
    const set = new Set<string>();
    for (const g of settings.generations) {
      for (const p of g.platforms) {
        const trimmed = p.trim();
        if (trimmed) set.add(trimmed);
      }
    }
    for (const preset of presets) {
      for (const p of preset.platforms) {
        const trimmed = p.trim();
        if (trimmed) set.add(trimmed);
      }
    }
    return Array.from(set).sort((a, b) =>
      a.localeCompare(b, undefined, { sensitivity: 'base' })
    );
  }, [settings.generations, presets]);

  // Generations draft state
  const [genDraft, setGenDraft] = useState<GenerationRule[]>(() =>
    settings.generations.map((g) => ({ ...g, platforms: [...g.platforms] }))
  );
  const [genDateDrafts, setGenDateDrafts] = useState<Record<string, string>>(() => {
    const map: Record<string, string> = {};
    for (const g of settings.generations) {
      map[g.id] = formatIsoToDDMMYYYY(g.start_date);
    }
    return map;
  });
  const [genDateErrors, setGenDateErrors] = useState<Record<string, string>>({});
  const [newPlatformInputs, setNewPlatformInputs] = useState<Record<string, string>>({});
  const [savingGenerations, setSavingGenerations] = useState(false);
  const [genDirty, setGenDirty] = useState(false);
  const [confirmDeleteGenId, setConfirmDeleteGenId] = useState<string | null>(null);
  const [expandedGens, setExpandedGens] = useState<Record<string, boolean>>({});
  const genDirtyRef = useRef(false);

  useEffect(() => {
    if (genDirtyRef.current) return;
    setGenDraft(settings.generations.map((g) => ({ ...g, platforms: [...g.platforms] })));
    const nextDates: Record<string, string> = {};
    for (const g of settings.generations) {
      nextDates[g.id] = formatIsoToDDMMYYYY(g.start_date);
    }
    setGenDateDrafts(nextDates);
    setGenDateErrors({});
  }, [settings.generations]);

  const markGenDirty = () => {
    genDirtyRef.current = true;
    setGenDirty(true);
  };

  const handleGenNameChange = (id: string, name: string) => {
    setGenDraft((prev) => prev.map((g) => (g.id === id ? { ...g, name } : g)));
    markGenDirty();
  };

  const handleGenNameBlur = (id: string) => {
    setGenDraft((prev) =>
      prev.map((g) => (g.id === id ? { ...g, name: toSmartTitleCase(g.name) } : g))
    );
  };

  const handleGenDateChange = (id: string, raw: string) => {
    setGenDateDrafts((prev) => ({ ...prev, [id]: raw }));
    markGenDirty();
    const parsed = parseDDMMYYYYToIso(raw);
    if (parsed) {
      setGenDateErrors((prev) => {
        if (!prev[id]) return prev;
        const copy = { ...prev };
        delete copy[id];
        return copy;
      });
      setGenDraft((prev) => prev.map((g) => (g.id === id ? { ...g, start_date: parsed } : g)));
    } else {
      setGenDateErrors((prev) => ({ ...prev, [id]: 'Use DD/MM/YYYY format' }));
    }
  };

  const handleAddGenPlatform = (id: string) => {
    const raw = (newPlatformInputs[id] ?? '').trim();
    if (!raw) return;
    setGenDraft((prev) =>
      prev.map((g) => {
        if (g.id !== id) return g;
        if (g.platforms.some((p) => p.toLowerCase() === raw.toLowerCase())) return g;
        return { ...g, platforms: [...g.platforms, raw] };
      })
    );
    setNewPlatformInputs((prev) => ({ ...prev, [id]: '' }));
    markGenDirty();
  };

  const handleRemoveGenPlatform = (id: string, platform: string) => {
    setGenDraft((prev) =>
      prev.map((g) =>
        g.id === id
          ? { ...g, platforms: g.platforms.filter((p) => p !== platform) }
          : g
      )
    );
    markGenDirty();
  };

  const allGensExpanded =
    genDraft.length > 0 && genDraft.every((g) => Boolean(expandedGens[g.id]));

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
      const raw = genDateDrafts[g.id];
      const parsed = raw ? parseDDMMYYYYToIso(raw) : g.start_date;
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
    const nextNum = genDraft.length + 1;
    const newRule: GenerationRule = {
      id,
      name: `Generation ${nextNum}`,
      start_date: candidateIso,
      platforms: [],
      is_custom: true,
    };
    setGenDraft((prev) => [...prev, newRule]);
    setGenDateDrafts((prev) => ({ ...prev, [id]: formatIsoToDDMMYYYY(candidateIso) }));
    setExpandedGens((prev) => ({ ...prev, [id]: true }));
    markGenDirty();
  };

  const handleDeleteGeneration = (id: string) => {
    setGenDraft((prev) => prev.filter((g) => g.id !== id));
    setGenDateDrafts((prev) => {
      const copy = { ...prev };
      delete copy[id];
      return copy;
    });
    setGenDateErrors((prev) => {
      const copy = { ...prev };
      delete copy[id];
      return copy;
    });
    setNewPlatformInputs((prev) => {
      if (!(id in prev)) return prev;
      const copy = { ...prev };
      delete copy[id];
      return copy;
    });
    setExpandedGens((prev) => {
      if (!prev[id]) return prev;
      const copy = { ...prev };
      delete copy[id];
      return copy;
    });
    if (confirmDeleteGenId === id) {
      setConfirmDeleteGenId(null);
    }
    markGenDirty();
  };

  const handleResetGenerations = () => {
    const defaults = DEFAULT_GENERATIONS.map((g) => ({ ...g, platforms: [...g.platforms] }));
    setGenDraft(defaults);
    const nextDates: Record<string, string> = {};
    for (const g of defaults) {
      nextDates[g.id] = formatIsoToDDMMYYYY(g.start_date);
    }
    setGenDateDrafts(nextDates);
    setGenDateErrors({});
    setNewPlatformInputs({});
    setConfirmDeleteGenId(null);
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
      if (!trimmedName) {
        emptyNameIds.push(g.id);
      }
      const rawDate = genDateDrafts[g.id] ?? formatIsoToDDMMYYYY(g.start_date);
      const iso = parseDDMMYYYYToIso(rawDate);
      if (!iso) {
        errors[g.id] = 'Invalid date — use DD/MM/YYYY';
      } else {
        const list = dateToIds.get(iso) ?? [];
        list.push(g.id);
        dateToIds.set(iso, list);
        if (trimmedName) {
          nextRules.push({
            ...g,
            name: trimmedName,
            start_date: iso,
          });
        }
      }
    }
    let hasDuplicateDate = false;
    for (const [, ids] of dateToIds) {
      if (ids.length > 1) {
        hasDuplicateDate = true;
        for (const id of ids) {
          errors[id] = 'Duplicate start date — each generation must be unique';
        }
      }
    }
    if (emptyNameIds.length > 0 || Object.keys(errors).length > 0) {
      setGenDateErrors(errors);
      setExpandedGens((prev) => {
        const next = { ...prev };
        for (const errId of Object.keys(errors)) {
          next[errId] = true;
        }
        for (const id of emptyNameIds) {
          next[id] = true;
        }
        return next;
      });
      if (emptyNameIds.length > 0) {
        pushToast('Generation name cannot be empty', 'error');
      } else if (hasDuplicateDate) {
        pushToast('Each generation must have a unique start date before saving', 'error');
      } else {
        pushToast('Fix invalid generation start dates (DD/MM/YYYY) before saving', 'error');
      }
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

  useEffect(() => {
    if (activeSettingsTab !== 'generations') return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key !== 'Escape') return;
      if (activeModal.type !== 'none' || removeConfirm !== null) return;
      if (confirmDeleteGenId) {
        e.preventDefault();
        e.stopPropagation();
        setConfirmDeleteGenId(null);
      }
    };
    window.addEventListener('keydown', onKeyDown, true);
    return () => window.removeEventListener('keydown', onKeyDown, true);
  }, [activeSettingsTab, activeModal.type, removeConfirm, confirmDeleteGenId]);

  return (
    <>
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div>
          <h1 className="text-[15px] font-bold text-slate-100">Generations</h1>
          <p className="mt-0.5 text-[11px] text-slate-400">
            PC games map automatically by release date; emulated ROMs map by console platform. Manual overrides in Edit Game are preserved.
          </p>
        </div>
        <div className="flex flex-wrap items-center gap-2">
          <button
            type="button"
            onClick={handleToggleAllGens}
            className="flex items-center gap-1.5 rounded-none border border-white/12 bg-[#1A202E] px-2.5 py-1 text-[12px] text-slate-200 hover:border-[#06C8C8]/50"
          >
            {allGensExpanded ? (
              <ChevronDown className="h-3.5 w-3.5 text-slate-400" />
            ) : (
              <ChevronRight className="h-3.5 w-3.5 text-slate-400" />
            )}
            {allGensExpanded ? 'Collapse All' : 'Expand All'}
          </button>
          <button
            type="button"
            onClick={handleResetGenerations}
            className="flex items-center gap-1.5 rounded-none border border-white/12 bg-[#1A202E] px-2.5 py-1 text-[12px] text-slate-200 hover:border-[#06C8C8]/50"
          >
            <RotateCcw className="h-3.5 w-3.5" />
            Reset Defaults
          </button>
          <button
            type="button"
            onClick={handleAddCustomGeneration}
            className="flex items-center gap-1.5 rounded-none border border-white/12 bg-[#1A202E] px-2.5 py-1 text-[12px] text-slate-200 hover:border-[#06C8C8]/50"
          >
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
            className="flex items-center gap-1.5 rounded-none bg-[#06C8C8] px-2.5 py-1 text-[12px] font-semibold text-[#081214] hover:bg-[#1ADADA] disabled:cursor-not-allowed disabled:opacity-50"
          >
            {savingGenerations ? (
              <Loader2 className="h-3.5 w-3.5 animate-spin" />
            ) : (
              <Check className="h-3.5 w-3.5" />
            )}
            Save & Re-apply
          </button>
        </div>
      </div>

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
          const nameId = `arcus-gen-name-${g.id}`;
          const dateId = `arcus-gen-date-${g.id}`;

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
                  onClick={() =>
                    setExpandedGens((prev) => ({
                      ...prev,
                      [g.id]: !prev[g.id],
                    }))
                  }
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
                  confirmDeleteGenId === g.id ? (
                    <div className="flex shrink-0 items-center gap-1">
                      <button
                        type="button"
                        onClick={(e) => {
                          e.stopPropagation();
                          handleDeleteGeneration(g.id);
                        }}
                        className="rounded-none border border-rose-500/40 bg-rose-500/20 px-2 py-0.5 text-[10px] font-semibold text-rose-200 hover:bg-rose-500/30"
                      >
                        Confirm
                      </button>
                      <button
                        type="button"
                        onClick={(e) => {
                          e.stopPropagation();
                          setConfirmDeleteGenId(null);
                        }}
                        className="rounded-none border border-white/12 bg-[#1A202E] px-2 py-0.5 text-[10px] text-slate-300 hover:text-white"
                      >
                        Cancel
                      </button>
                    </div>
                  ) : (
                    <button
                      type="button"
                      onClick={(e) => {
                        e.stopPropagation();
                        setConfirmDeleteGenId(g.id);
                      }}
                      className="shrink-0 rounded-none border border-rose-500/30 bg-rose-500/10 p-1.5 text-rose-300 hover:bg-rose-500/20"
                      title="Delete custom generation"
                    >
                      <Trash2 className="h-3.5 w-3.5" />
                    </button>
                  )
                )}
              </div>

              {isExpanded && (
                <div className="border-t border-white/[0.06] px-4 pb-4 pt-3.5 space-y-3">
                  <div className="flex flex-wrap items-start gap-3">
                    <div className="w-44">
                      <label
                        htmlFor={nameId}
                        className="mb-1 block text-[10px] font-semibold tracking-wider text-slate-500 uppercase"
                      >
                        Name
                      </label>
                      <input
                        id={nameId}
                        value={g.name}
                        onChange={(e) => handleGenNameChange(g.id, e.target.value)}
                        onBlur={() => handleGenNameBlur(g.id)}
                        placeholder="e.g. Generation 1"
                        className={`w-full rounded-none border bg-[#0E1015] px-2.5 py-1 text-[12px] font-semibold text-slate-100 outline-none ${
                          !g.name.trim()
                            ? 'border-rose-500 ring-1 ring-rose-500/40'
                            : 'border-white/10 focus:border-[#06C8C8]/60'
                        }`}
                      />
                    </div>

                    <div className="w-40">
                      <label
                        htmlFor={dateId}
                        className="mb-1 block text-[10px] font-semibold tracking-wider text-slate-500 uppercase"
                      >
                        Start Date (DD/MM/YYYY)
                      </label>
                      <input
                        id={dateId}
                        value={rawDate}
                        onChange={(e) => handleGenDateChange(g.id, e.target.value)}
                        placeholder="DD/MM/YYYY"
                        className={`w-full rounded-none border bg-[#0E1015] px-2.5 py-1 font-mono text-[12px] text-slate-100 outline-none ${
                          dateError
                            ? 'border-rose-500 ring-1 ring-rose-500/40'
                            : 'border-white/10 focus:border-[#06C8C8]/60'
                        }`}
                      />
                      {dateError && (
                        <p className="mt-1 text-[10px] text-rose-400">{dateError}</p>
                      )}
                    </div>

                    <div className="min-w-[180px]">
                      <span className="mb-1 block text-[10px] font-semibold tracking-wider text-slate-500 uppercase">
                        PC Date Range
                      </span>
                      <span className="inline-flex items-center rounded-none border border-[#06C8C8]/25 bg-[#06C8C8]/10 px-2.5 py-1 font-mono text-[11px] font-medium text-[#2DD4BF]">
                        {rangeLabel}
                      </span>
                    </div>
                  </div>

                  <div className="space-y-2">
                    <span className="block text-[10px] font-semibold tracking-wider text-slate-500 uppercase">
                      Assigned Console Platforms ({g.platforms.length})
                    </span>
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
                          onChange={(e) =>
                            setNewPlatformInputs((prev) => ({
                              ...prev,
                              [g.id]: e.target.value,
                            }))
                          }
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
